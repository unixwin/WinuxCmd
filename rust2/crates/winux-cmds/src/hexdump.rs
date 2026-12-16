//! `hexdump` — display file contents in hexadecimal, decimal, octal, or ASCII (`#1488`).
//!
//! Ported from `src/commands/hexdump.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "one-byte-octal",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "one-byte-char",
        takes_value: false,
    },
    OptSpec {
        short: Some('C'),
        long: "canonical",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "two-bytes-decimal",
        takes_value: false,
    },
    OptSpec {
        short: Some('o'),
        long: "two-bytes-octal",
        takes_value: false,
    },
    OptSpec {
        short: Some('x'),
        long: "two-bytes-hex",
        takes_value: false,
    },
    OptSpec {
        short: Some('e'),
        long: "format",
        takes_value: true,
    },
    OptSpec {
        short: Some('f'),
        long: "format-file",
        takes_value: true,
    },
    OptSpec {
        short: Some('n'),
        long: "length",
        takes_value: true,
    },
    OptSpec {
        short: Some('s'),
        long: "skip",
        takes_value: true,
    },
    OptSpec {
        short: Some('v'),
        long: "no-squeezing",
        takes_value: false,
    },
    OptSpec {
        short: Some('L'),
        long: "color",
        takes_value: false,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
];

const HELP: &str = concat!(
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

/// `hexdump--version`, probed from util-linux 2.39.3 (Ubuntu 24.04); hexdump
/// is a util-linux/bsdextrautils tool, so it prints that identity, not a
/// coreutils one.
const VERSION: &str = "hexdump from util-linux 2.39.3\n";

#[derive(Clone, Copy, PartialEq, Eq)]
enum DisplayMode {
    Octal1,
    Char,
    Canonical,
    Decimal2,
    Octal2,
    DefaultHex2,
    Hex2,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConvKind {
    Int,
    Char,
    Str,
    Addr,
    PrintOrDot,
    Escaped,
    /// `%_u`: escaped-ASCII *name* table (util-linux prints "nul"/"soh"/...,
    /// the byte itself when printable, hex for >= 0x80).
    Name,
    /// `%e`/`%E`/`%f`/`%F`/`%g`/`%G` floating-point display.
    Float,
}

#[derive(Clone)]
struct FmtItem {
    is_conversion: bool,
    literal: String,
    kind: ConvKind,
    conv: char,
    flags: String,
    color: Option<ColorSpec>,
}

#[derive(Clone)]
struct FormatUnit {
    count: i64,
    count_specified: bool,
    byte_count: usize,
    items: Vec<FmtItem>,
    consumes_input: bool,
}

#[derive(Default)]
struct FormatProgram {
    strings: Vec<Vec<FormatUnit>>,
}

// util-linux's escape() (hexdump-parse.c) never fails: the seven alphabetic
// escapes decode, `\\` keeps one backslash, and any other escape — including
// a trailing lone backslash — drops the backslash and keeps the character
// verbatim (probed 2.39.3: `-e '"a\qb"'` is the text `aqb`, accepted, and
// with no consuming unit it prints nothing at rc 0).
fn decode_format_escapes(raw: &str) -> String {
    let mut out = String::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            let ch = raw[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        i += 1;
        if i >= bytes.len() {
            break;
        }
        match bytes[i] {
            b'a' => out.push('\x07'),
            b'b' => out.push('\x08'),
            b'f' => out.push('\x0C'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'v' => out.push('\x0B'),
            _ => out.push(bytes[i] as char),
        }
        i += 1;
    }
    out
}

// util-linux's diagnostic shapes (hexdump-parse.c 2.39.3, the #1988 oracle):
//   badfmt(fmt)  -> "bad format {..}"          (structural: missing quote, a
//                                                 dangling `%` at body end, a
//                                                 count/count byte count not
//                                                 followed by white space)
//   badconv(ch)  -> "bad conversion character %.."  (the `%`-sequence text up
//                                                 to and including the bad
//                                                 character)
//   badcnt(ch)   -> "bad byte count for conversion character .."  ("d", "c",
//                                                 "_u", ...)
//   badsfmt()    -> "%s requires a precision or a byte count"
fn badfmt(text: &str) -> String {
    format!("bad format {{{text}}}")
}

fn badconv(text: &str) -> String {
    format!("bad conversion character %{text}")
}

fn badcnt(text: &str) -> String {
    format!("bad byte count for conversion character {text}")
}

fn parse_format_body(body: &str) -> Result<Vec<FmtItem>, String> {
    let s = decode_format_escapes(body);
    let bytes = s.as_bytes();
    let mut items = Vec::new();
    let mut literal = String::new();

    let flush_lit = |lit: &mut String, items: &mut Vec<FmtItem>| {
        if !lit.is_empty() {
            items.push(FmtItem {
                is_conversion: false,
                literal: std::mem::take(lit),
                kind: ConvKind::Int,
                conv: '\0',
                flags: String::new(),
                color: None,
            });
        }
    };

    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let ch = s[i..].chars().next().unwrap();
            literal.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if i + 1 < bytes.len() && bytes[i + 1] == b'%' {
            // util-linux does not fold `%%` to a literal percent: the second
            // `%` is simply a bad conversion character (probed 2.39.3:
            // `-e '"%%"'` fails with `bad conversion character %%`).
            return Err(badconv("%"));
        }
        flush_lit(&mut literal, &mut items);
        i += 1;
        let mut spec = String::new();
        while i < bytes.len() && matches!(bytes[i], b'-' | b'+' | b' ' | b'#' | b'0' | b'\'') {
            spec.push(bytes[i] as char);
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            spec.push(bytes[i] as char);
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            spec.push('.');
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                spec.push(bytes[i] as char);
                i += 1;
            }
        }
        if i >= bytes.len() {
            // A `%` left dangling at the end of the body is a structural
            // error: util-linux's block_size phase reports it with the whole
            // body echoed (probed 2.39.3: `-e '"abc%"'` is
            // `bad format {abc%}`).
            return Err(badfmt(&s));
        }
        let mut kind;
        let mut conv;
        if bytes[i] == b'_' {
            if i + 1 >= bytes.len() {
                return Err(badconv("_"));
            }
            let special = bytes[i + 1];
            match special {
                b'A' | b'a' => {
                    kind = ConvKind::Addr;
                    if i + 2 >= bytes.len() {
                        // A bare `%_a`/`%_A` is accepted: util-linux's
                        // first_letter("") succeeds on the NUL, the address
                        // unit renders nothing, and an address-only program
                        // prints nothing at rc 0 (probed 2.39.3). The '\0'
                        // radix marks it as rendering nothing.
                        conv = '\0';
                        i += 2;
                    } else if matches!(bytes[i + 2], b'd' | b'o' | b'x') {
                        conv = bytes[i + 2] as char;
                        i += 3;
                    } else {
                        return Err(badconv(&format!(
                            "_{}{}",
                            special as char,
                            bytes[i + 2] as char
                        )));
                    }
                }
                b'p' => {
                    kind = ConvKind::PrintOrDot;
                    conv = 'p';
                    i += 2;
                }
                b'u' => {
                    // util-linux %_u is the escaped-ASCII *name* table
                    // (nul, soh, ... del), not the %_c octal form.
                    kind = ConvKind::Name;
                    conv = 'u';
                    i += 2;
                }
                b'c' => {
                    kind = ConvKind::Escaped;
                    conv = 'c';
                    i += 2;
                }
                _ => return Err(badconv(&format!("_{}", special as char))),
            }
        } else {
            let c = bytes[i] as char;
            kind = match c {
                'd' | 'i' | 'o' | 'u' | 'x' | 'X' => ConvKind::Int,
                'c' => ConvKind::Char,
                's' => ConvKind::Str,
                'e' | 'E' | 'f' | 'F' | 'g' | 'G' => ConvKind::Float,
                _ => return Err(badconv(&(c.to_string()))),
            };
            conv = c;
            i += 1;
        }
        // An optional `_L[spec]` unit suffix colors this conversion. The
        // suffix is not printed; with color off the whole unit is dropped
        // (probed util-linux 2.39.3: `--color=never` prints plain bytes).
        let mut color = None;
        if s[i..].starts_with("_L[") {
            if let Some(end) = s[i..].find(']') {
                let spec_text = &s[i + 3..i + end];
                color = Some(parse_color_spec(spec_text).map_err(|e| e.to_string())?);
                i += end + 1;
            }
        }
        items.push(FmtItem {
            is_conversion: true,
            literal: String::new(),
            kind,
            conv,
            flags: spec,
            color,
        });
    }
    flush_lit(&mut literal, &mut items);
    Ok(items)
}

/// `_L[attr:value]` spec: a color name and an optional byte value the color
/// applies to (util-linux prints the SGR around a conversion whose byte
/// equals `value`, and plain otherwise).
#[derive(Clone, Debug)]
struct ColorSpec {
    sgr: &'static str,
    value: Option<u8>,
}

fn parse_color_spec(text: &str) -> Result<ColorSpec, &'static str> {
    let (name, value) = match text.split_once(':') {
        Some((n, v)) => (n, Some(v)),
        None => (text, None),
    };
    let sgr = match name {
        "black" => "30",
        "red" => "31",
        "green" => "32",
        "yellow" => "33",
        "blue" => "34",
        "magenta" => "35",
        "cyan" => "36",
        "white" => "37",
        _ => return Err("bad color name"),
    };
    let value = match value {
        None => None,
        Some(v) => {
            let v = v.trim();
            let parsed = if let Some(hex) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                v.parse::<u32>().ok()
            };
            Some(parsed.ok_or("bad color value")? as u8)
        }
    };
    Ok(ColorSpec { sgr, value })
}

