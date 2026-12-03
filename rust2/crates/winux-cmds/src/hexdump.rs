//! `hexdump` — util-linux 2.39.3 hexdump semantics (#1488 port, compatibility
//! gaps #1988).
//!
//! Oracle: `hexdump from util-linux 2.39.3` (WSL). The port follows
//! text-utils/hexdump{,-parse,-display,-conv}.c closely:
//!
//! * Every display option appends format strings in argv order (`-b -c -C
//!   -d -o -x` are built-in strings, `-e`/`-f` user strings), so `-C -x`
//!   prints both formats for each block. Without any, the default `-x`-less
//!   two-byte hex format applies.
//! * Format units `[reps][/bcnt] "fmt"` are parsed by add_fmt(), sized by
//!   block_size() and rewritten into print units by rewrite_rules(), with
//!   util-linux's diagnostics: "bad format {..}", "bad conversion character
//!   %..", "bad byte count for conversion character ..", "%s requires a
//!   precision or a byte count", "byte count with multiple conversion
//!   characters". Conversions: `%d %i %o %u %x %X %c %s %e %f %g %E %G`,
//!   `%_a[dox]` (current offset), `%_A[dox]` (end offset, printed once after
//!   the data; the unit holding it is skipped per block), `%_c` (C escapes),
//!   `%_p` (printable or '.'), `%_u` (US-ASCII names: nul .. us, del).
//! * Blocks are the largest format-string size; every format string is
//!   applied to every block; identical blocks squeeze to `*` unless `-v`;
//!   the final partial block blank-pads the conversions past the end.
//! * Input: operands form one stream; `-` is an ordinary file name (an
//!   operand that cannot be opened warns and sets rc 1, all of them failing
//!   adds "all input file arguments failed"); a directory warns "Is a
//!   directory" at read time with rc 0. `-s` skips across operands (a skip
//!   at or past the end still prints the end offset) and `-n` limits the
//!   bytes read; both take util-linux size suffixes.
//! * Options are getopt_long-shaped (permuted, abbreviated long names, GNU
//!   diagnostics): `-b/--one-byte-octal`, `-c/--one-byte-char`,
//!   `-C/--canonical`, `-d/--two-bytes-decimal`, `-o/--two-bytes-octal`,
//!   `-x/--two-bytes-hex`, `-e/--format`, `-f/--format-file`,
//!   `-n/--length`, `-s/--skip`, `-v/--no-squeezing`,
//!   `-L/--color[=WHEN]`, `-h/--help`, `-V/--version`.
//! * `-L`/`--color` honours `_L[color[:value|:string][@offset[-end]],..]`
//!   units after a conversion when colors are on (util-linux's color names,
//!   including its unfindable `white`), and skips them quietly otherwise.
//!
//! Documented deviations: colors are on only for `--color=always`
//! (`auto`, the default, needs a terminal, which the injected stdout never
//! is); stdin is modeled as a seekable file, so `-s` on stdin skips instead
//! of failing with "Illegal seek" the way a pipe does.

use std::ffi::OsString;
use std::io::{Read, Write};

use winux_core::{i18n, tr, usage_error, CmdResult, Ctx, Io};

use crate::{argopt, fsutil};

// hexdump_pr flags
const F_ADDRESS: u32 = 0x001;
const F_BPAD: u32 = 0x002;
const F_C: u32 = 0x004;
const F_CHAR: u32 = 0x008;
const F_DBL: u32 = 0x010;
const F_INT: u32 = 0x020;
const F_P: u32 = 0x040;
const F_STR: u32 = 0x080;
const F_U: u32 = 0x100;
const F_UINT: u32 = 0x200;
const F_TEXT: u32 = 0x400;

// hexdump_fu flags
const FU_IGNORE: u32 = 0x01;
const FU_SETREP: u32 = 0x02;

/// hexdump-parse.c `spec`: flag, width and precision characters.
const SPEC: &[u8] = b".#-+ 0123456789";

const VERSION: &str = "hexdump from util-linux 2.39.3\n";

const USAGE: &str = concat!(
    "\n",
    "Usage:\n",
    " hexdump [options] <file>...\n",
    "\n",
    "Display file contents in hexadecimal, decimal, octal, or ascii.\n",
    "\n",
    "Options:\n",
    " -b, --one-byte-octal      one-byte octal display\n",
    " -c, --one-byte-char       one-byte character display\n",
    " -C, --canonical           canonical hex+ASCII display\n",
    " -d, --two-bytes-decimal   two-byte decimal display\n",
    " -o, --two-bytes-octal     two-byte octal display\n",
    " -x, --two-bytes-hex       two-byte hexadecimal display\n",
    " -L, --color[=<mode>]      interpret color formatting specifiers\n",
    "                             colors are enabled by default\n",
    " -e, --format <format>     format string to be used for displaying data\n",
    " -f, --format-file <file>  file that contains format strings\n",
    " -n, --length <length>     interpret only length bytes of input\n",
    " -s, --skip <offset>       skip offset bytes from the beginning\n",
    " -v, --no-squeezing        output identical lines\n",
    "\n",
    " -h, --help                display this help\n",
    " -V, --version             display version\n",
    "\n",
    "Arguments:\n",
    " <length> and <offset> arguments may be followed by the suffixes for\n",
    "   GiB, TiB, PiB, EiB, ZiB, and YiB (the \"iB\" is optional)\n",
    "\n",
    "For more details see hexdump(1).\n",
);

/// hexdump.c `hex_offt` and the built-in display formats.
const HEX_OFFT: &str = "\"%07.7_Ax\n\"";
const FMT_B: &str = "\"%07.7_ax \" 16/1 \"%03o \" \"\\n\"";
const FMT_C: &str = "\"%07.7_ax \" 16/1 \"%3_c \" \"\\n\"";
const FMT_CANON: [&str; 3] = [
    "\"%08.8_Ax\n\"",
    "\"%08.8_ax  \" 8/1 \"%02x \" \"  \" 8/1 \"%02x \" ",
    "\"  |\" 16/1 \"%_p\" \"|\\n\"",
];
const FMT_D: &str = "\"%07.7_ax \" 8/2 \"  %05u \" \"\\n\"";
const FMT_O: &str = "\"%07.7_ax \" 8/2 \" %06o \" \"\\n\"";
const FMT_X: &str = "\"%07.7_ax \" 8/2 \"   %04x \" \"\\n\"";
const FMT_DEFAULT: &str = "\"%07.7_ax \" 8/2 \"%04x \" \"\\n\"";

/// lib/color-names.c `basic_schemes`, in util-linux's own order. It is not
/// sorted at the end ("yellow" before "white"), so bsearch never finds
/// "white", and "lightgray," carries a stray comma: both are kept.
const COLOR_NAMES: [(&str, &str); 22] = [
    ("black", "\x1b[30m"),
    ("blink", "\x1b[5m"),
    ("blue", "\x1b[34m"),
    ("bold", "\x1b[1m"),
    ("brown", "\x1b[33m"),
    ("cyan", "\x1b[36m"),
    ("darkgray", "\x1b[1;30m"),
    ("gray", "\x1b[37m"),
    ("green", "\x1b[32m"),
    ("halfbright", "\x1b[2m"),
    ("lightblue", "\x1b[1;34m"),
    ("lightcyan", "\x1b[1;36m"),
    ("lightgray,", "\x1b[37m"),
    ("lightgreen", "\x1b[1;32m"),
    ("lightmagenta", "\x1b[1;35m"),
    ("lightred", "\x1b[1;31m"),
    ("magenta", "\x1b[35m"),
    ("red", "\x1b[31m"),
    ("reset", "\x1b[0m"),
    ("reverse", "\x1b[7m"),
    ("yellow", "\x1b[1;33m"),
    ("white", "\x1b[1;37m"),
];

const COLOR_RESET: &[u8] = b"\x1b[0m";

/// One `_L[...]` color condition (hexdump_clr).
#[derive(Clone)]
struct Clr {
    seq: Option<&'static str>,
    offt: i64,
    range: i64,
    val: i64,
    text: Option<Vec<u8>>,
    invert: bool,
}

impl Clr {
    fn new() -> Self {
        Clr {
            seq: None,
            offt: 0,
            range: 0,
            val: 0,
            text: None,
            invert: false,
        }
    }
}

/// A print unit: one printf format with at most one conversion.
#[derive(Clone)]
struct Pr {
    flags: u32,
    bcnt: usize,
    /// The printf format: literal prefix, `%`, spec text, conversion.
    fmt: Vec<u8>,
    /// Index of the conversion character in `fmt` (rewritten at print time
    /// by %_c/%_u and by blank padding).
    cchar: usize,
    /// Index of the trailing whitespace the last repetition drops.
    nospace: Option<usize>,
    colors: Option<Vec<Clr>>,
}

/// A format unit `[reps][/bcnt] "fmt"`.
struct Fu {
    flags: u32,
    reps: i64,
    bcnt: i64,
    fmt: Vec<u8>,
    prs: Vec<Pr>,
}

/// One format string (one -e operand, one format-file line, one built-in).
struct Fs {
    fus: Vec<Fu>,
    bcnt: i64,
}

struct Hex {
    fss: Vec<Fs>,
    blocksize: usize,
    exitval: u32,
    /// -n: bytes left to read, -1 = no limit.
    length: i64,
    skip: i64,
    /// The unit holding the last %_A (fs index, fu index).
    endfu: Option<(usize, usize)>,
    /// colors_wanted()
    colors: bool,
}

/// A fatal diagnostic: `hexdump: MESSAGE`, status 1.
struct Fatal(String);

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn is_print(c: u8) -> bool {
    (0x20..0x7f).contains(&c)
}

fn skip_space(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    i
}

fn lossy(s: &[u8]) -> String {
    String::from_utf8_lossy(s).into_owned()
}

fn badfmt(ctx: &Ctx, fmt: &[u8]) -> Fatal {
    Fatal(tr!(
        ctx,
        "command.hexdump.error.bad_format",
        "bad format {{{format}}}",
        format = lossy(fmt)
    ))
}

fn badconv(ctx: &Ctx, conv: &[u8]) -> Fatal {
    Fatal(tr!(
        ctx,
        "command.hexdump.error.bad_conversion",
        "bad conversion character %{conversion}",
        conversion = lossy(conv)
    ))
}

fn badcnt(ctx: &Ctx, conv: &[u8]) -> Fatal {
    Fatal(tr!(
        ctx,
        "command.hexdump.error.bad_byte_count",
        "bad byte count for conversion character {conversion}",
        conversion = lossy(conv)
    ))
}

/// strtol(s, &end, 10) for a digit run starting at `i`: (value, end), or
/// None on overflow (next_number() treats errno as failure). The value is
/// stored in an int.
fn next_number(s: &[u8], i: usize) -> Option<(i64, usize)> {
    let mut end = i;
    let mut value: i64 = 0;
    while end < s.len() && s[end].is_ascii_digit() {
        value = value
            .checked_mul(10)?
            .checked_add(i64::from(s[end] - b'0'))?;
        end += 1;
    }
    if end == i {
        return None;
    }
    Some((i64::from(value as i32), end))
}

/// escape(): backslash escapes of a format unit, in place.
fn escape(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0usize;
    while i < raw.len() {
        let c = raw[i];
        if c != b'\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let Some(&e) = raw.get(i + 1) else {
            // a trailing backslash ends the C string there
            break;
        };
        out.push(match e {
            b'a' => 0x07,
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 0x0b,
            other => other,
        });
        i += 2;
    }
    out
}

