//! `hexdump` — display file contents in hexadecimal, decimal, octal, or ASCII (`#1488`).
//!
//! Ported from `src/commands/hexdump.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('b'), long: "", takes_value: false },
    OptSpec { short: Some('c'), long: "", takes_value: false },
    OptSpec { short: Some('C'), long: "", takes_value: false },
    OptSpec { short: Some('d'), long: "", takes_value: false },
    OptSpec { short: Some('o'), long: "", takes_value: false },
    OptSpec { short: Some('x'), long: "", takes_value: false },
    OptSpec { short: Some('e'), long: "", takes_value: true },
    OptSpec { short: Some('f'), long: "", takes_value: true },
    OptSpec { short: Some('n'), long: "", takes_value: true },
    OptSpec { short: Some('s'), long: "", takes_value: true },
    OptSpec { short: Some('v'), long: "", takes_value: false },
    OptSpec { short: Some('L'), long: "color", takes_value: false },
    OptSpec { short: Some('V'), long: "version", takes_value: false },
];

const HELP: &str = "\
Usage: hexdump [OPTION]... [FILE]...
Display file contents in hexadecimal, decimal, octal, or ascii.

The hexdump utility is a filter which displays the specified files,
or standard input, in a user-specified format.

  -b               one-byte octal display
  -c               one-byte character display
  -C               canonical hex+ASCII display
  -d               two-byte decimal display
  -e FORMAT        format string
  -f FORMAT_FILE   format file
  -n LENGTH        interpret only LENGTH bytes of input
  -o               two-byte octal display
  -s OFFSET        skip OFFSET bytes from the beginning
  -v               display all input, no squeeze
  -x               two-byte hex display
  -L, --color      interpret color formatting specifiers
      --help       display this help and exit
  -V, --version    output version information and exit

Examples:
  hexdump -C file.bin     canonical hex+ASCII display
  hexdump -x file.bin     two-byte hex display
  hexdump -c file.bin     one-byte character display
  hexdump -n 16 file.bin  display first 16 bytes
  hexdump -s 64 file.bin  skip first 64 bytes
";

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
}

#[derive(Clone)]
struct FmtItem {
    is_conversion: bool,
    literal: String,
    kind: ConvKind,
    conv: char,
    flags: String,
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

fn decode_format_escapes(raw: &str) -> Result<String, &'static str> {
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
            return Err("trailing backslash");
        }
        match bytes[i] {
            b'a' => out.push('\x07'),
            b'b' => out.push('\x08'),
            b'f' => out.push('\x0C'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'v' => out.push('\x0B'),
            b'\\' => out.push('\\'),
            b'"' => out.push('"'),
            b'\'' => out.push('\''),
            _ => return Err("unknown escape sequence"),
        }
        i += 1;
    }
    Ok(out)
}

fn parse_format_body(body: &str) -> Result<Vec<FmtItem>, &'static str> {
    let s = decode_format_escapes(body)?;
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
            literal.push('%');
            i += 2;
            continue;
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
            return Err("missing conversion character");
        }
        if bytes[i] == b'_' {
            if i + 1 >= bytes.len() {
                return Err("bad %_ conversion");
            }
            let special = bytes[i + 1];
            match special {
                b'A' => {
                    if i + 2 >= bytes.len() || !matches!(bytes[i + 2], b'd' | b'o' | b'x') {
                        return Err("bad %_A conversion");
                    }
                    items.push(FmtItem {
                        is_conversion: true,
                        literal: String::new(),
                        kind: ConvKind::Addr,
                        conv: bytes[i + 2] as char,
                        flags: spec,
                    });
                    i += 3;
                }
                b'p' => {
                    items.push(FmtItem {
                        is_conversion: true,
                        literal: String::new(),
                        kind: ConvKind::PrintOrDot,
                        conv: 'p',
                        flags: spec,
                    });
                    i += 2;
                }
                b'u' | b'c' => {
                    items.push(FmtItem {
                        is_conversion: true,
                        literal: String::new(),
                        kind: ConvKind::Escaped,
                        conv: special as char,
                        flags: spec,
                    });
                    i += 2;
                }
                _ => return Err("bad %_ conversion"),
            }
        } else {
            let c = bytes[i] as char;
            let kind = match c {
                'd' | 'i' | 'o' | 'u' | 'x' | 'X' => ConvKind::Int,
                'c' => ConvKind::Char,
                's' => ConvKind::Str,
                _ => return Err("bad conversion character"),
            };
            items.push(FmtItem {
                is_conversion: true,
                literal: String::new(),
                kind,
                conv: c,
                flags: spec,
            });
            i += 1;
        }
    }
    flush_lit(&mut literal, &mut items);
    Ok(items)
}