// Whether the printf spec carries a `.N` precision (util-linux only accepts
// a bare `%s` when a precision or a byte count supplies its width).
fn has_precision(flags: &str) -> bool {
    match flags.find('.') {
        Some(dot) => flags[dot + 1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit()),
        None => false,
    }
}

fn parse_format_string(text: &str, program: &mut FormatProgram) -> Result<(), String> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let skip_ws = |idx: &mut usize| {
        while *idx < bytes.len() && bytes[*idx].is_ascii_whitespace() {
            *idx += 1;
        }
    };
    let mut units = Vec::new();
    skip_ws(&mut i);
    while i < bytes.len() {
        let mut count = 1i64;
        let mut count_specified = false;
        if bytes[i] == b'*' {
            count = -1;
            count_specified = true;
            i += 1;
        } else if bytes[i].is_ascii_digit() {
            count = 0;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                count = count * 10 + ((bytes[i] - b'0') as i64);
                i += 1;
            }
            count_specified = true;
            // The repetition count must be followed by white space or the
            // byte-count slash, and exactly that one separator is consumed
            // (hexdump-parse.c: `3"%d"` is bad format, `3 1 "%d"` means
            // repeat 3 with byte count 1 — probed 2.39.3).
            if i >= bytes.len() || !(bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
                return Err(badfmt(text));
            }
            i += 1;
            skip_ws(&mut i);
        }
        if i < bytes.len() && bytes[i] == b'/' {
            i += 1;
            skip_ws(&mut i);
        }
        // Optional byte count. A count of 0 (also spelled `/0`) means
        // "unspecified" and falls back to each conversion's default size,
        // exactly like util-linux's zero tfu->bcnt (probed 2.39.3: `-s`-free
        // `/0 "%d"` on abc prints the default 4-byte int).
        let mut byte_count = 0usize;
        if i < bytes.len() && bytes[i].is_ascii_digit() {
            let mut bcnt = 0u64;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                bcnt = bcnt
                    .saturating_mul(10)
                    .saturating_add((bytes[i] - b'0') as u64);
                i += 1;
            }
            // The byte count must be followed by white space (`/3"%d"` is
            // bad format, probed 2.39.3).
            if i >= bytes.len() || !bytes[i].is_ascii_whitespace() {
                return Err(badfmt(text));
            }
            i += 1;
            skip_ws(&mut i);
            byte_count = bcnt.min(usize::MAX as u64) as usize;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            return Err(badfmt(text));
        }
        i += 1;
        let body_start = i;
        // The C scanner ends the body at the next quote without honoring
        // backslash escapes (escape() runs on the slice afterwards), and a
        // missing closer is a structural badfmt error.
        loop {
            if i >= bytes.len() {
                return Err(badfmt(text));
            }
            if bytes[i] == b'"' {
                break;
            }
            i += 1;
        }
        let items = parse_format_body(&text[body_start..i])?;
        i += 1;
        // Per-conversion byte-count rules from rewrite_rules(): a byte count
        // outside a conversion's legal set is badcnt(<conversion text>), a
        // bare `%s` needs a precision or the byte count, and a byte count
        // with more than one conversion in the unit is rejected. Address
        // units take any byte count and do not participate in the count.
        let mut consuming = 0usize;
        let mut consumes_input = false;
        for item in &items {
            if item.is_conversion && item.kind != ConvKind::Addr {
                consumes_input = true;
                consuming += 1;
                match item.kind {
                    ConvKind::Int if byte_count != 0 && !matches!(byte_count, 1 | 2 | 4 | 8) => {
                        return Err(badcnt(&(item.conv.to_string())));
                    }
                    ConvKind::Float if byte_count != 0 && !matches!(byte_count, 4 | 8) => {
                        return Err(badcnt(&(item.conv.to_string())));
                    }
                    ConvKind::Char if byte_count > 1 => return Err(badcnt("c")),
                    ConvKind::Escaped if byte_count > 1 => return Err(badcnt("_c")),
                    ConvKind::Name if byte_count > 1 => return Err(badcnt("_u")),
                    ConvKind::PrintOrDot if byte_count > 1 => return Err(badcnt("_p")),
                    ConvKind::Str if byte_count == 0 && !has_precision(&item.flags) => {
                        return Err("%s requires a precision or a byte count".to_string());
                    }
                    _ => {}
                }
                if byte_count > 0 && consuming > 1 {
                    return Err("byte count with multiple conversion characters".to_string());
                }
            }
        }
        units.push(FormatUnit {
            count,
            count_specified,
            byte_count,
            items,
            consumes_input,
        });
        skip_ws(&mut i);
    }
    if !units.is_empty() {
        program.strings.push(units);
    }
    Ok(())
}