/// add_fmt(): break one format string into format units.
fn add_fmt(ctx: &Ctx, fmt: &[u8], hex: &mut Hex) -> Result<(), Fatal> {
    let mut fs = Fs {
        fus: Vec::new(),
        bcnt: 0,
    };
    let mut p = 0usize;
    loop {
        p = skip_space(fmt, p);
        if p >= fmt.len() {
            break;
        }
        let mut fu = Fu {
            flags: 0,
            reps: 1,
            bcnt: 0,
            fmt: Vec::new(),
            prs: Vec::new(),
        };
        // If leading digit, repetition count.
        if fmt[p].is_ascii_digit() {
            let (reps, end) = next_number(fmt, p).ok_or_else(|| badfmt(ctx, fmt))?;
            match fmt.get(end) {
                Some(&c) if is_space(c) || c == b'/' => {}
                _ => return Err(badfmt(ctx, fmt)),
            }
            fu.reps = reps;
            fu.flags = FU_SETREP;
            p = skip_space(fmt, end + 1);
        }
        // Skip slash and trailing white space.
        if fmt.get(p) == Some(&b'/') {
            p = skip_space(fmt, p + 1);
        }
        // byte count
        if fmt.get(p).is_some_and(u8::is_ascii_digit) {
            let (bcnt, end) = next_number(fmt, p).ok_or_else(|| badfmt(ctx, fmt))?;
            if !fmt.get(end).is_some_and(|&c| is_space(c)) {
                return Err(badfmt(ctx, fmt));
            }
            fu.bcnt = bcnt;
            p = skip_space(fmt, end + 1);
        }
        // format
        if fmt.get(p) != Some(&b'"') {
            return Err(badfmt(ctx, fmt));
        }
        p += 1;
        let start = p;
        while p < fmt.len() && fmt[p] != b'"' {
            p += 1;
        }
        if p >= fmt.len() {
            return Err(badfmt(ctx, fmt));
        }
        fu.fmt = escape(&fmt[start..p]);
        p += 1;
        fs.fus.push(fu);
    }
    hex.fss.push(fs);
    Ok(())
}

/// addfile(): every non-blank, non-'#' line of the file is a format string
/// (the line keeps its newline, as getline() returns it).
fn addfile(ctx: &Ctx, name: &str, hex: &mut Hex) -> Result<(), Fatal> {
    let data = match fsutil::read_operand_all(ctx, name) {
        Ok(d) => d,
        Err(e) => {
            let msg = tr!(
                ctx,
                "command.hexdump.error.cannot_read_format_file",
                "can't read {file}",
                file = name
            );
            let reason = fsutil::gnu_open_reason(ctx, name, &e, false);
            return Err(Fatal(format!("{msg}: {reason}")));
        }
    };
    for line in data.split_inclusive(|&b| b == b'\n') {
        let start = skip_space(line, 0);
        if start >= line.len() || line[start] == b'#' {
            continue;
        }
        add_fmt(ctx, &line[start..], hex)?;
    }
    Ok(())
}