fn parse_format_string(text: &str, program: &mut FormatProgram) -> Result<(), &'static str> {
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
        }
        skip_ws(&mut i);
        let mut byte_count = 0usize;
        if i < bytes.len() && bytes[i] == b'/' {
            i += 1;
            skip_ws(&mut i);
            if i >= bytes.len() || !bytes[i].is_ascii_digit() {
                return Err("bad byte count");
            }
            let mut bcnt = 0usize;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                bcnt = bcnt * 10 + ((bytes[i] - b'0') as usize);
                i += 1;
            }
            if bcnt == 0 || bcnt > 8 {
                return Err("byte count out of range");
            }
            byte_count = bcnt;
            skip_ws(&mut i);
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            return Err("missing format string quote");
        }
        i += 1;
        let body_start = i;
        let mut closed = false;
        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                closed = true;
                break;
            }
            i += 1;
        }
        if !closed {
            return Err("unterminated format string");
        }
        let items = parse_format_body(&text[body_start..i])?;
        i += 1;
        let mut consuming = 0usize;
        let mut consumes_input = false;
        for item in &items {
            if item.is_conversion && item.kind != ConvKind::Addr {
                consumes_input = true;
                consuming += 1;
                if item.kind == ConvKind::Int
                    && byte_count > 0
                    && !matches!(byte_count, 1 | 2 | 4 | 8)
                {
                    return Err("bad byte count for integer conversion");
                }
            }
        }
        if byte_count > 0 && consuming > 1 {
            return Err("byte count specified with multiple conversions");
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
            f = f.saturating_mul(10).saturating_add((bytes[fpos] - b'0') as u64);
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

fn print_builtin(
    data: &[u8],
    base_offset: usize,
    mode: DisplayMode,
    no_squeeze: bool,
    io: &mut Io,
) {
    match mode {
        DisplayMode::Canonical => dump_lines(data, no_squeeze, io, |i| {
            line_canonical(data, base_offset, i)
        }),
        DisplayMode::DefaultHex2 => dump_lines(data, no_squeeze, io, |i| {
            line_units2(data, base_offset, i, false, |v| format!("{v:04x}"))
        }),
        DisplayMode::Hex2 => dump_lines(data, no_squeeze, io, |i| {
            line_units2(data, base_offset, i, true, |v| format!("   {v:04x} "))
        }),
        DisplayMode::Octal2 => dump_lines(data, no_squeeze, io, |i| {
            line_units2(data, base_offset, i, true, |v| format!(" {v:06o} "))
        }),
        DisplayMode::Decimal2 => dump_lines(data, no_squeeze, io, |i| {
            line_units2(data, base_offset, i, true, |v| format!("  {v:05} "))
        }),
        DisplayMode::Octal1 => {
            dump_lines(data, no_squeeze, io, |i| line_octal1(data, base_offset, i))
        }
        DisplayMode::Char => {
            dump_lines(data, no_squeeze, io, |i| line_char(data, base_offset, i))
        }
    }
    if !data.is_empty() {
        if mode == DisplayMode::Canonical {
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
        ConvKind::Char | ConvKind::Str | ConvKind::PrintOrDot | ConvKind::Escaped => 1,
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
            let offset = (base_offset + local) as u64;
            if item.conv == 'd' {
                rendered.push_str(&format_int_like(&item.flags, 'd', offset, Some(offset as i64)));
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
        match item.kind {
            ConvKind::Int => {
                let mut bits = 0u64;
                for k in 0..avail {
                    bits |= (data[local + k] as u64) << (8 * k);
                }
                rendered.push_str(&format_int_conversion(item, bits, bcnt));
            }
            ConvKind::Char => {
                let mut seg = String::new();
                for k in 0..avail {
                    seg.push(data[local + k] as char);
                }
                rendered.push_str(&pad_field(seg, item));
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
                rendered.push_str(&pad_field(seg, item));
            }
            ConvKind::PrintOrDot => {
                if avail > 0 {
                    let b = data[local];
                    rendered.push(if (32..=126).contains(&b) {
                        b as char
                    } else {
                        '.'
                    });
                }
            }
            ConvKind::Escaped => {
                if avail > 0 {
                    rendered.push_str(&pad_field(escaped_char(data[local]), item));
                }
            }
            ConvKind::Addr => {}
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
    out: &mut String,
) {
    let mut cursor = 0usize;
    let total_units = units.len();
    for (unit_index, unit) in units.iter().enumerate() {
        let is_last = unit_index + 1 == total_units;
        if unit.count < 0 {
            while cursor < block.len() {
                let before = cursor;
                if !apply_unit(unit, block, block_offset, &mut cursor, out) {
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
        while rep < reps || (auto_repeat && cursor < block.len()) {
            let before = cursor;
            if !apply_unit(unit, block, block_offset, &mut cursor, out) {
                break;
            }
            if cursor == before && !unit.consumes_input {
                break;
            }
            rep += 1;
        }
    }
}

fn print_formats(
    data: &[u8],
    base_offset: usize,
    program: &FormatProgram,
    no_squeeze: bool,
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
            render_string(fs, block, base_offset + cursor, block_size, &mut rendered);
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
    let parsed = match argopt::parse("hexdump", args, OPTS, io, ctx, 1) {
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
            gnuhelp::coreutils_version("hexdump", "WinuxCmd")
        );
        return Ok(0);
    }

    let mode = if parsed.has("b") {
        DisplayMode::Octal1
    } else if parsed.has("c") {
        DisplayMode::Char
    } else if parsed.has("C") {
        DisplayMode::Canonical
    } else if parsed.has("d") {
        DisplayMode::Decimal2
    } else if parsed.has("o") {
        DisplayMode::Octal2
    } else if parsed.has("x") {
        DisplayMode::Hex2
    } else {
        DisplayMode::DefaultHex2
    };

    let no_squeeze = parsed.has("v");
    let mut has_formats = false;
    let mut program = FormatProgram::default();

    for ev in &parsed.events {
        if ev.key == "f" {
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
        } else if ev.key == "e" {
            has_formats = true;
            let val = ev.value.as_deref().unwrap_or("");
            if let Err(e) = parse_format_string(val, &mut program) {
                let _ = writeln!(io.stderr, "hexdump: bad format string: {e}");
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
            let _ = writeln!(io.stderr, "hexdump: format string consumes no input");
            return Ok(1);
        }
    }

    let mut length = 0usize;
    // An explicit `-n 0` means "dump nothing" (GNU exits 0 with no output);
    // only an ABSENT -n leaves the whole stream to be read.
    let mut length_given = false;
    if let Some(len_opt) = parsed.value_of("n") {
        length_given = true;
        match parse_size_value(len_opt) {
            Ok(v) => length = v,
            Err(e) => {
                let _ = writeln!(io.stderr, "hexdump: failed to parse length: '{len_opt}': {e}");
                return Ok(1);
            }
        }
    }

    let mut skip = 0usize;
    if let Some(skip_opt) = parsed.value_of("s") {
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
            if filename.is_empty() || filename == "-" {
                slurp_capped(&mut io.stdin, &mut data, read_cap)?;
                continue;
            }
            files_attempted += 1;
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
                    let _ = writeln!(
                        io.stderr,
                        "hexdump: {filename}: No such file or directory"
                    );
                    read_result = 1;
                    files_failed += 1;
                }
            }
        }
        if files_attempted > 0 && files_failed == files_attempted {
            let _ = writeln!(io.stderr, "hexdump: all input file arguments failed");
        }
    }

    let mut base_offset = 0usize;
    if skip > 0 {
        base_offset = skip;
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
        print_formats(&data, base_offset, &program, no_squeeze, io);
    } else {
        print_builtin(&data, base_offset, mode, no_squeeze, io);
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
        assert_eq!(io2.out(), "41 42 ");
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
}