fn parse_size_value(text: &str) -> Result<usize, &'static str> {
    if text.is_empty() {
        return Err("Invalid argument");
    }
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    if bytes[pos] == b'+' {
        pos += 1;
    }
    let base: u64 = if bytes.len() - pos > 2
        && bytes[pos] == b'0'
        && (bytes[pos + 1] == b'x' || bytes[pos + 1] == b'X')
    {
        pos += 2;
        16
    } else if bytes.len() - pos > 1 && bytes[pos] == b'0' {
        8
    } else {
        10
    };

    let mut value = 0u64;
    let digits_begin = pos;
    while pos < bytes.len() {
        let c = bytes[pos];
        let digit = match c {
            b'0'..=b'9' => (c - b'0') as i32,
            b'a'..=b'f' if base == 16 => (c - b'a' + 10) as i32,
            b'A'..=b'F' if base == 16 => (c - b'A' + 10) as i32,
            _ => -1,
        };
        if digit < 0 || (digit as u64) >= base {
            break;
        }
        let d = digit as u64;
        if value > (u64::MAX - d) / base {
            return Err("Numerical result out of range");
        }
        value = value * base + d;
        pos += 1;
    }
    if pos == digits_begin {
        return Err("Invalid argument");
    }

    let mut frac_num = 0u64;
    let mut frac_denom = 1u64;
    let mut has_frac = false;
    if pos < bytes.len() && bytes[pos] == b'.' {
        let mut fpos = pos + 1;
        let mut f = 0u64;
        let mut denom = 1u64;
        let mut any = false;
        while fpos < bytes.len() && bytes[fpos].is_ascii_digit() {
            f = f
                .saturating_mul(10)
                .saturating_add((bytes[fpos] - b'0') as u64);
            denom = denom.saturating_mul(10);
            fpos += 1;
            any = true;
        }
        if !any {
            return Err("Invalid argument");
        }
        has_frac = true;
        frac_num = f;
        frac_denom = denom;
        pos = fpos;
        if pos >= bytes.len() {
            return Err("Invalid argument");
        }
    }
    if pos >= bytes.len() {
        return Ok(value as usize);
    }

    let suffix = &text[pos..];
    let sb = suffix.as_bytes();
    let power = match sb[0].to_ascii_uppercase() {
        b'K' => 1,
        b'M' => 2,
        b'G' => 3,
        b'T' => 4,
        b'P' => 5,
        b'E' => 6,
        _ => return Err("Invalid argument"),
    };
    let scale_base: u64 = if sb.len() == 3 && sb[1] == b'i' && matches!(sb[2], b'B' | b'b') {
        1024
    } else if sb.len() == 2 && matches!(sb[1], b'B' | b'b') {
        1000
    } else if sb.len() == 1 {
        1024
    } else {
        return Err("Invalid argument");
    };

    let mut scale = 1u64;
    for _ in 0..power {
        scale = scale
            .checked_mul(scale_base)
            .ok_or("Numerical result out of range")?;
    }
    let mut result = value
        .checked_mul(scale)
        .ok_or("Numerical result out of range")?;
    if has_frac {
        result = result.saturating_add(
            (scale / frac_denom) * frac_num + ((scale % frac_denom) * frac_num) / frac_denom,
        );
    }
    Ok(result as usize)
}

fn dump_lines<F>(data: &[u8], no_squeeze: bool, io: &mut Io, mut emit_line: F)
where
    F: FnMut(usize) -> String,
{
    let mut previous: Vec<u8> = Vec::new();
    let mut star_printed = false;
    let mut have_previous = false;
    let mut i = 0usize;
    while i < data.len() {
        let chunk_len = 16.min(data.len() - i);
        let chunk = &data[i..i + chunk_len];
        if !no_squeeze && have_previous && chunk_len == 16 && chunk == previous.as_slice() {
            if !star_printed {
                let _ = writeln!(io.stdout, "*");
                star_printed = true;
            }
            i += 16;
            continue;
        }
        let _ = writeln!(io.stdout, "{}", emit_line(i));
        previous.clear();
        previous.extend_from_slice(chunk);
        have_previous = chunk_len == 16;
        star_printed = false;
        i += 16;
    }
}

fn line_canonical(data: &[u8], base_offset: usize, i: usize) -> String {
    let mut line = format!("{:08x}  ", base_offset + i);
    for j in 0..16 {
        if i + j < data.len() {
            line.push_str(&format!("{:02x}", data[i + j]));
        } else {
            line.push_str("  ");
        }
        if j == 7 {
            line.push(' ');
        }
        if j < 15 {
            line.push(' ');
        }
    }
    line.push_str("  |");
    for j in 0..16 {
        if i + j >= data.len() {
            break;
        }
        let ch = data[i + j];
        line.push(if (32..=126).contains(&ch) {
            ch as char
        } else {
            '.'
        });
    }
    line.push('|');
    line
}

fn line_units2<F>(
    data: &[u8],
    base_offset: usize,
    i: usize,
    padded_words: bool,
    format_unit: F,
) -> String
where
    F: Fn(u16) -> String,
{
    let mut line = format!("{:07x} ", base_offset + i);
    let chunk = 16.min(data.len() - i);
    let blank_unit = " ".repeat(if padded_words {
        format_unit(0).len()
    } else {
        4
    });
    for j in (0..16).step_by(2) {
        let present = j < chunk;
        let mut val = 0u16;
        if present {
            val = data[i + j] as u16;
            if j + 1 < chunk {
                val |= (data[i + j + 1] as u16) << 8;
            }
        }
        if padded_words {
            if present {
                line.push_str(&format_unit(val));
            } else {
                line.push_str(&blank_unit);
            }
        } else {
            if j > 0 {
                line.push(' ');
            }
            if present {
                line.push_str(&format_unit(val));
            } else {
                line.push_str(&blank_unit);
            }
        }
    }
    if padded_words && line.ends_with(' ') {
        line.pop();
    }
    line
}

fn line_octal1(data: &[u8], base_offset: usize, i: usize) -> String {
    let mut line = format!("{:07x} ", base_offset + i);
    for j in 0..16 {
        if i + j < data.len() {
            line.push_str(&format!("{:03o} ", data[i + j]));
        } else {
            line.push_str("    ");
        }
    }
    if line.ends_with(' ') {
        line.pop();
    }
    line
}

fn line_char(data: &[u8], base_offset: usize, i: usize) -> String {
    let mut line = format!("{:07x} ", base_offset + i);
    for j in 0..16 {
        if i + j >= data.len() {
            line.push_str("    ");
            continue;
        }
        let ch = data[i + j];
        match ch {
            0 => line.push_str(" \\0 "),
            7 => line.push_str(" \\a "),
            8 => line.push_str(" \\b "),
            9 => line.push_str(" \\t "),
            10 => line.push_str(" \\n "),
            11 => line.push_str(" \\v "),
            12 => line.push_str(" \\f "),
            13 => line.push_str(" \\r "),
            32..=126 => line.push_str(&format!("  {} ", ch as char)),
            _ => line.push_str(&format!("{ch:03o} ")),
        }
    }
    if line.ends_with(' ') {
        line.pop();
    }
    line
}

/// Render one built-in display line for block `i` in `mode`.
fn builtin_line(data: &[u8], base_offset: usize, i: usize, mode: DisplayMode) -> String {
    match mode {
        DisplayMode::Canonical => line_canonical(data, base_offset, i),
        DisplayMode::DefaultHex2 => {
            line_units2(data, base_offset, i, false, |v| format!("{v:04x}"))
        }
        DisplayMode::Hex2 => line_units2(data, base_offset, i, true, |v| format!("   {v:04x} ")),
        DisplayMode::Octal2 => line_units2(data, base_offset, i, true, |v| format!(" {v:06o} ")),
        DisplayMode::Decimal2 => line_units2(data, base_offset, i, true, |v| format!("  {v:05} ")),
        DisplayMode::Octal1 => line_octal1(data, base_offset, i),
        DisplayMode::Char => line_char(data, base_offset, i),
    }
}