/// block_size(): bytes one application of a format string consumes.
fn block_size(ctx: &Ctx, fs: &Fs) -> Result<i64, Fatal> {
    let mut cursize: i64 = 0;
    for fu in &fs.fus {
        if fu.bcnt != 0 {
            cursize += fu.bcnt * fu.reps;
            continue;
        }
        let f = &fu.fmt;
        let mut bcnt: i64 = 0;
        let mut prec: i64 = 0;
        let mut i = 0usize;
        while i < f.len() {
            if f[i] != b'%' {
                i += 1;
                continue;
            }
            // skip any special chars -- save precision in case it's a %s
            i += 1;
            while i < f.len() && SPEC[1..].contains(&f[i]) {
                i += 1;
            }
            if f.get(i) == Some(&b'.') {
                i += 1;
                if f.get(i).is_some_and(u8::is_ascii_digit) {
                    let (n, end) = next_number(f, i).ok_or_else(|| badfmt(ctx, f))?;
                    prec = n;
                    i = end;
                }
            }
            let Some(&c) = f.get(i) else {
                return Err(badfmt(ctx, f));
            };
            if b"diouxX".contains(&c) {
                bcnt += 4;
            } else if b"efgEG".contains(&c) {
                bcnt += 8;
            } else if c == b's' {
                bcnt += prec;
            } else if c == b'c' {
                bcnt += 1;
            } else if c == b'_' {
                i += 1;
                match f.get(i) {
                    Some(b'c' | b'p' | b'u') => bcnt += 1,
                    // strchr("cpu", '\0') matches the terminator too
                    None => {
                        bcnt += 1;
                        break;
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        cursize += bcnt * fu.reps;
    }
    Ok(cursize)
}

/// color_fmt(): parse `[!]color[:string|:hex|:oct][@offt|@start-end],...`.
/// None when a color name is unknown (no coloring for the unit).
fn color_fmt(ctx: &Ctx, cfmt: &[u8], bcnt: i64) -> Result<Option<Vec<Clr>>, Fatal> {
    let mut list: Vec<Clr> = Vec::new();
    let mut cur = Clr::new();
    let mut pending: Vec<Clr> = Vec::new();
    let mut i = 0usize;
    let len = cfmt.len();
    while i < len {
        if cfmt[i] == b'!' {
            cur.invert = true;
            i += 1;
        }
        let name_len = cfmt[i..]
            .iter()
            .position(|c| b":@,".contains(c))
            .unwrap_or(len - i);
        let name = &cfmt[i..i + name_len];
        i += name_len;
        cur.seq = color_sequence_from_colorname(name);
        if cur.seq.is_none() {
            return Ok(None);
        }
        if cfmt.get(i) == Some(&b':') {
            i += 1;
            if cfmt.get(i) == Some(&b'0') {
                let hex = matches!(cfmt.get(i + 1), Some(b'x' | b'X'));
                let (start, base) = if hex { (i + 2, 16) } else { (i, 8) };
                let (v, end) = c_strtoul(&cfmt[start..], base).ok_or_else(|| badfmt(ctx, cfmt))?;
                // end == cfmt compares with the ':' successor, not `start`
                let end = start + end;
                if end == i {
                    return Err(badfmt(ctx, cfmt));
                }
                cur.val = i64::from(v as i32);
                i = end;
            } else {
                cur.val = -1;
                let seg_end = cfmt[i..]
                    .iter()
                    .position(|&c| c == b',')
                    .map_or(len, |p| i + p);
                let seg = &cfmt[i..seg_end];
                let text = match seg.iter().rposition(|&c| c == b'@') {
                    Some(at) if at + 1 < seg.len() => seg[..at].to_vec(),
                    Some(at) => seg[..=at].to_vec(),
                    None => seg.to_vec(),
                };
                i += text.len();
                cur.text = Some(text);
            }
        } else {
            cur.val = -1;
        }
        // only colorize at this offset
        cur.range = bcnt;
        if cfmt.get(i) == Some(&b'@') {
            i += 1;
            let (offt, end) = c_strtoul(&cfmt[i..], 10).ok_or_else(|| badfmt(ctx, cfmt))?;
            cur.offt = offt as i64;
            i += end;
            if cfmt.get(i) == Some(&b'-') {
                i += 1;
                let (last, end) = c_strtoul(&cfmt[i..], 10).ok_or_else(|| badfmt(ctx, cfmt))?;
                i += end;
                cur.range = i64::from((last as i64 - cur.offt + 1) as i32);
                if cur.range < 0 {
                    return Err(badcnt(ctx, b"_L"));
                }
                // the offset spans several print units: clone the condition
                while cur.range > bcnt {
                    let mut hc = cur.clone();
                    hc.range = bcnt;
                    pending.push(hc);
                    cur.offt += bcnt;
                    cur.range -= bcnt;
                }
            }
        } else {
            cur.offt = -1;
        }
        if cur
            .text
            .as_ref()
            .is_some_and(|t| t.len() as i64 != cur.range)
        {
            return Err(badcnt(ctx, b"_L"));
        }
        if cfmt.get(i) == Some(&b',') {
            i += 1;
            list.push(std::mem::replace(&mut cur, Clr::new()));
            list.append(&mut pending);
        }
    }
    list.push(cur);
    list.append(&mut pending);
    Ok(Some(list))
}

/// strtoul(s, &end, base): (value, digits consumed) or None on overflow.
fn c_strtoul(s: &[u8], base: u32) -> Option<(u64, usize)> {
    let mut i = 0usize;
    let mut value: u64 = 0;
    while let Some(d) = s.get(i).and_then(|&c| (c as char).to_digit(base)) {
        value = value
            .checked_mul(u64::from(base))?
            .checked_add(u64::from(d))?;
        i += 1;
    }
    Some((value, i))
}

/// color_sequence_from_colorname(): glibc bsearch over COLOR_NAMES.
fn color_sequence_from_colorname(name: &[u8]) -> Option<&'static str> {
    let (mut l, mut u) = (0usize, COLOR_NAMES.len());
    while l < u {
        let idx = (l + u) / 2;
        match name.cmp(COLOR_NAMES[idx].0.as_bytes()) {
            std::cmp::Ordering::Less => u = idx,
            std::cmp::Ordering::Greater => l = idx + 1,
            std::cmp::Ordering::Equal => return Some(COLOR_NAMES[idx].1),
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SOkay {
    NotOkay,
    UseBcnt,
    UsePrec,
}

/// rewrite_rules(): split format units into print units, assign byte
/// counts and printf formats, check the syntax, and set up the repetition
/// and trailing-space rules.
fn rewrite_rules(ctx: &Ctx, hex: &mut Hex, fs_index: usize) -> Result<(), Fatal> {
    let blocksize = hex.blocksize as i64;
    let colors = hex.colors;
    let fs_bcnt = hex.fss[fs_index].bcnt;
    let fu_count = hex.fss[fs_index].fus.len();
    for fu_index in 0..fu_count {
        let fu = &mut hex.fss[fs_index].fus[fu_index];
        let f = fu.fmt.clone();
        let mut nconv = 0;
        let mut fmtp = 0usize;
        let mut is_end = false;
        while fmtp < f.len() {
            // Skip preceding text and up to the next % sign.
            let mut p1 = fmtp;
            while p1 < f.len() && f[p1] != b'%' {
                p1 += 1;
            }
            // Only text in the string.
            if p1 >= f.len() {
                fu.prs.push(Pr {
                    flags: F_TEXT,
                    bcnt: 0,
                    fmt: f[fmtp..].to_vec(),
                    cchar: 0,
                    nospace: None,
                    colors: None,
                });
                break;
            }
            // Get precision for %s -- if have a byte count, don't need it.
            let mut prec: i64 = 0;
            let sokay;
            if fu.bcnt != 0 {
                sokay = SOkay::UseBcnt;
                p1 += 1;
                while p1 < f.len() && SPEC.contains(&f[p1]) {
                    p1 += 1;
                }
            } else {
                p1 += 1;
                while p1 < f.len() && SPEC[1..].contains(&f[p1]) {
                    p1 += 1;
                }
                if f.get(p1) == Some(&b'.') {
                    p1 += 1;
                    if f.get(p1).is_some_and(u8::is_ascii_digit) {
                        let (n, end) = next_number(&f, p1).ok_or_else(|| badfmt(ctx, &f))?;
                        prec = n;
                        p1 = end;
                        sokay = SOkay::UsePrec;
                    } else {
                        sokay = SOkay::NotOkay;
                    }
                } else {
                    sokay = SOkay::NotOkay;
                }
            }
            let conv = f.get(p1).copied().unwrap_or(0);
            let mut p2 = p1 + 1;
            let mut cs: Vec<u8> = vec![conv];
            let at = |k: usize| f.get(k).copied().unwrap_or(0);
            let upto = |k: usize| f[p1..k.min(f.len())].to_vec();
            let mut pr = Pr {
                flags: 0,
                bcnt: 0,
                fmt: Vec::new(),
                cchar: 0,
                nospace: None,
                colors: None,
            };
            match conv {
                b'c' => {
                    pr.flags = F_CHAR;
                    match fu.bcnt {
                        0 | 1 => pr.bcnt = 1,
                        _ => return Err(badcnt(ctx, &upto(p1 + 1))),
                    }
                }
                b'd' | b'i' | b'o' | b'u' | b'x' | b'X' => {
                    pr.flags = if conv == b'd' || conv == b'i' {
                        F_INT
                    } else {
                        F_UINT
                    };
                    cs = vec![b'l', b'l', conv];
                    match fu.bcnt {
                        0 => pr.bcnt = 4,
                        1 | 2 | 4 | 8 => pr.bcnt = fu.bcnt as usize,
                        _ => return Err(badcnt(ctx, &upto(p1 + 1))),
                    }
                }
                b'e' | b'f' | b'g' | b'E' | b'G' => {
                    pr.flags = F_DBL;
                    match fu.bcnt {
                        0 => pr.bcnt = 8,
                        4 | 8 => pr.bcnt = fu.bcnt as usize,
                        _ => return Err(badcnt(ctx, &upto(p1 + 1))),
                    }
                }
                b's' => {
                    pr.flags = F_STR;
                    pr.bcnt = match sokay {
                        SOkay::NotOkay => {
                            return Err(Fatal(tr!(
                                ctx,
                                "command.hexdump.error.string_needs_precision",
                                "%s requires a precision or a byte count"
                            )))
                        }
                        SOkay::UseBcnt => fu.bcnt.max(0) as usize,
                        SOkay::UsePrec => prec.max(0) as usize,
                    };
                }
                b'_' => {
                    p2 += 1;
                    match at(p1 + 1) {
                        b'A' | b'a' => {
                            if at(p1 + 1) == b'A' {
                                is_end = true;
                                fu.flags |= FU_IGNORE;
                            }
                            pr.flags = F_ADDRESS;
                            p2 += 1;
                            // strchr("dox", '\0') matches the terminator too
                            if b"dox".contains(&at(p1 + 2)) || at(p1 + 2) == 0 {
                                cs = vec![b'l', b'l'];
                                if at(p1 + 2) != 0 {
                                    cs.push(at(p1 + 2));
                                }
                            } else {
                                return Err(badconv(ctx, &upto(p1 + 3)));
                            }
                        }
                        b'c' | b'p' | b'u' => {
                            pr.flags = match at(p1 + 1) {
                                b'c' => F_C,
                                b'p' => F_P,
                                _ => F_U,
                            };
                            if pr.flags == F_P {
                                cs = vec![b'c'];
                            }
                            match fu.bcnt {
                                0 | 1 => pr.bcnt = 1,
                                _ => return Err(badcnt(ctx, &upto(p1 + 2))),
                            }
                        }
                        _ => return Err(badconv(ctx, &upto(p1 + 2))),
                    }
                }
                _ => return Err(badconv(ctx, &upto(p1 + 1))),
            }

            // Color unit(s) specified
            if at(p2) == b'_' && at(p2 + 1) == b'L' {
                let open = f[p2..].iter().position(|&c| c == b'[').map(|k| p2 + k);
                let close = f[p2..].iter().rposition(|&c| c == b']').map(|k| p2 + k);
                if colors {
                    match (open, close) {
                        (Some(a), Some(b)) if a < b => {
                            pr.colors = color_fmt(ctx, &f[a + 1..b], pr.bcnt as i64)?;
                            p2 = b + 1;
                        }
                        (_, Some(b)) => return Err(badconv(ctx, &f[b..])),
                        _ => return Err(badconv(ctx, b"(null)")),
                    }
                } else {
                    // we don't want colors, quietly skip over them
                    let Some(b) = close else {
                        return Err(badconv(ctx, b"_L"));
                    };
                    p2 = b + 1;
                }
            }

            // Copy to the print unit's format, set the conversion character
            // index, update the original.
            let mut fmt = f[fmtp..p1.min(f.len())].to_vec();
            pr.cchar = fmt.len();
            fmt.extend_from_slice(&cs);
            pr.fmt = fmt;
            fmtp = p2.min(f.len());

            // Only one conversion character if byte count
            if pr.flags & F_ADDRESS == 0 && fu.bcnt != 0 {
                nconv += 1;
                if nconv > 1 {
                    return Err(Fatal(tr!(
                        ctx,
                        "command.hexdump.error.multiple_conversions",
                        "byte count with multiple conversion characters"
                    )));
                }
            }
            fu.prs.push(pr);
            if p2 > f.len() {
                break;
            }
        }
        if is_end {
            hex.endfu = Some((fs_index, fu_index));
        }
        // If format unit byte count not specified, figure it out so can
        // adjust rep count later.
        let fu = &mut hex.fss[fs_index].fus[fu_index];
        if fu.bcnt == 0 {
            fu.bcnt = fu.prs.iter().map(|pr| pr.bcnt as i64).sum();
        }
    }
    // If the format string interprets any data at all, and it's not the
    // same as the blocksize, and its last format unit interprets any data
    // at all, and has no iteration count, repeat it as necessary. If the
    // rep count is greater than 1, no trailing whitespace gets output from
    // the last iteration of the format unit.
    let fs = &mut hex.fss[fs_index];
    let last = fs.fus.len().wrapping_sub(1);
    for (k, fu) in fs.fus.iter_mut().enumerate() {
        if k == last && fs_bcnt < blocksize && fu.flags & FU_SETREP == 0 && fu.bcnt != 0 {
            fu.reps += (blocksize - fs_bcnt) / fu.bcnt;
        }
        if fu.reps > 1 {
            if let Some(pr) = fu.prs.last_mut() {
                pr.nospace = match pr.fmt.last() {
                    Some(&c) if is_space(c) => Some(pr.fmt.len() - 1),
                    _ => None,
                };
            }
        }
    }
    Ok(())
}

/// One printf argument.
enum Arg<'a> {
    Int(i64),
    UInt(u64),
    Char(u8),
    Str(&'a [u8]),
    Dbl(f64),
}

/// The flags, width and precision of one printf conversion.
#[derive(Default)]
struct Spec {
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    zero: bool,
    width: usize,
    prec: Option<usize>,
}

fn pad(out: &mut Vec<u8>, spec: &Spec, prefix: &[u8], body: &[u8], zero_ok: bool) {
    let len = prefix.len() + body.len();
    let fill = spec.width.saturating_sub(len);
    if spec.minus {
        out.extend_from_slice(prefix);
        out.extend_from_slice(body);
        out.extend(std::iter::repeat_n(b' ', fill));
    } else if spec.zero && zero_ok {
        out.extend_from_slice(prefix);
        out.extend(std::iter::repeat_n(b'0', fill));
        out.extend_from_slice(body);
    } else {
        out.extend(std::iter::repeat_n(b' ', fill));
        out.extend_from_slice(prefix);
        out.extend_from_slice(body);
    }
}

fn fmt_integer(out: &mut Vec<u8>, spec: &Spec, conv: u8, arg: &Arg) {
    let (neg, magnitude) = match (conv, arg) {
        (b'd' | b'i', Arg::Int(v)) => (*v < 0, v.unsigned_abs()),
        (b'd' | b'i', Arg::UInt(v)) => ((*v as i64) < 0, (*v as i64).unsigned_abs()),
        (b'd' | b'i', Arg::Char(c)) => (false, u64::from(*c)),
        (_, Arg::Int(v)) => (false, *v as u64),
        (_, Arg::UInt(v)) => (false, *v),
        (_, Arg::Char(c)) => (false, u64::from(*c)),
        _ => (false, 0),
    };
    let mut digits = match conv {
        b'o' => format!("{magnitude:o}"),
        b'x' => format!("{magnitude:x}"),
        b'X' => format!("{magnitude:X}"),
        _ => magnitude.to_string(),
    }
    .into_bytes();
    if spec.prec == Some(0) && magnitude == 0 {
        digits.clear();
    }
    if let Some(p) = spec.prec {
        if digits.len() < p {
            let mut padded = vec![b'0'; p - digits.len()];
            padded.extend_from_slice(&digits);
            digits = padded;
        }
    }
    let mut prefix: Vec<u8> = Vec::new();
    if conv == b'd' || conv == b'i' {
        if neg {
            prefix.push(b'-');
        } else if spec.plus {
            prefix.push(b'+');
        } else if spec.space {
            prefix.push(b' ');
        }
    } else if spec.hash {
        match conv {
            b'o' if digits.first() != Some(&b'0') => digits.insert(0, b'0'),
            b'x' if magnitude != 0 => prefix.extend_from_slice(b"0x"),
            b'X' if magnitude != 0 => prefix.extend_from_slice(b"0X"),
            _ => {}
        }
    }
    pad(out, spec, &prefix, &digits, spec.prec.is_none());
}

/// `%e` body of a finite non-negative value.
fn e_body(x: f64, prec: usize, hash: bool) -> String {
    let s = format!("{x:.prec$e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let mut m = mant.to_string();
    if hash && prec == 0 {
        m.push('.');
    }
    format!(
        "{m}e{}{:02}",
        if exp < 0 { '-' } else { '+' },
        exp.unsigned_abs()
    )
}

/// Drop trailing fractional zeros (and a bare point) for `%g`.
fn strip_g_zeros(s: &str) -> String {
    let (num, exp) = match s.find('e') {
        Some(k) => (&s[..k], &s[k..]),
        None => (s, ""),
    };
    let num = if num.contains('.') {
        num.trim_end_matches('0').trim_end_matches('.')
    } else {
        num
    };
    format!("{num}{exp}")
}

fn fmt_float(out: &mut Vec<u8>, spec: &Spec, conv: u8, v: f64) {
    let upper = conv.is_ascii_uppercase();
    let neg = v.is_sign_negative();
    let x = v.abs();
    let finite = x.is_finite();
    let body = if x.is_nan() {
        "nan".to_string()
    } else if x.is_infinite() {
        "inf".to_string()
    } else {
        let prec = spec.prec.unwrap_or(6);
        match conv.to_ascii_lowercase() {
            b'f' => {
                let mut s = format!("{x:.prec$}");
                if spec.hash && prec == 0 {
                    s.push('.');
                }
                s
            }
            b'e' => e_body(x, prec, spec.hash),
            _ => {
                let p = prec.max(1);
                let exp = if x == 0.0 {
                    0
                } else {
                    let s = format!("{x:.prec$e}", prec = p - 1);
                    s.split_once('e')
                        .and_then(|(_, e)| e.parse::<i32>().ok())
                        .unwrap_or(0)
                };
                let s = if (p as i32) > exp && exp >= -4 {
                    let fp = (p as i32 - 1 - exp) as usize;
                    let mut s = format!("{x:.fp$}");
                    if spec.hash && fp == 0 {
                        s.push('.');
                    }
                    s
                } else {
                    e_body(x, p - 1, spec.hash)
                };
                if spec.hash {
                    s
                } else {
                    strip_g_zeros(&s)
                }
            }
        }
    };
    let body = if upper {
        body.to_ascii_uppercase()
    } else {
        body
    };
    let prefix: &[u8] = if neg {
        b"-"
    } else if spec.plus {
        b"+"
    } else if spec.space {
        b" "
    } else {
        b""
    };
    pad(out, spec, prefix, body.as_bytes(), finite);
}

/// printf(fmt, arg) for a print unit's format: literal text, then one
/// conversion (glibc flag/width/precision rules).
fn c_printf(out: &mut Vec<u8>, fmt: &[u8], arg: Arg) {
    let Some(pct) = fmt.iter().position(|&b| b == b'%') else {
        out.extend_from_slice(fmt);
        return;
    };
    out.extend_from_slice(&fmt[..pct]);
    let s = &fmt[pct..];
    let mut i = 1usize;
    let mut spec = Spec::default();
    while let Some(&c) = s.get(i) {
        match c {
            b'-' => spec.minus = true,
            b'+' => spec.plus = true,
            b' ' => spec.space = true,
            b'#' => spec.hash = true,
            b'0' => spec.zero = true,
            _ => break,
        }
        i += 1;
    }
    while let Some(d) = s.get(i).filter(|c| c.is_ascii_digit()) {
        spec.width = spec
            .width
            .saturating_mul(10)
            .saturating_add(usize::from(d - b'0'));
        i += 1;
    }
    if s.get(i) == Some(&b'.') {
        i += 1;
        let mut p = 0usize;
        while let Some(d) = s.get(i).filter(|c| c.is_ascii_digit()) {
            p = p.saturating_mul(10).saturating_add(usize::from(d - b'0'));
            i += 1;
        }
        spec.prec = Some(p);
    }
    while matches!(
        s.get(i),
        Some(b'h' | b'l' | b'L' | b'q' | b'j' | b'z' | b't')
    ) {
        i += 1;
    }
    match s.get(i).copied() {
        Some(conv @ (b'd' | b'i' | b'o' | b'u' | b'x' | b'X')) => {
            fmt_integer(out, &spec, conv, &arg);
        }
        Some(b'c') => {
            let c = match arg {
                Arg::Char(c) => c,
                Arg::Int(v) => v as u8,
                Arg::UInt(v) => v as u8,
                _ => 0,
            };
            pad(out, &spec, b"", &[c], false);
        }
        Some(b's') => {
            let text: &[u8] = match arg {
                Arg::Str(t) => t,
                _ => b"",
            };
            let text = &text[..spec.prec.map_or(text.len(), |p| p.min(text.len()))];
            pad(out, &spec, b"", text, false);
        }
        Some(conv @ (b'e' | b'f' | b'g' | b'E' | b'G')) => {
            let v = match arg {
                Arg::Dbl(v) => v,
                _ => 0.0,
            };
            fmt_float(out, &spec, conv, v);
        }
        // an unterminated or unknown conversion prints as written
        _ => out.extend_from_slice(s),
    }
    if i + 1 < s.len() {
        out.extend_from_slice(&s[i + 1..]);
    }
}

/// bpad(): turn a print unit into blank padding of its field width.
fn bpad(pr: &mut Pr) {
    pr.flags = F_BPAD;
    pr.fmt.truncate(pr.cchar);
    pr.fmt.push(b's');
    if let Some(pct) = pr.fmt.iter().position(|&b| b == b'%') {
        let mut end = pct + 1;
        while end < pr.fmt.len() && b" -0+#".contains(&pr.fmt[end]) {
            end += 1;
        }
        pr.fmt.drain(pct + 1..end);
    }
    pr.cchar = pr.fmt.len() - 1;
}

fn le_bytes<const N: usize>(bp: &[u8]) -> [u8; N] {
    let mut buf = [0u8; N];
    for (slot, &b) in buf.iter_mut().zip(bp) {
        *slot = b;
    }
    buf
}

/// color_cond(): the color of the first matching condition.
fn color_cond(list: &[Clr], pr: &Pr, bp: &[u8], address: i64) -> Option<&'static str> {
    let bcnt = pr.bcnt as i64;
    for clr in list {
        let mut offt = clr.offt;
        if offt < 0 {
            offt = address;
        }
        if offt < address || offt + clr.range > address + bcnt {
            continue;
        }
        let at = (offt - address) as usize;
        let matched = if let Some(text) = &clr.text {
            // strncmp(text, bp + .., range); addresses never match strings
            pr.flags != F_ADDRESS && {
                let range = clr.range as usize;
                let a = &text[..range.min(text.len())];
                let b = bp.get(at..).unwrap_or(&[]);
                let mut eq = true;
                for k in 0..range {
                    let x = a.get(k).copied().unwrap_or(0);
                    let y = b.get(k).copied().unwrap_or(0);
                    if x != y {
                        eq = false;
                        break;
                    }
                    if x == 0 {
                        break;
                    }
                }
                eq
            }
        } else if clr.val != -1 {
            if pr.flags == F_ADDRESS {
                clr.val == address
            } else {
                let mut val = 0i32;
                let range = (clr.range.clamp(0, 4)) as usize;
                for k in 0..range {
                    let byte = bp.get(at + k).copied().unwrap_or(0);
                    val |= i32::from(byte) << (8 * k);
                }
                i64::from(val) == clr.val
            }
        } else {
            return clr.seq;
        };
        if matched ^ clr.invert {
            return clr.seq;
        }
    }
    None
}

/// print(): one print unit over the bytes at `bp`.
fn print_pr(out: &mut Vec<u8>, pr: &Pr, fmt: &[u8], bp: &[u8], address: i64) {
    let color = pr
        .colors
        .as_deref()
        .and_then(|list| color_cond(list, pr, bp, address));
    if let Some(seq) = color {
        out.extend_from_slice(seq.as_bytes());
    }
    let byte = bp.first().copied().unwrap_or(0);
    match pr.flags {
        F_ADDRESS => c_printf(out, fmt, Arg::Int(address)),
        F_BPAD => c_printf(out, fmt, Arg::Str(b"")),
        F_C => {
            let named: Option<&[u8]> = match byte {
                0 => Some(b"\\0"),
                0x07 => Some(b"\\a"),
                0x08 => Some(b"\\b"),
                0x0c => Some(b"\\f"),
                b'\n' => Some(b"\\n"),
                b'\r' => Some(b"\\r"),
                b'\t' => Some(b"\\t"),
                0x0b => Some(b"\\v"),
                _ => None,
            };
            let mut f = fmt.to_vec();
            if let Some(text) = named {
                f[pr.cchar] = b's';
                c_printf(out, &f, Arg::Str(text));
            } else if is_print(byte) {
                f[pr.cchar] = b'c';
                c_printf(out, &f, Arg::Char(byte));
            } else {
                f[pr.cchar] = b's';
                let text = format!("{byte:03o}");
                c_printf(out, &f, Arg::Str(text.as_bytes()));
            }
        }
        F_CHAR => c_printf(out, fmt, Arg::Char(byte)),
        F_DBL => match pr.bcnt {
            4 => c_printf(
                out,
                fmt,
                Arg::Dbl(f64::from(f32::from_le_bytes(le_bytes::<4>(bp)))),
            ),
            8 => c_printf(out, fmt, Arg::Dbl(f64::from_le_bytes(le_bytes::<8>(bp)))),
            _ => {}
        },
        F_INT => {
            let v = match pr.bcnt {
                1 => i64::from(byte as i8),
                2 => i64::from(i16::from_le_bytes(le_bytes::<2>(bp))),
                4 => i64::from(i32::from_le_bytes(le_bytes::<4>(bp))),
                _ => i64::from_le_bytes(le_bytes::<8>(bp)),
            };
            c_printf(out, fmt, Arg::Int(v));
        }
        F_P => c_printf(
            out,
            fmt,
            Arg::Char(if is_print(byte) { byte } else { b'.' }),
        ),
        F_STR => {
            let end = bp.iter().position(|&b| b == 0).unwrap_or(bp.len());
            c_printf(out, fmt, Arg::Str(&bp[..end]));
        }
        F_TEXT => out.extend_from_slice(fmt),
        F_U => {
            const NAMES: [&str; 32] = [
                "nul", "soh", "stx", "etx", "eot", "enq", "ack", "bel", "bs", "ht", "lf", "vt",
                "ff", "cr", "so", "si", "dle", "dc1", "dc2", "dc3", "dc4", "nak", "syn", "etb",
                "can", "em", "sub", "esc", "fs", "gs", "rs", "us",
            ];
            let mut f = fmt.to_vec();
            if byte <= 0x1f {
                f[pr.cchar] = b's';
                c_printf(out, &f, Arg::Str(NAMES[usize::from(byte)].as_bytes()));
            } else if byte == 0x7f {
                f[pr.cchar] = b's';
                c_printf(out, &f, Arg::Str(b"del"));
            } else if is_print(byte) {
                f[pr.cchar] = b'c';
                c_printf(out, &f, Arg::Char(byte));
            } else {
                f[pr.cchar] = b'x';
                c_printf(out, &f, Arg::UInt(u64::from(byte)));
            }
        }
        F_UINT => {
            let v = match pr.bcnt {
                1 => u64::from(byte),
                2 => u64::from(u16::from_le_bytes(le_bytes::<2>(bp))),
                4 => u64::from(u32::from_le_bytes(le_bytes::<4>(bp))),
                _ => u64::from_le_bytes(le_bytes::<8>(bp)),
            };
            c_printf(out, fmt, Arg::UInt(v));
        }
        _ => {}
    }
    if color.is_some() {
        out.extend_from_slice(COLOR_RESET);
    }
}

/// The current "stdin" of util-linux's freopen()-based reader.
enum Stream {
    Stdin,
    File(Box<dyn Read>),
    /// A directory opens on Linux and fails its first read with EISDIR.
    Dir,
    /// freopen() failed: the stream is closed (fileno(stdin) == -1).
    Closed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VFlag {
    All,
    Dup,
    First,
    Wait,
}

/// get()/next()/doskip() state.
struct Reader<'a> {
    stdin: &'a mut dyn Read,
    operands: Vec<String>,
    idx: usize,
    done: bool,
    stream: Stream,
    name: String,
    ateof: bool,
    started: bool,
    curp: Vec<u8>,
    savp: Vec<u8>,
    address: i64,
    eaddress: i64,
    vflag: VFlag,
}

/// What a read attempt of the current stream produced.
struct ReadResult {
    n: usize,
    error: Option<String>,
}

impl Reader<'_> {
    fn read_stream(&mut self, buf: &mut [u8]) -> ReadResult {
        let mut n = 0usize;
        let reader: &mut dyn Read = match &mut self.stream {
            Stream::Stdin => &mut *self.stdin,
            Stream::File(f) => f.as_mut(),
            Stream::Dir => {
                return ReadResult {
                    n: 0,
                    error: Some("Is a directory".to_string()),
                }
            }
            Stream::Closed => {
                return ReadResult {
                    n: 0,
                    error: Some("Bad file descriptor".to_string()),
                }
            }
        };
        while n < buf.len() {
            match reader.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    return ReadResult {
                        n,
                        error: Some(fsutil::reason(&e).to_string()),
                    }
                }
            }
        }
        ReadResult { n, error: None }
    }

    /// doskip(): apply the pending -s to the stream just opened.
    fn doskip(&mut self, ctx: &Ctx, hex: &mut Hex, statok: bool) -> Result<(), Fatal> {
        let fname = if statok {
            self.name.clone()
        } else {
            "stdin".to_string()
        };
        if statok {
            if let Stream::File(_) = self.stream {
                let meta = std::fs::metadata(fsutil::resolve(ctx, &self.name));
                if let Ok(meta) = meta {
                    let size = meta.len() as i64;
                    if meta.is_file() && hex.skip > size {
                        hex.skip -= size;
                        self.address += size;
                        return Ok(());
                    }
                }
            }
        }
        if matches!(self.stream, Stream::Closed) {
            return Err(Fatal(format!("{fname}: Bad file descriptor")));
        }
        if hex.skip < 0 {
            return Err(Fatal(format!("{fname}: Invalid argument")));
        }
        // fseek(stdin, skip, SEEK_SET): positions past the end are fine
        if !matches!(self.stream, Stream::Dir) {
            let mut left = hex.skip as u64;
            let mut sink = [0u8; 8192];
            while left > 0 {
                let want = left.min(sink.len() as u64) as usize;
                let got = self.read_stream(&mut sink[..want]);
                if got.n == 0 {
                    break;
                }
                left -= got.n as u64;
            }
        }
        self.address += hex.skip;
        hex.skip = 0;
        Ok(())
    }

    /// next(): open the next operand (or stdin when there are none).
    fn next(&mut self, ctx: &Ctx, hex: &mut Hex, err: &mut dyn Write) -> Result<bool, Fatal> {
        loop {
            let statok;
            if self.idx < self.operands.len() {
                let name = self.operands[self.idx].clone();
                let opened = if fsutil::failed_open_is_directory(ctx, &name) {
                    Ok(Stream::Dir)
                } else {
                    fsutil::open_read_operand(ctx, &name).map(Stream::File)
                };
                match opened {
                    Ok(stream) => {
                        self.stream = stream;
                        self.name = name;
                    }
                    Err(e) => {
                        let reason = fsutil::gnu_open_reason(ctx, &name, &e, false);
                        let _ = writeln!(err, "hexdump: {name}: {reason}");
                        hex.exitval = 1;
                        self.stream = Stream::Closed;
                        self.idx += 1;
                        continue;
                    }
                }
                statok = true;
                self.done = true;
            } else {
                if self.done {
                    return Ok(false);
                }
                self.done = true;
                statok = false;
            }
            if hex.skip != 0 {
                self.doskip(ctx, hex, statok)?;
            }
            if self.idx < self.operands.len() {
                self.idx += 1;
            }
            if hex.skip == 0 {
                return Ok(true);
            }
        }
    }

    /// get(): the next display block in `curp`, or false at the end.
    fn get(
        &mut self,
        ctx: &Ctx,
        hex: &mut Hex,
        out: &mut Vec<u8>,
        err: &mut dyn Write,
    ) -> Result<bool, Fatal> {
        let blocksize = hex.blocksize;
        if !self.started {
            self.started = true;
            self.curp = vec![0; blocksize];
            self.savp = vec![0; blocksize];
        } else {
            std::mem::swap(&mut self.curp, &mut self.savp);
            self.address += blocksize as i64;
        }
        let mut need = blocksize;
        let mut nread = 0usize;
        loop {
            if hex.length == 0 || (self.ateof && !self.next(ctx, hex, err)?) {
                if need == blocksize {
                    return Ok(false);
                }
                if need == 0 && self.vflag != VFlag::All && self.curp[..nread] == self.savp[..nread]
                {
                    if self.vflag != VFlag::Dup {
                        out.extend_from_slice(b"*\n");
                    }
                    return Ok(false);
                }
                self.curp[nread..nread + need].fill(0);
                self.eaddress = self.address + nread as i64;
                return Ok(true);
            }
            if matches!(self.stream, Stream::Closed) {
                let msg = tr!(
                    ctx,
                    "command.hexdump.error.all_inputs_failed",
                    "all input file arguments failed"
                );
                let _ = writeln!(err, "hexdump: {msg}");
                return Ok(false);
            }
            let want = if hex.length < 0 {
                need
            } else {
                need.min(usize::try_from(hex.length).unwrap_or(usize::MAX))
            };
            let mut buf = std::mem::take(&mut self.curp);
            let got = self.read_stream(&mut buf[nread..nread + want]);
            self.curp = buf;
            if got.n == 0 {
                if let Some(reason) = got.error {
                    let name = if self.name.is_empty() {
                        "stdin"
                    } else {
                        self.name.as_str()
                    };
                    let _ = writeln!(err, "hexdump: {name}: {reason}");
                }
                self.ateof = true;
                continue;
            }
            self.ateof = false;
            if hex.length >= 0 {
                hex.length -= got.n as i64;
            }
            need -= got.n;
            if need == 0 {
                if self.vflag == VFlag::All || self.vflag == VFlag::First || self.curp != self.savp
                {
                    if self.vflag == VFlag::Dup || self.vflag == VFlag::First {
                        self.vflag = VFlag::Wait;
                    }
                    return Ok(true);
                }
                if self.vflag == VFlag::Wait {
                    out.extend_from_slice(b"*\n");
                }
                self.vflag = VFlag::Dup;
                self.address += blocksize as i64;
                need = blocksize;
                nread = 0;
            } else {
                nread += got.n;
            }
        }
    }
}

/// display(): apply every format string to every block, then the end
/// address unit.
fn display(
    ctx: &Ctx,
    hex: &mut Hex,
    reader: &mut Reader,
    stdout: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Result<(), Fatal>, std::io::Error> {
    let mut out: Vec<u8> = Vec::with_capacity(1 << 16);
    loop {
        match reader.get(ctx, hex, &mut out, err) {
            Ok(true) => {}
            Ok(false) => break,
            Err(fatal) => {
                stdout.write_all(&out)?;
                return Ok(Err(fatal));
            }
        }
        let block = reader.curp.clone();
        let saveaddress = reader.address;
        let eaddress = reader.eaddress;
        for fs in &mut hex.fss {
            let mut bp = 0usize;
            let mut address = saveaddress;
            for fu in &mut fs.fus {
                if fu.flags & FU_IGNORE != 0 {
                    break;
                }
                let mut cnt = fu.reps;
                while cnt > 0 {
                    for pr in &mut fu.prs {
                        if eaddress != 0 && address >= eaddress && pr.flags & (F_TEXT | F_BPAD) == 0
                        {
                            bpad(pr);
                        }
                        let pr: &Pr = pr;
                        let end = match pr.nospace {
                            Some(cut) if cnt == 1 => cut,
                            _ => pr.fmt.len(),
                        };
                        let bytes = block.get(bp..).unwrap_or(&[]);
                        print_pr(&mut out, pr, &pr.fmt[..end], bytes, address);
                        address += pr.bcnt as i64;
                        bp += pr.bcnt;
                    }
                    cnt -= 1;
                }
            }
        }
        if out.len() >= 1 << 16 {
            stdout.write_all(&out)?;
            out.clear();
        }
    }
    if let Some((fsi, fui)) = hex.endfu {
        let mut eaddress = reader.eaddress;
        // eaddress unset: no partial block was ever found
        if eaddress == 0 {
            if reader.address == 0 {
                stdout.write_all(&out)?;
                return Ok(Ok(()));
            }
            eaddress = reader.address;
        }
        for pr in &hex.fss[fsi].fus[fui].prs {
            let color = if hex.colors {
                pr.colors
                    .as_deref()
                    .and_then(|list| color_cond(list, pr, &[], reader.address))
            } else {
                None
            };
            if let Some(seq) = color {
                out.extend_from_slice(seq.as_bytes());
            }
            match pr.flags {
                F_ADDRESS => c_printf(&mut out, &pr.fmt, Arg::Int(eaddress)),
                F_TEXT => out.extend_from_slice(&pr.fmt),
                _ => {}
            }
            if color.is_some() {
                out.extend_from_slice(COLOR_RESET);
            }
        }
    }
    stdout.write_all(&out)?;
    Ok(Ok(()))
}

/// parse_size() of util-linux lib/strutils.c; Err is the errno text.
fn parse_size(s: &[u8]) -> Result<u64, &'static str> {
    const EINVAL: &str = "Invalid argument";
    const ERANGE: &str = "Numerical result out of range";
    if s.is_empty() {
        return Err(EINVAL);
    }
    let first = skip_space(s, 0);
    if s.get(first) == Some(&b'-') {
        return Err(EINVAL);
    }
    let (mut x, end, overflow) = strtoumax(s);
    if end == 0 || (overflow && (x == u64::MAX || x == 0)) {
        return Err(if overflow { ERANGE } else { EINVAL });
    }
    if end >= s.len() {
        return Ok(x);
    }
    let mut p = end;
    let mut frac: u64 = 0;
    let mut frac_zeros = 0u32;
    let mut base: u64 = 1024;
    loop {
        // Past the end after "N." without fraction digits: util-linux reads
        // beyond the terminator there (the next argv bytes) and lands on
        // "unexpected suffix" (probed: 1.0, 0.0 -> Invalid argument).
        if p >= s.len() {
            return Err(EINVAL);
        }
        let c1 = s.get(p + 1).copied();
        let c2 = s.get(p + 2).copied();
        if c1 == Some(b'i') && matches!(c2, Some(b'B' | b'b')) && s.get(p + 3).is_none() {
            base = 1024;
        } else if matches!(c1, Some(b'B' | b'b')) && c2.is_none() {
            base = 1000;
        } else if c1.is_some() {
            if frac == 0 && s.get(p) == Some(&b'.') {
                let mut q = p + 1;
                while s.get(q) == Some(&b'0') {
                    q += 1;
                    frac_zeros += 1;
                }
                let fend;
                if s.get(q).is_some_and(u8::is_ascii_digit) {
                    let (f, e, ovf) = strtoumax(&s[q..]);
                    if e == 0 || (ovf && (f == u64::MAX || f == 0)) {
                        return Err(if ovf { ERANGE } else { EINVAL });
                    }
                    frac = f;
                    fend = q + e;
                } else {
                    fend = q;
                }
                if frac != 0 && fend >= s.len() {
                    return Err(EINVAL);
                }
                p = fend;
                continue;
            }
            return Err(EINVAL);
        }
        break;
    }
    // A single-letter suffix; the C string's terminator matches strchr()
    // too and scales by the ninth power.
    let pwr = match s.get(p) {
        None => 9,
        Some(&c) => match b"KMGTPEZY".iter().position(|&k| k == c) {
            Some(k) => k as u32 + 1,
            None => match b"kmgtpezy".iter().position(|&k| k == c) {
                Some(k) => k as u32 + 1,
                None => return Err(EINVAL),
            },
        },
    };
    let mut range_error = false;
    for _ in 0..pwr {
        match x.checked_mul(base) {
            Some(v) => x = v,
            None => {
                range_error = true;
                break;
            }
        }
    }
    if frac != 0 {
        let mut frac_div: u64 = 10;
        let mut frac_poz: u64 = 1;
        let mut frac_base: u64 = 1;
        for _ in 0..pwr {
            match frac_base.checked_mul(base) {
                Some(v) => frac_base = v,
                None => break,
            }
        }
        while frac_div < frac {
            if frac_div <= u64::MAX / 10 {
                frac_div *= 10;
            } else {
                frac /= 10;
            }
        }
        for _ in 0..frac_zeros {
            if frac_div <= u64::MAX / 10 {
                frac_div *= 10;
            } else {
                frac /= 10;
            }
        }
        loop {
            let seg = frac % 10;
            let seg_div = frac_div / frac_poz;
            frac /= 10;
            frac_poz = frac_poz.wrapping_mul(10);
            if seg != 0 && seg_div / seg != 0 {
                x = x.wrapping_add(frac_base / (seg_div / seg));
            }
            if frac == 0 {
                break;
            }
        }
    }
    if range_error {
        return Err(ERANGE);
    }
    Ok(x)
}

/// strtoumax(s, &end, 0): (value, end, overflowed); end 0 = no conversion.
fn strtoumax(s: &[u8]) -> (u64, usize, bool) {
    let mut i = skip_space(s, 0);
    let mut neg = false;
    if matches!(s.get(i), Some(b'+' | b'-')) {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut base = 10u32;
    if s.get(i) == Some(&b'0') {
        if matches!(s.get(i + 1), Some(b'x' | b'X'))
            && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
        {
            base = 16;
            i += 2;
        } else {
            base = 8;
        }
    }
    let start = i;
    let mut value: u64 = 0;
    let mut overflow = false;
    while let Some(d) = s.get(i).and_then(|&c| (c as char).to_digit(base)) {
        match value
            .checked_mul(u64::from(base))
            .and_then(|v| v.checked_add(u64::from(d)))
        {
            Some(v) => value = v,
            None => overflow = true,
        }
        i += 1;
    }
    if i == start {
        return (0, 0, false);
    }
    if overflow {
        return (u64::MAX, i, true);
    }
    (if neg { value.wrapping_neg() } else { value }, i, false)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HasArg {
    No,
    Required,
    Optional,
}

/// getopt_long's table: (name, has_arg, val).
const LONGOPTS: [(&str, HasArg, char); 14] = [
    ("one-byte-octal", HasArg::No, 'b'),
    ("one-byte-char", HasArg::No, 'c'),
    ("canonical", HasArg::No, 'C'),
    ("two-bytes-decimal", HasArg::No, 'd'),
    ("two-bytes-octal", HasArg::No, 'o'),
    ("two-bytes-hex", HasArg::No, 'x'),
    ("format", HasArg::Required, 'e'),
    ("format-file", HasArg::Required, 'f'),
    ("color", HasArg::Optional, 'L'),
    ("length", HasArg::Required, 'n'),
    ("skip", HasArg::Required, 's'),
    ("no-squeezing", HasArg::No, 'v'),
    ("help", HasArg::No, 'h'),
    ("version", HasArg::No, 'V'),
];

/// optstring "bcCde:f:L::n:os:vxhV"
fn short_kind(c: char) -> Option<HasArg> {
    match c {
        'b' | 'c' | 'C' | 'd' | 'o' | 'v' | 'x' | 'h' | 'V' => Some(HasArg::No),
        'e' | 'f' | 'n' | 's' => Some(HasArg::Required),
        'L' => Some(HasArg::Optional),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColorMode {
    Undef,
    Auto,
    Never,
    Always,
}

/// Outcome of one option's side effect.
enum Act {
    Continue,
    Exit(u32),
}

/// The parse_args() switch for one option.
fn act(
    ctx: &Ctx,
    io: &mut Io,
    hex: &mut Hex,
    colormode: &mut ColorMode,
    vflag: &mut VFlag,
    opt: char,
    optarg: Option<&str>,
) -> Result<Act, CmdError2> {
    let builtin = |hex: &mut Hex, fmts: &[&str]| -> Result<(), Fatal> {
        for f in fmts {
            add_fmt(ctx, f.as_bytes(), hex)?;
        }
        Ok(())
    };
    let result = match opt {
        'b' => builtin(hex, &[HEX_OFFT, FMT_B]),
        'c' => builtin(hex, &[HEX_OFFT, FMT_C]),
        'C' => builtin(hex, &FMT_CANON),
        'd' => builtin(hex, &[HEX_OFFT, FMT_D]),
        'o' => builtin(hex, &[HEX_OFFT, FMT_O]),
        'x' => builtin(hex, &[HEX_OFFT, FMT_X]),
        'e' => add_fmt(ctx, optarg.unwrap_or("").as_bytes(), hex),
        'f' => addfile(ctx, optarg.unwrap_or(""), hex),
        'L' => {
            *colormode = ColorMode::Auto;
            // colormode_or_err(): an optional leading '=', case-insensitive
            let mode = optarg.map(|raw| raw.strip_prefix('=').unwrap_or(raw));
            match mode.map(str::to_ascii_lowercase).as_deref() {
                None | Some("auto") => Ok(()),
                Some("never") => {
                    *colormode = ColorMode::Never;
                    Ok(())
                }
                Some("always") => {
                    *colormode = ColorMode::Always;
                    Ok(())
                }
                Some(_) => Err(Fatal(tr!(
                    ctx,
                    "command.hexdump.error.unsupported_color_mode",
                    "unsupported color mode: '{mode}'",
                    mode = mode.unwrap_or("")
                ))),
            }
        }
        'n' | 's' => {
            let value = optarg.unwrap_or("");
            match parse_size(value.as_bytes()) {
                Ok(v) => {
                    if opt == 'n' {
                        hex.length = v as i64;
                    } else {
                        hex.skip = v as i64;
                    }
                    Ok(())
                }
                Err(reason) => {
                    let msg = if opt == 'n' {
                        tr!(
                            ctx,
                            "command.hexdump.error.parse_length",
                            "failed to parse length: '{value}'",
                            value = value
                        )
                    } else {
                        tr!(
                            ctx,
                            "command.hexdump.error.parse_offset",
                            "failed to parse offset: '{value}'",
                            value = value
                        )
                    };
                    Err(Fatal(format!("{msg}: {reason}")))
                }
            }
        }
        'v' => {
            *vflag = VFlag::All;
            Ok(())
        }
        'h' => {
            write!(
                io.stdout,
                "{}",
                i18n::text(ctx, "command.hexdump.usage", USAGE)
            )?;
            return Ok(Act::Exit(0));
        }
        'V' => {
            write!(io.stdout, "{VERSION}")?;
            return Ok(Act::Exit(0));
        }
        _ => Ok(()),
    };
    match result {
        Ok(()) => Ok(Act::Continue),
        Err(Fatal(msg)) => {
            writeln!(io.stderr, "hexdump: {msg}")?;
            Ok(Act::Exit(1))
        }
    }
}

type CmdError2 = std::io::Error;

/// Resolve `--name` the way getopt_long does: exact, else a unique prefix
/// (or several prefixes of the same option).
fn match_long(name: &str) -> Result<(HasArg, char, &'static str), Vec<&'static str>> {
    if let Some(&(full, has, val)) = LONGOPTS.iter().find(|(n, _, _)| *n == name) {
        return Ok((has, val, full));
    }
    let cands: Vec<&(&str, HasArg, char)> = LONGOPTS
        .iter()
        .filter(|(n, _, _)| n.starts_with(name))
        .collect();
    match cands.as_slice() {
        [] => Err(Vec::new()),
        [only] => Ok((only.1, only.2, only.0)),
        many => {
            let first = many[0];
            if many.iter().all(|c| c.1 == first.1 && c.2 == first.2) {
                Ok((first.1, first.2, first.0))
            } else {
                Err(many.iter().map(|c| c.0).collect())
            }
        }
    }
}

/// parse_args(): getopt_long over "bcCde:f:L::n:os:vxhV" with the long
/// table, applying each option as it is met. Ok(operands) or the exit
/// status of an option that ended the run.
fn parse_args(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    hex: &mut Hex,
    colormode: &mut ColorMode,
    vflag: &mut VFlag,
) -> Result<Result<Vec<String>, u32>, std::io::Error> {
    let posixly = ctx.env.get("POSIXLY_CORRECT").is_some();
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut operands: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < words.len() {
        let arg = words[i].clone();
        if arg == "--" {
            operands.extend(words[i + 1..].iter().cloned());
            break;
        }
        if arg.len() < 2 || !arg.starts_with('-') {
            if posixly {
                operands.extend(words[i..].iter().cloned());
                break;
            }
            operands.push(arg);
            i += 1;
            continue;
        }
        if let Some(body) = arg.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            let (has, val, full) = match match_long(name) {
                Ok(m) => m,
                Err(cands) if cands.is_empty() => {
                    let msg = argopt::unrecognized_option(ctx, &arg);
                    usage_error(ctx, io, "hexdump", &msg)?;
                    return Ok(Err(1));
                }
                Err(cands) => {
                    let list: Vec<String> = cands.iter().map(|c| format!("'--{c}'")).collect();
                    let msg = argopt::ambiguous_option(ctx, &arg, &list.join(" "));
                    usage_error(ctx, io, "hexdump", &msg)?;
                    return Ok(Err(1));
                }
            };
            let optarg = match has {
                HasArg::No => {
                    if inline.is_some() {
                        let msg = argopt::option_no_argument(ctx, &format!("--{full}"));
                        usage_error(ctx, io, "hexdump", &msg)?;
                        return Ok(Err(1));
                    }
                    None
                }
                HasArg::Required => match inline {
                    Some(v) => Some(v),
                    None if i + 1 < words.len() => {
                        i += 1;
                        Some(words[i].clone())
                    }
                    None => {
                        let msg = argopt::option_requires_argument(ctx, &format!("--{full}"));
                        usage_error(ctx, io, "hexdump", &msg)?;
                        return Ok(Err(1));
                    }
                },
                HasArg::Optional => inline,
            };
            if let Act::Exit(rc) = act(ctx, io, hex, colormode, vflag, val, optarg.as_deref())? {
                return Ok(Err(rc));
            }
            i += 1;
            continue;
        }
        let chars: Vec<char> = arg.chars().skip(1).collect();
        let mut j = 0usize;
        while j < chars.len() {
            let c = chars[j];
            let Some(kind) = short_kind(c) else {
                let msg = argopt::invalid_option(ctx, &c.to_string());
                usage_error(ctx, io, "hexdump", &msg)?;
                return Ok(Err(1));
            };
            let rest: String = chars[j + 1..].iter().collect();
            let optarg = match kind {
                HasArg::No => {
                    j += 1;
                    None
                }
                HasArg::Required => {
                    j = chars.len();
                    if !rest.is_empty() {
                        Some(rest)
                    } else if i + 1 < words.len() {
                        i += 1;
                        Some(words[i].clone())
                    } else {
                        let msg = argopt::short_option_requires_argument(ctx, &c.to_string());
                        usage_error(ctx, io, "hexdump", &msg)?;
                        return Ok(Err(1));
                    }
                }
                HasArg::Optional => {
                    j = chars.len();
                    (!rest.is_empty()).then_some(rest)
                }
            };
            if let Act::Exit(rc) = act(ctx, io, hex, colormode, vflag, c, optarg.as_deref())? {
                return Ok(Err(rc));
            }
        }
        i += 1;
    }
    Ok(Ok(operands))
}

pub fn hexdump_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut hex = Hex {
        fss: Vec::new(),
        blocksize: 0,
        exitval: 0,
        length: -1,
        skip: 0,
        endfu: None,
        colors: false,
    };
    let mut colormode = ColorMode::Undef;
    let mut vflag = VFlag::First;
    let operands = match parse_args(args, io, ctx, &mut hex, &mut colormode, &mut vflag)? {
        Ok(operands) => operands,
        Err(rc) => return Ok(rc),
    };
    if hex.fss.is_empty() {
        for f in [HEX_OFFT, FMT_DEFAULT] {
            if let Err(Fatal(msg)) = add_fmt(ctx, f.as_bytes(), &mut hex) {
                writeln!(io.stderr, "hexdump: {msg}")?;
                return Ok(1);
            }
        }
    }
    // colors_init(): without a terminal only "always" turns colors on
    hex.colors = colormode == ColorMode::Always;

    // figure out the data block size
    let mut blocksize: i64 = 0;
    for k in 0..hex.fss.len() {
        match block_size(ctx, &hex.fss[k]) {
            Ok(b) => {
                hex.fss[k].bcnt = b;
                blocksize = blocksize.max(b);
            }
            Err(Fatal(msg)) => {
                writeln!(io.stderr, "hexdump: {msg}")?;
                return Ok(1);
            }
        }
    }
    hex.blocksize = blocksize.max(0) as usize;

    // rewrite the rules, do syntax checking
    for k in 0..hex.fss.len() {
        if let Err(Fatal(msg)) = rewrite_rules(ctx, &mut hex, k) {
            writeln!(io.stderr, "hexdump: {msg}")?;
            return Ok(1);
        }
    }

    // [native-glob] #1374: operands expand through the shared glob helper
    // under WINUX_SHELL_GLOB=native, like the 1.x body (util-linux itself
    // receives shell-expanded operands).
    let native_glob = winux_core::win32_env_get(ctx.env, "WINUX_SHELL_GLOB")
        .is_some_and(|v| v.to_string_lossy() == "native");
    let mut files: Vec<String> = Vec::new();
    for operand in operands {
        if native_glob && crate::glob::contains_wildcard(&operand) {
            if let Some(matches) = crate::glob::glob_expand_in(ctx, &operand) {
                files.extend(matches);
                continue;
            }
        }
        files.push(operand);
    }

    let mut reader = Reader {
        stdin: &mut *io.stdin,
        operands: files,
        idx: 0,
        done: false,
        stream: Stream::Stdin,
        name: String::new(),
        ateof: true,
        started: false,
        curp: Vec::new(),
        savp: Vec::new(),
        address: 0,
        eaddress: 0,
        vflag,
    };
    match display(ctx, &mut hex, &mut reader, &mut *io.stdout, &mut *io.stderr)? {
        Ok(()) => Ok(hex.exitval),
        Err(Fatal(msg)) => {
            writeln!(io.stderr, "hexdump: {msg}")?;
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    /// A scratch dir with the probe fixtures of the util-linux oracle runs.
    fn fixtures() -> ScratchCtx {
        let sc = ScratchCtx::new("hexdump");
        let files: [(&str, &[u8]); 8] = [
            ("a3", b"abc"),
            ("d5", b"defgh"),
            ("t32", b"0123456789abcdefABCDEFGHIJKLMNOP"),
            ("u5", b"\x80\xff\x00\x7f\x1b"),
            ("z64", &[0u8; 64]),
            (
                "fl",
                b"\x00\x00\x80\x3f\x00\x00\x80\xff\x00\x00\xc0\x7f\x00\x00\x00\x80",
            ),
            ("a36", b"abcdefghijklmnopqrstuvwxyz0123456789"),
            ("empty", b""),
        ];
        for (name, data) in files {
            std::fs::write(sc.path(name), data).unwrap();
        }
        sc
    }

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let ctx = sc.ctx();
        let mut io = MemIo::new(stdin);
        let rc = hexdump_cmd(&os(args), &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    fn out(sc: &ScratchCtx, args: &[&str]) -> String {
        let (rc, text, err) = run_in(sc, args, "");
        assert_eq!((rc, err.as_str()), (0, ""), "{args:?}");
        text
    }

    #[test]
    fn canonical_and_format_string() {
        let sc = fixtures();
        assert_eq!(
            run_in(&sc, &["-C"], "ABC").1,
            "00000000  41 42 43                                          |ABC|\n00000003\n"
        );
        // the last repetition drops the unit's trailing blank (nospace)
        assert_eq!(run_in(&sc, &["-e", "2/1 \"%02x \""], "AB").1, "41 42");
        assert_eq!(
            out(&sc, &["-e", "2/1 \"%02x \"", "t32"]),
            "30 3132 3334 3536 3738 3961 6263 6465 6641 4243 4445 4647 4849 4a4b 4c4d 4e4f 50"
        );
    }

    #[test]
    fn builtin_display_modes() {
        let sc = fixtures();
        assert_eq!(
            out(&sc, &["t32"]),
            "0000000 3130 3332 3534 3736 3938 6261 6463 6665\n\
             0000010 4241 4443 4645 4847 4a49 4c4b 4e4d 504f\n0000020\n"
        );
        assert_eq!(
            out(&sc, &["-x", "d5"]),
            "0000000    6564    6766    0068                                        \n0000005\n"
        );
        assert_eq!(
            out(&sc, &["-b", "a3"]),
            "0000000 141 142 143                                                    \n0000003\n"
        );
        assert_eq!(
            out(&sc, &["-c", "a3"]),
            "0000000   a   b   c                                                    \n0000003\n"
        );
        assert_eq!(
            out(&sc, &["-d", "a3"]),
            "0000000   25185   00099                                                \n0000003\n"
        );
        assert_eq!(
            out(&sc, &["-o", "a3"]),
            "0000000  061141  000143                                                \n0000003\n"
        );
        assert!(out(&sc, &["empty"]).is_empty());
    }

    // #1988 item 6: every display option adds its formats; -C -x prints
    // both per block and the last %_A wins.
    #[test]
    fn display_modes_stack_in_argv_order() {
        let sc = fixtures();
        assert_eq!(
            out(&sc, &["-C", "-x", "a3"]),
            "00000000  61 62 63                                          |abc|\n\
             0000000    6261    0063                                                \n0000003\n"
        );
        assert_eq!(
            out(&sc, &["-x", "-C", "a3"]),
            "0000000    6261    0063                                                \n\
             00000000  61 62 63                                          |abc|\n00000003\n"
        );
        assert_eq!(
            out(&sc, &["-b", "-c", "a3"]),
            "0000000 141 142 143                                                    \n\
             0000000   a   b   c                                                    \n0000003\n"
        );
    }

    // #1988 items 1-2: %_a is the current offset; %_A prints once, at the
    // end, and its unit is skipped for every block.
    #[test]
    fn offset_conversions() {
        let sc = fixtures();
        assert_eq!(
            out(&sc, &["-e", "\"%07_ax \" 3/1 \"%02x \" \"\\n\"", "a3"]),
            "0000000 61 62 63\n"
        );
        assert_eq!(
            out(&sc, &["-e", "\"%07_ad \" 3/1 \"%02x \" \"\\n\"", "a3"]),
            "0000000 61 62 63\n"
        );
        assert_eq!(
            out(&sc, &["-e", "3/1 \"%02x \" \"%_Ax\\n\"", "a3"]),
            "61 62 633\n"
        );
        assert_eq!(
            out(
                &sc,
                &["-e", "\"%_Ax\\n\"", "-e", "3/1 \"%02x \" \"\\n\"", "a3"]
            ),
            "61 62 63\n3\n"
        );
    }

    // #1988 item 3: %_u names the control bytes; %_c escapes them.
    #[test]
    fn u_c_and_p_conversions() {
        let sc = fixtures();
        assert_eq!(
            out(&sc, &["-e", "5/1 \"%_u \" \"\\n\"", "u5"]),
            "80 ff nul del esc\n"
        );
        assert_eq!(
            out(&sc, &["-e", "5/1 \"%_c \" \"\\n\"", "u5"]),
            "200 377 \\0 177 033\n"
        );
        assert_eq!(
            out(&sc, &["-e", "4/1 \"%_p\"", "-e", "\"\\n\"", "u5"]),
            "....\n.\n"
        );
        assert_eq!(
            run_in(&sc, &["-e", "3/1 \"%-5_u|\"", "-e", "\"\\n\""], "\u{1}a").1,
            "soh  |a    |     |\n"
        );
    }

    // #1988 item 4: a skip at or past the end still prints the end offset.
    #[test]
    fn skip_at_or_past_the_end() {
        let sc = fixtures();
        for skip in ["3", "100", "4294967295"] {
            assert_eq!(out(&sc, &["-s", skip, "a3"]), "0000003\n", "{skip}");
        }
        assert_eq!(out(&sc, &["-C", "-s", "3", "a3"]), "00000003\n");
        // the skip spans operands
        assert_eq!(
            out(&sc, &["-s", "4", "a3", "d5"]),
            "0000004 6665 6867                              \n0000008\n"
        );
    }

    // #1988 item 5: "-" is a file name, not stdin.
    #[test]
    fn dash_is_an_ordinary_operand() {
        let sc = fixtures();
        assert_eq!(
            run_in(&sc, &["-"], "stdin bytes"),
            (
                1,
                String::new(),
                "hexdump: -: No such file or directory\n\
                 hexdump: all input file arguments failed\n"
                    .to_string()
            )
        );
        assert_eq!(
            run_in(&sc, &["a3", "-"], ""),
            (
                1,
                "0000000 6261 0063                              \n0000003\n".to_string(),
                "hexdump: -: No such file or directory\n".to_string()
            )
        );
    }

    // #1988 item 8: a directory warns at read time and keeps rc 0.
    #[test]
    fn directory_operand_warns_with_status_0() {
        let sc = fixtures();
        std::fs::create_dir(sc.path("dir")).unwrap();
        assert_eq!(
            run_in(&sc, &["dir"], ""),
            (
                0,
                String::new(),
                "hexdump: dir: Is a directory\n".to_string()
            )
        );
        assert_eq!(run_in(&sc, &["-C", "dir"], "").0, 0);
    }

    // #1988 item 9: the util-linux long options.
    #[test]
    fn long_options() {
        let sc = fixtures();
        assert_eq!(out(&sc, &["--canonical", "a3"]), out(&sc, &["-C", "a3"]));
        assert_eq!(
            out(&sc, &["--one-byte-octal", "a3"]),
            out(&sc, &["-b", "a3"])
        );
        assert_eq!(
            out(&sc, &["--one-byte-char", "a3"]),
            out(&sc, &["-c", "a3"])
        );
        assert_eq!(
            out(&sc, &["--two-bytes-decimal", "a3"]),
            out(&sc, &["-d", "a3"])
        );
        assert_eq!(
            out(&sc, &["--two-bytes-octal", "a3"]),
            out(&sc, &["-o", "a3"])
        );
        assert_eq!(
            out(&sc, &["--two-bytes-hex", "a3"]),
            out(&sc, &["-x", "a3"])
        );
        assert_eq!(out(&sc, &["--format", "\"%02x\"", "a3"]), "636261");
        assert_eq!(out(&sc, &["--format=\"%02x\"", "a3"]), "636261");
        assert_eq!(
            out(&sc, &["--length", "2", "-C", "a3"]),
            "00000000  61 62                                             |ab|\n00000002\n"
        );
        assert_eq!(
            out(&sc, &["--skip", "1", "-C", "a3"]),
            "00000001  62 63                                             |bc|\n00000003\n"
        );
        assert_eq!(out(&sc, &["--can", "a3"]), out(&sc, &["-C", "a3"]));
        assert_eq!(
            out(&sc, &["--no-squeezing", "-C", "z64"]).lines().count(),
            5
        );
        assert_eq!(
            run_in(&sc, &["--form", "x", "a3"], ""),
            (
                1,
                String::new(),
                "hexdump: option '--form' is ambiguous; possibilities: '--format' \
                 '--format-file'\nTry 'hexdump --help' for more information.\n"
                    .to_string()
            )
        );
        assert_eq!(
            run_in(&sc, &["--bogus", "a3"], "").2,
            "hexdump: unrecognized option '--bogus'\nTry 'hexdump --help' for more information.\n"
        );
        assert_eq!(
            run_in(&sc, &["-q", "a3"], "").2,
            "hexdump: invalid option -- 'q'\nTry 'hexdump --help' for more information.\n"
        );
        assert_eq!(
            run_in(&sc, &["-e"], "").2,
            "hexdump: option requires an argument -- 'e'\nTry 'hexdump --help' for more \
             information.\n"
        );
        assert_eq!(
            run_in(&sc, &["--canonical=x", "a3"], "").2,
            "hexdump: option '--canonical' doesn't allow an argument\nTry 'hexdump --help' \
             for more information.\n"
        );
    }

    // #1988 item 10: -L/--color[=WHEN] drive the _L[...] color units.
    #[test]
    fn color_units() {
        let sc = fixtures();
        let fmt = |unit: &str| format!("3/1 \"%02x_L[{unit}] \" \"\\n\"");
        let colored = |unit: &str| out(&sc, &["--color=always", "-e", fmt(unit).as_str(), "a3"]);
        assert_eq!(
            colored("red"),
            "\x1b[31m61\x1b[0m \x1b[31m62\x1b[0m \x1b[31m63\x1b[0m\n"
        );
        assert_eq!(colored("red:0x62"), "61 \x1b[31m62\x1b[0m 63\n");
        assert_eq!(colored("green@1"), "61 \x1b[32m62\x1b[0m 63\n");
        assert_eq!(
            colored("!blue:0x61"),
            "61 \x1b[34m62\x1b[0m \x1b[34m63\x1b[0m\n"
        );
        assert_eq!(colored("red:b"), "61 \x1b[31m62\x1b[0m 63\n");
        assert_eq!(
            colored("blue:0x61,green:0x62"),
            "\x1b[34m61\x1b[0m \x1b[32m62\x1b[0m 63\n"
        );
        // util-linux's color table never finds "white"; unknown names color
        // nothing
        assert_eq!(colored("white"), "61 62 63\n");
        assert_eq!(colored("bogusname"), "61 62 63\n");
        assert_eq!(
            out(
                &sc,
                &[
                    "--color=always",
                    "-e",
                    "\"%_ax_L[yellow] \" 3/1 \"%02x \" \"\\n\"",
                    "a3"
                ]
            ),
            "\x1b[1;33m0\x1b[0m 61 62 63\n"
        );
        for spelling in ["-Lalways", "-L=always", "--color=Always"] {
            assert_eq!(
                out(&sc, &[spelling, "-e", fmt("red").as_str(), "a3"]),
                colored("red"),
                "{spelling}"
            );
        }
        // without colors the units are skipped quietly
        let quiet: [&[&str]; 4] = [
            &["-e"],
            &["--color", "-e"],
            &["--color=never", "-e"],
            &["-L", "-e"],
        ];
        let red = fmt("red");
        for args in quiet {
            let mut argv = args.to_vec();
            argv.push(red.as_str());
            argv.push("a3");
            assert_eq!(out(&sc, &argv), "61 62 63\n", "{args:?}");
        }
        assert_eq!(
            run_in(&sc, &["--color=bogus", "-C", "a3"], "").2,
            "hexdump: unsupported color mode: 'bogus'\n"
        );
        assert_eq!(
            run_in(&sc, &["-e", "3/1 \"%02x_L[red \" \"\\n\"", "a3"], "").2,
            "hexdump: bad conversion character %_L\n"
        );
    }

    #[test]
    fn squeeze_and_v() {
        let sc = fixtures();
        assert_eq!(
            out(&sc, &["-C", "z64"]),
            "00000000  00 00 00 00 00 00 00 00  00 00 00 00 00 00 00 00  |................|\n\
             *\n00000040\n"
        );
        assert_eq!(out(&sc, &["-v", "-C", "z64"]).lines().count(), 5);
    }

    #[test]
    fn integer_and_string_conversions() {
        let sc = fixtures();
        assert_eq!(
            out(&sc, &["-e", "4/1 \"%2d\"", "-e", "\"\\n\"", "u5"]),
            "-128-1 0127\n27      \n"
        );
        assert_eq!(
            out(&sc, &["-e", "2/2 \"%6d\" \"\\n\"", "u5"]),
            "  -128 32512\n    27      \n"
        );
        assert_eq!(
            out(&sc, &["-e", "1/4 \"%u\" \"\\n\"", "u5"]),
            "2130771840\n27\n"
        );
        assert_eq!(
            out(&sc, &["-e", "\"%5.2s|\" \"\\n\"", "a3"]),
            "   ab|\n    c|\n"
        );
        assert_eq!(
            out(&sc, &["-e", "4/1 \"%#o \" \"\\n\"", "a3"]),
            "0141 0142 0143 \n"
        );
        assert_eq!(
            out(&sc, &["-e", "4/1 \"%+d \" \"\\n\"", "a3"]),
            "+97 +98 +99 \n"
        );
        assert_eq!(
            out(&sc, &["-e", "4/1 \"%-4x|\" \"\\n\"", "a3"]),
            "61  |62  |63  |    |\n"
        );
        assert_eq!(out(&sc, &["-e", "\"%3.3d\"", "a3"]), "6513249");
        // %c and %s pad with blanks even with the 0 flag
        assert_eq!(
            run_in(&sc, &["-e", "3/1 \"%05c|\"", "-e", "\"\\n\""], "abc").1,
            "    a|    b|    c|\n"
        );
        // a format consuming no input prints nothing, quietly
        assert_eq!(
            run_in(&sc, &["-e", "\"hello\"", "a3"], ""),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn float_conversions() {
        let sc = fixtures();
        assert_eq!(
            out(
                &sc,
                &[
                    "-e",
                    "1/4 \"%E\\n\" 1/4 \"%G\\n\" 1/4 \"%e\\n\" 1/4 \"%f\\n\"",
                    "fl"
                ]
            ),
            "1.000000E+00\n-INF\nnan\n-0.000000\n"
        );
        assert_eq!(
            out(
                &sc,
                &[
                    "-e",
                    "1/4 \"%+.3e|\" 1/4 \"%10.2f|\" 1/4 \"%#g|\" 1/4 \"%08.2f|\\n\"",
                    "fl"
                ]
            ),
            "+1.000e+00|      -inf|nan|-0000.00|\n"
        );
        assert_eq!(
            out(&sc, &["-e", "1/4 \"%e\\n\"", "a36"]),
            "1.677800e+22\n4.371022e+24\n1.138400e+27\n2.964017e+29\n7.715145e+31\n\
             2.007656e+34\n2.568099e-09\n6.712972e-07\n1.756818e-04\n"
        );
        assert_eq!(
            out(&sc, &["-e", "1/4 \"%g\\n\"", "a36"]),
            "1.6778e+22\n4.37102e+24\n1.1384e+27\n2.96402e+29\n7.71514e+31\n2.00766e+34\n\
             2.5681e-09\n6.71297e-07\n0.000175682\n"
        );
        assert!(out(&sc, &["-e", "1/8 \"%f\\n\"", "a36"]).starts_with(
            "854088322303612443556132715409010294045862401565373483563722442514961219602051"
        ));
    }

    // #1988 item 7: util-linux's diagnostics, and -e with no consuming
    // conversion is quiet.
    #[test]
    fn format_diagnostics() {
        let sc = fixtures();
        let err = |fmt: &str| {
            let (rc, text, err) = run_in(&sc, &["-e", fmt, "a3"], "");
            assert_eq!((rc, text.as_str()), (1, ""), "{fmt}");
            err
        };
        assert_eq!(err("\"%q\""), "hexdump: bad conversion character %q\n");
        assert_eq!(err("\"%_q\""), "hexdump: bad conversion character %_q\n");
        assert_eq!(err("\"%_Aq\""), "hexdump: bad conversion character %_Aq\n");
        assert_eq!(err("\"%_\""), "hexdump: bad conversion character %_\n");
        assert_eq!(err("\"%%\""), "hexdump: bad conversion character %%\n");
        assert_eq!(
            err("1/8 \"%llx\""),
            "hexdump: bad conversion character %l\n"
        );
        assert_eq!(
            err("/3 \"%d\""),
            "hexdump: bad byte count for conversion character d\n"
        );
        assert_eq!(
            err("/2 \"%c\""),
            "hexdump: bad byte count for conversion character c\n"
        );
        assert_eq!(
            err("\"%s\""),
            "hexdump: %s requires a precision or a byte count\n"
        );
        assert_eq!(
            err("/1 \"%x %x\""),
            "hexdump: byte count with multiple conversion characters\n"
        );
        assert_eq!(err("bad"), "hexdump: bad format {bad}\n");
        assert_eq!(err("16/1\"%02x\""), "hexdump: bad format {16/1\"%02x\"}\n");
        assert_eq!(err("\"%"), "hexdump: bad format {\"%}\n");
        assert_eq!(err("\"%5\""), "hexdump: bad format {%5}\n");
    }

    #[test]
    fn format_files() {
        let sc = fixtures();
        std::fs::write(sc.path("ff"), "bad\n").unwrap();
        assert_eq!(
            run_in(&sc, &["-f", "ff", "a3"], "").2,
            "hexdump: bad format {bad\n}\n"
        );
        std::fs::write(sc.path("ff2"), "# comment\n\n  \"%02x\"\n").unwrap();
        assert_eq!(out(&sc, &["-f", "ff2", "a3"]), "636261");
        assert_eq!(
            run_in(&sc, &["-f", "nonexist", "a3"], "").2,
            "hexdump: can't read nonexist: No such file or directory\n"
        );
    }

    #[test]
    fn size_values_follow_strtosize() {
        assert_eq!(parse_size(b"0x10"), Ok(16));
        assert_eq!(parse_size(b"010"), Ok(8));
        assert_eq!(parse_size(b" 3"), Ok(3));
        assert_eq!(parse_size(b"+3"), Ok(3));
        assert_eq!(parse_size(b"1K"), Ok(1024));
        assert_eq!(parse_size(b"1k"), Ok(1024));
        assert_eq!(parse_size(b"1KiB"), Ok(1024));
        assert_eq!(parse_size(b"1Kib"), Ok(1024));
        assert_eq!(parse_size(b"1KB"), Ok(1000));
        assert_eq!(parse_size(b"1Kb"), Ok(1000));
        assert_eq!(parse_size(b"1M"), Ok(1 << 20));
        assert_eq!(parse_size(b"1.5K"), Ok(1536));
        let einval = Err("Invalid argument");
        let erange = Err("Numerical result out of range");
        for bad in [
            &b""[..],
            b"bogus",
            b"-1",
            b".5K",
            b"1Ki",
            b"1.5",
            b"1.0",
            b"0.0",
            b"1Q",
        ] {
            assert_eq!(parse_size(bad), einval, "{}", lossy(bad));
        }
        assert_eq!(parse_size(b"1Z"), erange);
        assert_eq!(parse_size(b"2Y"), erange);
        assert_eq!(parse_size(b"99999999999999999999"), erange);
        let sc = fixtures();
        assert_eq!(
            run_in(&sc, &["-n", "bogus", "a3"], "").2,
            "hexdump: failed to parse length: 'bogus': Invalid argument\n"
        );
        assert_eq!(
            run_in(&sc, &["-s", "1Z", "a3"], "").2,
            "hexdump: failed to parse offset: '1Z': Numerical result out of range\n"
        );
    }

    #[test]
    fn help_and_version() {
        let sc = fixtures();
        let (rc, text, _) = run_in(&sc, &["-h"], "");
        assert_eq!(rc, 0);
        assert!(text.starts_with("\nUsage:\n hexdump [options] <file>...\n"));
        assert!(text.ends_with("\nFor more details see hexdump(1).\n"));
        assert_eq!(run_in(&sc, &["--help"], "").1, text);
        assert_eq!(
            run_in(&sc, &["-V"], ""),
            (
                0,
                "hexdump from util-linux 2.39.3\n".to_string(),
                String::new()
            )
        );
        assert_eq!(
            run_in(&sc, &["--version"], "").1,
            "hexdump from util-linux 2.39.3\n"
        );
        // the first terminating option wins in argv order
        assert_eq!(run_in(&sc, &["-e", "bad", "-h"], "").0, 1);
        assert_eq!(run_in(&sc, &["-h", "-e", "bad"], "").0, 0);
    }

    #[test]
    fn stdin_skip_and_length() {
        let sc = fixtures();
        let (rc, text, _) = run_in(&sc, &["-s", "4", "-n", "2", "-C"], "0123456789");
        assert_eq!(rc, 0);
        assert!(text.starts_with("00000004  34 35"));
        assert!(text.contains("|45|"));
        assert!(text.ends_with("00000006\n"));
    }
}