fn print_builtin(
    data: &[u8],
    base_offset: usize,
    modes: &[DisplayMode],
    no_squeeze: bool,
    had_input: bool,
    io: &mut Io,
) {
    let mut previous: Vec<u8> = Vec::new();
    let mut have_previous = false;
    let mut star_printed = false;
    let mut i = 0usize;
    while i < data.len() {
        let chunk_len = 16.min(data.len() - i);
        let chunk = &data[i..i + chunk_len];
        if !no_squeeze && have_previous && chunk_len == 16 && chunk == previous.as_slice() {
            if !star_printed {
                let _ = writeln!(io.stdout, "*");
                star_printed = true;
            }
            i += 16;
            continue;
        }
        for mode in modes {
            let _ = writeln!(io.stdout, "{}", builtin_line(data, base_offset, i, *mode));
        }
        previous.clear();
        previous.extend_from_slice(chunk);
        have_previous = chunk_len == 16;
        star_printed = false;
        i += 16;
    }
    if had_input {
        // The trailing offset line takes its width from the last stacked mode.
        let last = *modes.last().unwrap_or(&DisplayMode::DefaultHex2);
        if last == DisplayMode::Canonical {
            let _ = writeln!(io.stdout, "{:08x}", base_offset + data.len());
        } else {
            let _ = writeln!(io.stdout, "{:07x}", base_offset + data.len());
        }
    }
}

fn unit_byte_count(unit: &FormatUnit, item: &FmtItem) -> usize {
    if unit.byte_count > 0 {
        return unit.byte_count;
    }
    match item.kind {
        ConvKind::Char
        | ConvKind::Str
        | ConvKind::PrintOrDot
        | ConvKind::Escaped
        | ConvKind::Name => 1,
        _ => 4,
    }
}

fn parse_printf_spec(flags: &str) -> (bool, bool, bool, bool, bool, usize, Option<usize>) {
    let bytes = flags.as_bytes();
    let mut i = 0usize;
    let mut left = false;
    let mut plus = false;
    let mut space = false;
    let mut alt = false;
    let mut zero = false;
    while i < bytes.len() && matches!(bytes[i], b'-' | b'+' | b' ' | b'#' | b'0' | b'\'') {
        match bytes[i] {
            b'-' => left = true,
            b'+' => plus = true,
            b' ' => space = true,
            b'#' => alt = true,
            b'0' => zero = true,
            _ => {}
        }
        i += 1;
    }
    let mut width = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        width = width * 10 + ((bytes[i] - b'0') as usize);
        i += 1;
    }
    let mut prec = None;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let mut p = 0usize;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            p = p * 10 + ((bytes[i] - b'0') as usize);
            i += 1;
        }
        prec = Some(p);
    }
    (left, plus, space, alt, zero, width, prec)
}

fn format_int_like(flags: &str, conv: char, val_u64: u64, signed_i64: Option<i64>) -> String {
    let (left, plus, space, alt, zero, width, prec) = parse_printf_spec(flags);
    let (sign, digits) = if let Some(sv) = signed_i64 {
        let neg = sv < 0;
        let mag = sv.unsigned_abs();
        let s = if prec == Some(0) && mag == 0 {
            String::new()
        } else {
            format!("{mag}")
        };
        let pfx = if neg {
            "-"
        } else if plus {
            "+"
        } else if space {
            " "
        } else {
            ""
        };
        (pfx, s)
    } else {
        let mut s = if prec == Some(0) && val_u64 == 0 {
            String::new()
        } else {
            match conv {
                'o' => format!("{val_u64:o}"),
                'x' => format!("{val_u64:x}"),
                'X' => format!("{val_u64:X}"),
                _ => format!("{val_u64}"),
            }
        };
        let mut pfx = "";
        if alt && val_u64 != 0 {
            match conv {
                'o' => {
                    if !s.starts_with('0') {
                        s.insert(0, '0');
                    }
                }
                'x' => pfx = "0x",
                'X' => pfx = "0X",
                _ => {}
            }
        }
        (pfx, s)
    };

    let min_digits = prec.unwrap_or(0);
    let mut body = if digits.len() < min_digits {
        format!("{}{digits}", "0".repeat(min_digits - digits.len()))
    } else {
        digits
    };

    let total_len = sign.len() + body.len();
    if width <= total_len {
        return format!("{sign}{body}");
    }
    let pad = width - total_len;
    if left {
        format!("{sign}{body}{}", " ".repeat(pad))
    } else if zero && prec.is_none() {
        body = format!("{}{body}", "0".repeat(pad));
        format!("{sign}{body}")
    } else {
        format!("{}{sign}{body}", " ".repeat(pad))
    }
}

fn format_int_conversion(item: &FmtItem, bits: u64, bcnt: usize) -> String {
    let is_signed = matches!(item.conv, 'd' | 'i');
    if bcnt >= 8 {
        if is_signed {
            format_int_like(&item.flags, item.conv, bits, Some(bits as i64))
        } else {
            format_int_like(&item.flags, item.conv, bits, None)
        }
    } else {
        let width_bits = bcnt * 8;
        let mask = if width_bits >= 64 {
            u64::MAX
        } else {
            (1u64 << width_bits) - 1
        };
        let truncated = bits & mask;
        if is_signed {
            let sign_bit = 1u64 << (width_bits - 1);
            let sv = if (truncated & sign_bit) != 0 {
                (truncated as i64) - ((1u64 << width_bits) as i64)
            } else {
                truncated as i64
            };
            format_int_like(&item.flags, item.conv, truncated, Some(sv))
        } else {
            format_int_like(&item.flags, item.conv, truncated, None)
        }
    }
}

fn escaped_char(byte: u8) -> String {
    match byte {
        0 => "\\0".to_string(),
        7 => "\\a".to_string(),
        8 => "\\b".to_string(),
        9 => "\\t".to_string(),
        10 => "\\n".to_string(),
        11 => "\\v".to_string(),
        12 => "\\f".to_string(),
        13 => "\\r".to_string(),
        32..=126 => (byte as char).to_string(),
        _ => format!("{byte:03o}"),
    }
}

/// `%_u` name table, probed byte by byte from util-linux 2.39.3:
/// the ASCII control mnemonics for 0..=31, the printable character for
/// 32..=126, "del" for 127, and two-digit hex above that.
fn escaped_name(byte: u8) -> String {
    const NAMES: [&str; 32] = [
        "nul", "soh", "stx", "etx", "eot", "enq", "ack", "bel", "bs", "ht", "lf", "vt", "ff", "cr",
        "so", "si", "dle", "dc1", "dc2", "dc3", "dc4", "nak", "syn", "etb", "can", "em", "sub",
        "esc", "fs", "gs", "rs", "us",
    ];
    if (byte as usize) < 32 {
        return NAMES[byte as usize].to_string();
    }
    match byte {
        32..=126 => (byte as char).to_string(),
        127 => "del".to_string(),
        _ => format!("{byte:02x}"),
    }
}

/// C-style `%e`/`%f`/`%g` for the hexdump float conversions, matching
/// glibc's default 6-digit precision (probed util-linux 2.39.3:
/// `-e '1/4 "%e\n"'` on 1.0f prints "1.000000e+00").
fn format_float(item: &FmtItem, value: f64) -> String {
    let (left, plus, space, _, zero, width, prec) = parse_printf_spec(&item.flags);
    let prec = prec.unwrap_or(6);
    let mut body = match item.conv {
        'e' | 'E' => {
            let s = format!("{value:.prec$e}");
            // Rust renders "1e0"/"1.5e-7"; C wants a signed, 2+ digit exponent.
            match s.split_once('e') {
                Some((mant, exp)) => {
                    let exp: i32 = exp.parse().unwrap_or(0);
                    let sign = if exp < 0 { '-' } else { '+' };
                    format!("{mant}e{sign}{:02}", exp.abs())
                }
                None => s,
            }
        }
        'f' | 'F' => format!("{value:.prec$}"),
        _ => {
            // %g: shortest of %e/%f form with trailing zeros stripped.
            let s = format!("{value:.prec$}");
            if s.contains('.') {
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            } else {
                s
            }
        }
    };
    if item.conv.is_ascii_uppercase() {
        body = body.to_uppercase();
    }
    let sign = if value.is_sign_negative() || value == 0.0 && value.is_sign_negative() {
        ""
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };
    let total = sign.len() + body.len();
    if width <= total {
        return format!("{sign}{body}");
    }
    let pad = width - total;
    if left {
        format!("{sign}{body}{}", " ".repeat(pad))
    } else if zero {
        format!("{sign}{}{body}", "0".repeat(pad))
    } else {
        format!("{}{sign}{body}", " ".repeat(pad))
    }
}

fn pad_field(text: String, item: &FmtItem) -> String {
    let (left, _, _, _, _, width, _) = parse_printf_spec(&item.flags);
    if width <= text.len() {
        return text;
    }
    let padding = " ".repeat(width - text.len());
    if left {
        format!("{text}{padding}")
    } else {
        format!("{padding}{text}")
    }
}

fn apply_unit(
    unit: &FormatUnit,
    data: &[u8],
    base_offset: usize,
    cursor: &mut usize,
    color: bool,
    out: &mut String,
) -> bool {
    let mut local = *cursor;
    let mut rendered = String::new();
    let mut first_consume = true;
    for item in &unit.items {
        if !item.is_conversion {
            rendered.push_str(&item.literal);
            continue;
        }
        if item.kind == ConvKind::Addr {
            if item.conv == '\0' {
                // The accepted bare `%_a`/`%_A` quirk: the address unit
                // renders nothing (probed util-linux 2.39.3).
                continue;
            }
            let offset = (base_offset + local) as u64;
            if item.conv == 'd' {
                rendered.push_str(&format_int_like(
                    &item.flags,
                    'd',
                    offset,
                    Some(offset as i64),
                ));
            } else {
                rendered.push_str(&format_int_like(&item.flags, item.conv, offset, None));
            }
            continue;
        }
        let bcnt = unit_byte_count(unit, item);
        if local >= data.len() && first_consume {
            return false;
        }
        first_consume = false;
        let avail = if local >= data.len() {
            0
        } else {
            bcnt.min(data.len() - local)
        };
        let mut cell = String::new();
        match item.kind {
            ConvKind::Int => {
                let mut bits = 0u64;
                for k in 0..avail {
                    bits |= (data[local + k] as u64) << (8 * k);
                }
                cell.push_str(&format_int_conversion(item, bits, bcnt));
            }
            ConvKind::Char => {
                let mut seg = String::new();
                for k in 0..avail {
                    seg.push(data[local + k] as char);
                }
                cell.push_str(&pad_field(seg, item));
            }
            ConvKind::Str => {
                let mut seg = String::new();
                for k in 0..avail {
                    let b = data[local + k];
                    if b == 0 {
                        break;
                    }
                    seg.push(b as char);
                }
                cell.push_str(&pad_field(seg, item));
            }
            ConvKind::PrintOrDot => {
                if avail > 0 {
                    let b = data[local];
                    cell.push(if (32..=126).contains(&b) {
                        b as char
                    } else {
                        '.'
                    });
                }
            }
            ConvKind::Escaped => {
                if avail > 0 {
                    cell.push_str(&pad_field(escaped_char(data[local]), item));
                }
            }
            ConvKind::Name => {
                if avail > 0 {
                    cell.push_str(&pad_field(escaped_name(data[local]), item));
                }
            }
            ConvKind::Float => {
                let mut bits = [0u8; 8];
                let n = avail.min(8);
                bits[..n].copy_from_slice(&data[local..local + n]);
                let raw = u64::from_le_bytes(bits);
                let v = if bcnt <= 4 {
                    f32::from_bits(raw as u32) as f64
                } else {
                    f64::from_bits(raw)
                };
                cell.push_str(&format_float(item, v));
            }
            ConvKind::Addr => {}
        }
        if let Some(spec) = &item.color {
            let applies = match spec.value {
                None => true,
                Some(want) => avail > 0 && data[local] == want,
            };
            if color && applies {
                rendered.push_str("\x1b[");
                rendered.push_str(spec.sgr);
                rendered.push('m');
                rendered.push_str(&cell);
                rendered.push_str("\x1b[0m");
            } else {
                rendered.push_str(&cell);
            }
        } else {
            rendered.push_str(&cell);
        }
        local += avail;
    }
    *cursor = local;
    out.push_str(&rendered);
    true
}

fn unit_consumption(unit: &FormatUnit) -> usize {
    unit.items
        .iter()
        .filter(|it| it.is_conversion && it.kind != ConvKind::Addr)
        .map(|it| unit_byte_count(unit, it))
        .sum()
}

fn string_consumption(units: &[FormatUnit]) -> Option<usize> {
    let mut total = 0usize;
    for u in units {
        if u.count < 0 {
            return None;
        }
        total += unit_consumption(u) * (u.count as usize);
    }
    Some(total)
}

fn render_string(
    units: &[FormatUnit],
    block: &[u8],
    block_offset: usize,
    block_size: usize,
    color: bool,
    out: &mut String,
) {
    let mut cursor = 0usize;
    let total_units = units.len();
    for (unit_index, unit) in units.iter().enumerate() {
        let is_last = unit_index + 1 == total_units;
        if unit.count < 0 {
            while cursor < block.len() {
                let before = cursor;
                if !apply_unit(unit, block, block_offset, &mut cursor, color, out) {
                    break;
                }
                if cursor == before {
                    break;
                }
            }
            continue;
        }
        let auto_repeat = is_last
            && unit.consumes_input
            && !unit.count_specified
            && string_consumption(units).unwrap_or(0) < block_size;
        let reps = unit.count;
        let mut rep = 0i64;
        let mut rep_width = 0usize;
        let unit_start = out.len();
        while rep < reps || (auto_repeat && cursor < block.len()) {
            let before = cursor;
            if !apply_unit(unit, block, block_offset, &mut cursor, color, out) {
                break;
            }
            if cursor == before && !unit.consumes_input {
                break;
            }
            if rep == 0 {
                rep_width = out.len() - unit_start;
            }
            rep += 1;
        }
        // util-linux drops one trailing blank from a repeated unit's last
        // repetition (probed 2.39.3: `2/1 "%02x "` on 2 bytes prints
        // "61 62", while an un-repeated `1/1 "%02x "` on 1 byte keeps
        // "61 "), then pads the repetitions a short final block could not
        // fill with the width a full repetition would have printed
        // (`4/1 "%2d"` on 5 bytes prints "27      ").
        if reps > 1 && rep >= 1 && out.ends_with(' ') {
            out.pop();
        }
        if reps > 1 && rep < reps && rep >= 1 {
            for _ in rep..reps {
                out.extend(std::iter::repeat_n(' ', rep_width));
            }
        }
    }
}

fn print_formats(
    data: &[u8],
    base_offset: usize,
    program: &FormatProgram,
    no_squeeze: bool,
    color: bool,
    io: &mut Io,
) {
    let mut block_size = 0usize;
    let mut star = false;
    for fs in &program.strings {
        match string_consumption(fs) {
            None => star = true,
            Some(c) => block_size = block_size.max(c),
        }
    }
    if star || block_size == 0 {
        block_size = data.len();
    }
    if block_size == 0 {
        return;
    }

    let mut previous_block: Vec<u8> = Vec::new();
    let mut have_previous = false;
    let mut star_printed = false;
    let mut cursor = 0usize;
    while cursor < data.len() {
        let block_len = block_size.min(data.len() - cursor);
        let block = &data[cursor..cursor + block_len];
        if !no_squeeze
            && have_previous
            && block_len == block_size
            && block == previous_block.as_slice()
        {
            if !star_printed {
                let _ = writeln!(io.stdout, "*");
                star_printed = true;
            }
            cursor += block_len;
            continue;
        }
        let mut rendered = String::new();
        for fs in &program.strings {
            render_string(
                fs,
                block,
                base_offset + cursor,
                block_size,
                color,
                &mut rendered,
            );
        }
        let _ = write!(io.stdout, "{rendered}");
        if block_len == block_size {
            previous_block.clear();
            previous_block.extend_from_slice(block);
            have_previous = true;
        }
        star_printed = false;
        cursor += block_len;
    }
}

pub fn hexdump_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // GNU getopt declares --color with optional_argument: `--color=always`
    // carries a value, bare `--color`/`-L` never consumes the next token.
    // The shared OptSpec cannot express value-optional, so strip the
    // value-carrying spelling before parse (argopt's documented pattern for
    // du --time / mkfifo --context).
    let (color_events, args) = argopt::extract_optional_long_values(args, "color", "color");
    let mut color_mode: Option<String> = None;
    for (_, value) in &color_events {
        match value.as_str() {
            "" | "auto" | "always" | "never" => color_mode = Some(value.clone()),
            other => {
                let _ = writeln!(io.stderr, "hexdump: unsupported color mode: '{other}'");
                return Ok(1);
            }
        }
    }
    let parsed = match argopt::parse("hexdump", &args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has(argopt::HELP) {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has(argopt::VERSION) {
        let _ = write!(io.stdout, "{VERSION}");
        return Ok(0);
    }

    // GNU stacks display modes: `-C -x` renders both formats for each block
    // (probed util-linux 2.39.3), in argv order, and the trailing offset uses
    // the LAST mode's address width.
    let mut modes: Vec<DisplayMode> = Vec::new();
    for ev in &parsed.events {
        let m = match ev.key.as_str() {
            "one-byte-octal" => DisplayMode::Octal1,
            "one-byte-char" => DisplayMode::Char,
            "canonical" => DisplayMode::Canonical,
            "two-bytes-decimal" => DisplayMode::Decimal2,
            "two-bytes-octal" => DisplayMode::Octal2,
            "two-bytes-hex" => DisplayMode::Hex2,
            _ => continue,
        };
        modes.push(m);
    }
    if modes.is_empty() {
        modes.push(DisplayMode::DefaultHex2);
    }

    let no_squeeze = parsed.has("no-squeezing");
    let mut has_formats = false;
    let mut program = FormatProgram::default();

    for ev in &parsed.events {
        if ev.key == "format-file" {
            has_formats = true;
            let path = ev.value.as_deref().unwrap_or("");
            let resolved = fsutil::resolve(ctx, path);
            let Ok(content) = fs::read_to_string(&resolved) else {
                let _ = writeln!(
                    io.stderr,
                    "hexdump: can't read {path}: No such file or directory"
                );
                return Ok(1);
            };
            for line in content.lines() {
                let trimmed = line.trim_start_matches([' ', '\t', '\r', '\x0C', '\x0B']);
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Err(e) = parse_format_string(line, &mut program) {
                    let _ = writeln!(io.stderr, "hexdump: {e}");
                    return Ok(1);
                }
            }
        } else if ev.key == "format" {
            has_formats = true;
            let val = ev.value.as_deref().unwrap_or("");
            if let Err(e) = parse_format_string(val, &mut program) {
                // The parse errors carry their final util-linux text
                // ("bad conversion character %q", "bad format {..}", ...).
                let _ = writeln!(io.stderr, "hexdump: {e}");
                return Ok(1);
            }
        }
    }

    if has_formats {
        let any_consumption = program
            .strings
            .iter()
            .any(|fs| fs.iter().any(|u| u.consumes_input));
        if !any_consumption {
            // Probing util-linux 2.39.3: `-e "hello"` (a format with no
            // data-consuming unit) is accepted, prints nothing and exits 0
            // — it is not a diagnostic.
            return Ok(0);
        }
    }

    let mut length = 0usize;
    // An explicit `-n 0` means "dump nothing" (GNU exits 0 with no output);
    // only an ABSENT -n leaves the whole stream to be read.
    let mut length_given = false;
    if let Some(len_opt) = parsed.value_of("length") {
        length_given = true;
        match parse_size_value(len_opt) {
            Ok(v) => length = v,
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "hexdump: failed to parse length: '{len_opt}': {e}"
                );
                return Ok(1);
            }
        }
    }

    let mut skip = 0usize;
    if let Some(skip_opt) = parsed.value_of("skip") {
        match parse_size_value(skip_opt) {
            Ok(v) => skip = v,
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "hexdump: failed to parse offset: '{skip_opt}': {e}"
                );
                return Ok(1);
            }
        }
    }

    let mut files: Vec<String> = Vec::new();
    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy();
        if glob::contains_wildcard(&arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(arg.into_owned());
    }

    // [GNU] `hexdump -n 0` dumps nothing and NEVER opens an operand —
    // probed util-linux 2.39: `-n 0 nosuch` and `-n 0 <a fifo with no
    // writer>` both exit 0 silently (no diagnostic, no rendezvous block).
    // Format and offset errors still fire first (`-s bogus -n 0` -> rc 1),
    // so this sits after both parses.
    if length_given && length == 0 {
        return Ok(0);
    }

    let mut data: Vec<u8> = Vec::new();
    let mut read_result = 0u32;
    let mut files_attempted = 0usize;
    let mut files_failed = 0usize;
    // Bound the slurp when -s/-n cap the dump (niubash#993 §5, the od
    // read_cap rule): the synthesized /dev/* devices open through
    // open_read_operand are infinite streams, and GNU hexdump stops as
    // soon as skip+length bytes are in hand (`hexdump -n 8 /dev/zero`
    // terminates). An ABSENT -n keeps GNU's no-limit default; an explicit
    // `-n 0` caps at skip and dumps nothing.
    let read_cap = if length_given {
        Some(length.saturating_add(skip))
    } else {
        None
    };

    // Read `r` up to the remaining dump budget (None = unbounded).
    fn slurp_capped(r: &mut dyn Read, data: &mut Vec<u8>, cap: Option<usize>) -> io::Result<()> {
        let remaining = match cap {
            Some(cap) => cap.saturating_sub(data.len()),
            None => usize::MAX,
        };
        if remaining == 0 {
            return Ok(());
        }
        r.take(remaining as u64).read_to_end(data)?;
        Ok(())
    }

    if files.is_empty() {
        slurp_capped(&mut io.stdin, &mut data, read_cap)?;
    } else {
        for filename in &files {
            // GNU hexdump treats every operand as a path: "-" is a literal
            // file name (probed util-linux 2.39.3: `hexdump -` reports
            // "-: No such file or directory" and never reads stdin).
            if filename.is_empty() {
                files_attempted += 1;
                files_failed += 1;
                let _ = writeln!(io.stderr, "hexdump: {filename}: No such file or directory");
                read_result = 1;
                continue;
            }
            files_attempted += 1;
            // A directory operand is NOT a failed file argument to GNU: it
            // prints "Is a directory" and exits 0 (probed util-linux
            // 2.39.3: `hexdump d` -> stderr "hexdump: d: Is a directory",
            // no stdout, rc 0).
            let resolved = fsutil::resolve(ctx, filename);
            if let Ok(meta) = fs::metadata(&resolved) {
                if meta.is_dir() {
                    let _ = writeln!(io.stderr, "hexdump: {filename}: Is a directory");
                    continue;
                }
            }
            // #1038 fifo bridge: a `!<fifo>` marker operand must rendezvous
            // through the named pipe, exactly like the 1.x hexdump.cpp
            // (file_io::open_binary_file) and the sibling od port. A plain
            // File::open reads the 7 marker bytes and strands the writer
            // (#1493, mkfifo.hexdump_dumps_fifo_payload).
            match fsutil::open_read_operand(ctx, filename) {
                Ok(mut f) => {
                    let _ = slurp_capped(&mut *f, &mut data, read_cap);
                }
                Err(_) => {
                    let _ = writeln!(io.stderr, "hexdump: {filename}: No such file or directory");
                    read_result = 1;
                    files_failed += 1;
                }
            }
        }
        if files_attempted > 0 && files_failed == files_attempted {
            let _ = writeln!(io.stderr, "hexdump: all input file arguments failed");
        }
    }

    // GNU prints the trailing offset line whenever the input had any bytes,
    // even when -s skipped all of them (probed util-linux 2.39.3: `-s 3` and
    // `-s 100` on a 3-byte file both print "0000003"), and it clamps the
    // address to the file's length, not to the requested skip.
    let had_input = !data.is_empty();

    let mut base_offset = 0usize;
    if skip > 0 {
        base_offset = skip.min(data.len());
        if skip >= data.len() {
            data.clear();
        } else {
            data.drain(..skip);
        }
    }
    if length_given && length < data.len() {
        data.truncate(length);
    }

    if has_formats {
        let color_on = matches!(color_mode.as_deref(), Some("always"))
            || (parsed.has("color")
                && !matches!(color_mode.as_deref(), Some("never") | Some("auto")));
        print_formats(&data, base_offset, &program, no_squeeze, color_on, io);
    } else {
        print_builtin(&data, base_offset, &modes, no_squeeze, had_input, io);
    }

    Ok(read_result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn canonical_and_format_string() {
        let sc = ScratchCtx::new("hexdump-basic");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("ABC");
        let args1 = vec![OsString::from("-C")];
        assert_eq!(hexdump_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        assert!(io1.out().contains("00000000  41 42 43"));
        assert!(io1.out().contains("|ABC|"));
        assert!(io1.out().contains("00000003\n"));

        let mut io2 = MemIo::new("AB");
        let args2 = vec![OsString::from("-e"), OsString::from(r#"2/1 "%02x ""#)];
        assert_eq!(hexdump_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        // util-linux 2.39.3 drops the trailing blank of a repeated unit's
        // last repetition: `printf AB | hexdump -e '2/1 "%02x "'` is
        // b"41 42" (probed), not "41 42 ".
        assert_eq!(io2.out(), "41 42");
    }

    #[test]
    fn squeeze_skip_and_length() {
        let sc = ScratchCtx::new("hexdump-skip");
        let ctx = sc.ctx();

        let mut io = MemIo::new("0123456789");
        let args = vec![
            OsString::from("-s"),
            OsString::from("4"),
            OsString::from("-n"),
            OsString::from("2"),
            OsString::from("-C"),
        ];
        assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert!(io.out().contains("00000004  34 35"));
        assert!(io.out().contains("|45|"));
        assert!(io.out().contains("00000006\n"));
    }

    #[test]
    fn explicit_zero_length_dumps_nothing_and_opens_no_operand() {
        // GNU util-linux 2.39: `hexdump -n 0` exits 0 with no output and
        // never opens an operand — probed `-n 0 nosuch`, `-n 0 dir` and
        // `-n 0 <writer-less fifo>` all rc 0 silent. The port used to treat
        // 0 as the absent default and slurp the whole stream (and routed a
        // fifo operand into the rendezvous, which blocks forever).
        let sc = ScratchCtx::new("hexdump-n0");
        let ctx = sc.ctx();
        let missing = sc.path("nosuch.bin");
        let args = vec![
            OsString::from("-n"),
            OsString::from("0"),
            missing.into_os_string(),
        ];
        let mut io = MemIo::new("");
        assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "");
    }

    #[test]
    fn stacked_modes_and_long_options() {
        // `-C -x` stacks both display formats per block, and the long
        // aliases resolve to the same handlers (probed util-linux 2.39.3).
        let sc = ScratchCtx::new("hexdump-stacked");
        let ctx = sc.ctx();
        let args = vec![OsString::from("--canonical"), OsString::from("-x")];
        let mut io = MemIo::new("abc");
        assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        let out = io.out();
        assert!(out.starts_with("00000000  61 62 63"), "{out}");
        assert!(out.contains("0000000    6261    0063"), "{out}");
        // The last mode's address width wins on the trailing offset line.
        assert!(out.ends_with("0000003\n"), "{out}");
    }

    #[test]
    fn escaped_name_float_and_color_units() {
        // %_u prints the util-linux ASCII mnemonics, %e the C float form,
        // and _L[...] colors one conversion (or one byte value) only when
        // color is on (probed util-linux 2.39.3).
        let sc = ScratchCtx::new("hexdump-formats2");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("");
        let args1 = vec![
            OsString::from("-e"),
            OsString::from("5/1 \"%_u \" \"\\n\""),
            OsString::from(sc.path("u5").to_string_lossy().to_string()),
        ];
        std::fs::write(sc.path("u5"), [0x80u8, 0xff, 0x00, 0x7f, 0x1b]).unwrap();
        assert_eq!(hexdump_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        assert_eq!(io1.out(), "80 ff nul del esc\n");

        std::fs::write(sc.path("f"), 1.0f32.to_le_bytes()).unwrap();
        let fpath = sc.path("f").to_string_lossy().to_string();
        let mut io2 = MemIo::new("");
        let args2 = vec![
            OsString::from("-e"),
            OsString::from("1/4 \"%e\\n\""),
            OsString::from(fpath),
        ];
        assert_eq!(hexdump_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert_eq!(io2.out(), "1.000000e+00\n");

        let fmt = OsString::from("3/1 \"%02x_L[red:0x62] \" \"\\n\"");
        let mut io3 = MemIo::new("abc");
        let args3 = vec![
            OsString::from("--color=always"),
            OsString::from("-e"),
            fmt.clone(),
        ];
        assert_eq!(hexdump_cmd(&args3, &mut io3.split(), &ctx).unwrap(), 0);
        assert_eq!(io3.out(), "61 \x1b[31m62\x1b[0m 63\n");

        let mut io4 = MemIo::new("abc");
        let args4 = vec![OsString::from("--color=never"), OsString::from("-e"), fmt];
        assert_eq!(hexdump_cmd(&args4, &mut io4.split(), &ctx).unwrap(), 0);
        assert_eq!(io4.out(), "61 62 63\n");
    }

    #[test]
    fn skip_past_end_and_dash_are_operands() {
        // `-s` past EOF still prints the trailing offset line, and "-" is a
        // literal file name (probed util-linux 2.39.3: it reports
        // "-: No such file or directory", rc 1).
        let sc = ScratchCtx::new("hexdump-skip-past");
        let ctx = sc.ctx();
        std::fs::write(sc.path("a3"), b"abc").unwrap();
        let a3 = sc.path("a3").to_string_lossy().to_string();

        let mut io1 = MemIo::new("");
        let args1 = vec![
            OsString::from("-s"),
            OsString::from("100"),
            OsString::from(a3.clone()),
        ];
        assert_eq!(hexdump_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        assert_eq!(io1.out(), "0000003\n");

        let mut io2 = MemIo::new("abc");
        let args2 = vec![OsString::from("-")];
        assert_eq!(hexdump_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 1);
        assert_eq!(io2.out(), "");
    }

    #[test]
    fn length_caps_an_infinite_synthesized_device() {
        // -n must bound the slurp before EOF, or the synthesized /dev/zero
        // reader (open_read_operand's infinite stream) never returns. GNU
        // `hexdump -n 8 /dev/zero` terminates at 8 bytes.
        let sc = ScratchCtx::new("hexdump-devzero");
        let ctx = sc.ctx();
        let args = vec![
            OsString::from("-n"),
            OsString::from("8"),
            OsString::from("/dev/zero"),
        ];
        let mut io = MemIo::new("");
        assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert!(io.out().contains("0000 0000 0000 0000"), "{}", io.out());
        assert!(io.out().contains("0000008"), "{}", io.out());
    }

    // util-linux 2.39.3 diagnostics for bad -e format programs (the #1988
    // face 7 residual). Every string below was probed against the WSL
    // /usr/bin/hexdump 2.39.3 oracle; the wording follows the completed
    // rewrite on fix/1988-hexdump-compat (792fa0e2), landed here against the
    // shipped parser.
    fn fmt_err(fmt: &str) -> String {
        let sc = ScratchCtx::new("hexdump-fmt-err");
        let ctx = sc.ctx();
        let mut io = MemIo::new("abc");
        let args = vec![OsString::from("-e"), OsString::from(fmt)];
        let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 1, "format {fmt:?} must fail");
        io.err()
    }

    fn fmt_ok(fmt: &str) -> (String, String) {
        let sc = ScratchCtx::new("hexdump-fmt-ok");
        let ctx = sc.ctx();
        let mut io = MemIo::new("abc");
        let args = vec![OsString::from("-e"), OsString::from(fmt)];
        let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
        (
            rc.to_string(),
            format!("out=[{}] err=[{}]", io.out(), io.err()),
        )
    }

    #[test]
    fn bad_conversion_character_diagnostics() {
        assert_eq!(fmt_err("\"%q\""), "hexdump: bad conversion character %q\n");
        // `%%` is not a literal percent: the second % is the bad character.
        assert_eq!(fmt_err("\"%%\""), "hexdump: bad conversion character %%\n");
        assert_eq!(fmt_err("\"%l\""), "hexdump: bad conversion character %l\n");
        assert_eq!(fmt_err("\"%*\""), "hexdump: bad conversion character %*\n");
        // The `_` family reports the `%`-sequence text through the bad char.
        assert_eq!(
            fmt_err("\"%_q\""),
            "hexdump: bad conversion character %_q\n"
        );
        assert_eq!(fmt_err("\"%_\""), "hexdump: bad conversion character %_\n");
        assert_eq!(
            fmt_err("\"%_Lx\""),
            "hexdump: bad conversion character %_L\n"
        );
        assert_eq!(
            fmt_err("\"%_Aq\""),
            "hexdump: bad conversion character %_Aq\n"
        );
        assert_eq!(
            fmt_err("\"%_ab\""),
            "hexdump: bad conversion character %_ab\n"
        );
    }

    #[test]
    fn bad_byte_count_diagnostics_exact() {
        assert_eq!(
            fmt_err(r#"/3 "%d""#),
            "hexdump: bad byte count for conversion character d\n"
        );
        assert_eq!(
            fmt_err(r#"/9 "%d""#),
            "hexdump: bad byte count for conversion character d\n"
        );
        assert_eq!(
            fmt_err(r#"/3 "%i""#),
            "hexdump: bad byte count for conversion character i\n"
        );
        assert_eq!(
            fmt_err(r#"/3 "%x""#),
            "hexdump: bad byte count for conversion character x\n"
        );
        assert_eq!(
            fmt_err(r#"/3 "%e""#),
            "hexdump: bad byte count for conversion character e\n"
        );
        assert_eq!(
            fmt_err(r#"/5 "%e""#),
            "hexdump: bad byte count for conversion character e\n"
        );
        assert_eq!(
            fmt_err(r#"/2 "%c""#),
            "hexdump: bad byte count for conversion character c\n"
        );
        assert_eq!(
            fmt_err(r#"/2 "%_u""#),
            "hexdump: bad byte count for conversion character _u\n"
        );
        assert_eq!(
            fmt_err(r#"/2 "%_c""#),
            "hexdump: bad byte count for conversion character _c\n"
        );
        assert_eq!(
            fmt_err(r#"/2 "%_p""#),
            "hexdump: bad byte count for conversion character _p\n"
        );
        // A bare %s needs a precision or the byte count.
        assert_eq!(
            fmt_err(r#""%s""#),
            "hexdump: %s requires a precision or a byte count\n"
        );
        // A byte count with two conversions in one unit.
        assert_eq!(
            fmt_err(r#"/4 "%d%d""#),
            "hexdump: byte count with multiple conversion characters\n"
        );
    }

    #[test]
    fn bad_format_structural_diagnostics() {
        // Unquoted program text, a missing closer, junk between units, and a
        // count not followed by white space echo the whole argument.
        assert_eq!(fmt_err("%d"), "hexdump: bad format {%d}\n");
        assert_eq!(fmt_err("\"%d"), "hexdump: bad format {\"%d}\n");
        assert_eq!(
            fmt_err(r#""%d" "%d" /3"#),
            "hexdump: bad format {\"%d\" \"%d\" /3}\n"
        );
        assert_eq!(fmt_err(r#"/3"%d""#), "hexdump: bad format {/3\"%d\"}\n");
        assert_eq!(fmt_err(r#"3"%d""#), "hexdump: bad format {3\"%d\"}\n");
        // A dangling `%` at body end echoes the (escaped) body.
        assert_eq!(fmt_err("\"abc%\""), "hexdump: bad format {abc%}\n");
    }

    #[test]
    fn accepted_quirks_match_oracle() {
        // /0 means "unspecified" — the default conversion size applies.
        let (rc, out) = fmt_ok(r#"/0 "%d""#);
        assert_eq!(rc, "0");
        assert_eq!(out, "out=[6513249] err=[]");
        // Unknown escapes drop the backslash; with no consuming unit the
        // program prints nothing at rc 0.
        let (rc, out) = fmt_ok(r#""a\qb""#);
        assert_eq!(rc, "0");
        assert_eq!(out, "out=[] err=[]");
        // A bare %_a is an accepted address unit rendering nothing.
        let (rc, out) = fmt_ok(r#"1/1 "%02x " "%_a""#);
        assert_eq!(rc, "0");
        assert_eq!(out, "out=[61 62 63 ] err=[]");
        // An empty program is accepted and silent.
        let (rc, out) = fmt_ok("");
        assert_eq!(rc, "0");
        assert_eq!(out, "out=[] err=[]");
        // A no-consuming format is accepted and silent (#1988 face 7 tail).
        let (rc, out) = fmt_ok(r#""hello""#);
        assert_eq!(rc, "0");
        assert_eq!(out, "out=[] err=[]");
        // The reps-then-byte-count grammar: `3 1 "%d"` repeats 3 ints of one
        // byte each.
        let (rc, out) = fmt_ok(r#"3 1 "%d""#);
        assert_eq!(rc, "0");
        assert_eq!(out, "out=[979899] err=[]");
    }
}
