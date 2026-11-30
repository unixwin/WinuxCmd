//! `printf` — format and print data (`#1488`).
//!
//! Ported from `src/commands/printf.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::io::{ErrorKind, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::{fsutil, gnuhelp, ls};

const HELP: &str = "\
Usage: printf FORMAT [ARGUMENT]...
  or:  printf OPTION
Format and print ARGUMENT(s) according to FORMAT, or execute according to OPTION:

      --help        display this help and exit
      --version     output version information and exit

FORMAT controls the output as in C printf.  Interpreted sequences are:

  \\\"      double quote
  \\\\      backslash
  \\a      alert (BEL)
  \\b      backspace
  \\c      produce no further output
  \\e      escape
  \\f      form feed
  \\n      new line
  \\r      carriage return
  \\t      horizontal tab
  \\v      vertical tab
  \\NNN    byte with octal value NNN (1 to 3 digits)
  \\xHH    byte with hexadecimal value HH (1 to 2 digits)
  \\uHHHH  Unicode (ISO/IEC 10646) character with hex value HHHH (4 digits)
  \\UHHHHHHHH  Unicode character with hex value HHHHHHHH (8 digits)
  %%      a single %
  %b      ARGUMENT as a string with '\\' escapes interpreted,
          except that octal escapes are of the form \\0 or \\0NNN
  %q      ARGUMENT is printed in a format that can be reused as shell input,
          escaping non-printable characters with the proposed POSIX $'' syntax.
";

#[derive(Default)]
struct EscapeResult {
    text: Vec<u8>,
    stop_output: bool,
    bad_unicode: bool,
}

#[derive(Default)]
struct FormatSpec {
    flags: String,
    width: String,
    has_precision: bool,
    precision: String,
    conversion: char,
    consumes_argument: bool,
    valid: bool,
    left_adjust: bool,
    dynamic_width: bool,
    dynamic_precision: bool,
}

#[derive(Default)]
struct RenderResult {
    text: Vec<u8>,
    stop_output: bool,
    consumed_argument: bool,
    had_argument_directive: bool,
}

fn hex_value(b: u8) -> Option<u32> {
    match b {
        b'0'..=b'9' => Some(u32::from(b - b'0')),
        b'a'..=b'f' => Some(u32::from(b - b'a') + 10),
        b'A'..=b'F' => Some(u32::from(b - b'A') + 10),
        _ => None,
    }
}

fn append_utf8(out: &mut Vec<u8>, cp: u32) {
    if let Some(ch) = char::from_u32(cp) {
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    }
}

fn interpret_escape_at(input: &[u8], i: &mut usize, percent_b_mode: bool) -> EscapeResult {
    let mut res = EscapeResult::default();
    if input[*i] != b'\\' {
        res.text.push(input[*i]);
        return res;
    }
    if *i + 1 >= input.len() {
        res.text.push(b'\\');
        return res;
    }
    *i += 1;
    let esc = input[*i];
    match esc {
        b'a' => res.text.push(0x07),
        b'b' => res.text.push(0x08),
        b'c' => {
            res.stop_output = true;
            return res;
        }
        b'e' | b'E' => res.text.push(0x1B),
        b'f' => res.text.push(0x0C),
        b'n' => res.text.push(b'\n'),
        b'r' => res.text.push(b'\r'),
        b't' => res.text.push(b'\t'),
        b'v' => res.text.push(0x0B),
        b'\\' => res.text.push(b'\\'),
        b'\'' => res.text.push(b'\''),
        b'"' => res.text.push(b'"'),
        b'?' => res.text.push(b'?'),
        b'x' => {
            let mut val = 0u32;
            let mut digits = 0;
            while *i + 1 < input.len() && digits < 2 {
                if let Some(h) = hex_value(input[*i + 1]) {
                    *i += 1;
                    val = val * 16 + h;
                    digits += 1;
                } else {
                    break;
                }
            }
            if digits == 0 {
                res.text.push(b'x');
            } else {
                res.text.push((val & 0xFF) as u8);
            }
        }
        b'u' | b'U' => {
            let wanted = if esc == b'u' { 4 } else { 8 };
            let mut val = 0u32;
            let mut digits = 0;
            while *i + 1 < input.len() && digits < wanted {
                if let Some(h) = hex_value(input[*i + 1]) {
                    *i += 1;
                    val = val * 16 + h;
                    digits += 1;
                } else {
                    break;
                }
            }
            if digits < wanted {
                res.bad_unicode = true;
                return res;
            }
            if !(0xD800..=0xDFFF).contains(&val) && val <= 0x10_FFFF {
                append_utf8(&mut res.text, val);
            } else {
                res.text.push(b'\\');
                res.text.push(esc);
            }
        }
        _ => {
            if (b'0'..=b'7').contains(&esc) && (!percent_b_mode || esc == b'0') {
                let mut val = if percent_b_mode { 0 } else { u32::from(esc - b'0') };
                let mut digits = if percent_b_mode { 0 } else { 1 };
                while *i + 1 < input.len() && digits < 3 && (b'0'..=b'7').contains(&input[*i + 1]) {
                    *i += 1;
                    val = val * 8 + u32::from(input[*i] - b'0');
                    digits += 1;
                }
                res.text.push((val & 0xFF) as u8);
            } else {
                res.text.push(esc);
            }
        }
    }
    res
}

fn interpret_escapes(input: &[u8], percent_b_mode: bool) -> EscapeResult {
    let mut res = EscapeResult::default();
    let mut i = 0usize;
    while i < input.len() {
        if input[i] != b'\\' {
            res.text.push(input[i]);
            i += 1;
            continue;
        }
        let esc = interpret_escape_at(input, &mut i, percent_b_mode);
        res.text.extend_from_slice(&esc.text);
        if esc.bad_unicode {
            res.bad_unicode = true;
            return res;
        }
        if esc.stop_output {
            res.stop_output = true;
            return res;
        }
        i += 1;
    }
    res
}

fn is_known_conversion(c: char) -> bool {
    matches!(
        c,
        '%' | 's'
            | 'b'
            | 'q'
            | 'c'
            | 'd'
            | 'i'
            | 'u'
            | 'o'
            | 'x'
            | 'X'
            | 'f'
            | 'F'
            | 'e'
            | 'E'
            | 'g'
            | 'G'
            | 'a'
            | 'A'
    )
}

fn parse_format_spec(format: &[u8], pos: &mut usize) -> FormatSpec {
    let mut spec = FormatSpec::default();
    let mut i = *pos + 1;

    while i < format.len() {
        let c = format[i];
        if matches!(c, b'-' | b'+' | b' ' | b'#' | b'0') {
            spec.flags.push(c as char);
            if c == b'-' {
                spec.left_adjust = true;
            }
            i += 1;
        } else if c == b'\'' {
            i += 1;
        } else {
            break;
        }
    }

    if i < format.len() && format[i] == b'*' {
        spec.dynamic_width = true;
        i += 1;
    } else {
        while i < format.len() && format[i].is_ascii_digit() {
            spec.width.push(format[i] as char);
            i += 1;
        }
    }

    if i < format.len() && format[i] == b'.' {
        spec.has_precision = true;
        i += 1;
        if i < format.len() && format[i] == b'*' {
            spec.dynamic_precision = true;
            i += 1;
        } else {
            while i < format.len() && format[i].is_ascii_digit() {
                spec.precision.push(format[i] as char);
                i += 1;
            }
        }
    }

    while i < format.len() && matches!(format[i], b'h' | b'l' | b'j' | b'z' | b't' | b'L') {
        i += 1;
    }

    if i >= format.len() {
        *pos = format.len().saturating_sub(1);
        return spec;
    }

    spec.conversion = format[i] as char;
    spec.valid = true;
    *pos = i;
    spec.consumes_argument = matches!(
        spec.conversion,
        'b' | 'c'
            | 'd'
            | 'i'
            | 'u'
            | 'o'
            | 'x'
            | 'X'
            | 'f'
            | 'F'
            | 'e'
            | 'E'
            | 'g'
            | 'G'
            | 'a'
            | 'A'
            | 's'
            | 'q'
    );
    spec
}

fn parse_count(text: &str, fallback: usize) -> usize {
    if text.is_empty() {
        return fallback;
    }
    text.parse::<usize>().unwrap_or(fallback)
}

fn format_string_bytes(mut value: Vec<u8>, spec: &FormatSpec) -> Vec<u8> {
    if spec.has_precision {
        let max_len = parse_count(&spec.precision, 0);
        if value.len() > max_len {
            value.truncate(max_len);
        }
    }
    let width = parse_count(&spec.width, 0);
    if width <= value.len() {
        return value;
    }
    let pad = width - value.len();
    let mut out = Vec::with_capacity(width);
    if spec.left_adjust {
        out.extend_from_slice(&value);
        out.resize(width, b' ');
    } else {
        out.resize(pad, b' ');
        out.extend_from_slice(&value);
    }
    out
}

fn posixly_correct_enabled(ctx: &Ctx) -> bool {
    ctx.env.get("POSIXLY_CORRECT").is_some()
}

fn warn_numeric(arg: &str, msg: &str, had_error: &mut bool, io: &mut Io) {
    let _ = writeln!(io.stderr, "printf: '{arg}': {msg}");
    *had_error = true;
}

fn consume_char_constant(
    arg: &str,
    had_error: &mut bool,
    ctx: &Ctx,
    io: &mut Io,
) -> Option<i64> {
    let bytes = arg.as_bytes();
    if bytes.is_empty() || (bytes[0] != b'\'' && bytes[0] != b'"') {
        return None;
    }
    if bytes.len() < 2 {
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return Some(0);
    }
    let val = i64::from(bytes[1]);
    if bytes.len() > 2 && !posixly_correct_enabled(ctx) {
        let _ = writeln!(
            io.stderr,
            "printf: warning: {}: character(s) following character constant have been ignored",
            &arg[2..]
        );
    }
    Some(val)
}

fn parse_signed_arg(
    args: &[String],
    arg_index: &mut usize,
    had_error: &mut bool,
    ctx: &Ctx,
    io: &mut Io,
) -> i64 {
    if *arg_index >= args.len() {
        return 0;
    }
    let arg = &args[*arg_index];
    *arg_index += 1;

    if let Some(cv) = consume_char_constant(arg, had_error, ctx, io) {
        return cv;
    }

    let trimmed = arg.trim_start();
    if trimmed.is_empty() {
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return 0;
    }
    let (neg, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('+') {
        (false, r)
    } else {
        (false, trimmed)
    };
    let (radix, digits_str) = if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        (16u32, r)
    } else if rest.starts_with('0') && rest.len() > 1 && rest.as_bytes()[1].is_ascii_digit() {
        (8u32, &rest[1..])
    } else {
        (10u32, rest)
    };

    let mut end_idx = 0usize;
    for (idx, ch) in digits_str.char_indices() {
        if ch.is_digit(radix) {
            end_idx = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if end_idx == 0 {
        if radix == 8 {
            if digits_str.is_empty() {
                return 0;
            }
        }
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return 0;
    }
    let num_part = &digits_str[..end_idx];
    let trailing = &digits_str[end_idx..];

    let mag = u64::from_str_radix(num_part, radix);
    let val = match mag {
        Ok(m) => {
            if neg {
                if m > (i64::MAX as u64) + 1 {
                    warn_numeric(arg, "Numerical result out of range", had_error, io);
                    return i64::MIN;
                }
                if m == (i64::MAX as u64) + 1 {
                    i64::MIN
                } else {
                    -(m as i64)
                }
            } else if m > i64::MAX as u64 {
                warn_numeric(arg, "Numerical result out of range", had_error, io);
                return i64::MAX;
            } else {
                m as i64
            }
        }
        Err(_) => {
            warn_numeric(arg, "Numerical result out of range", had_error, io);
            return if neg { i64::MIN } else { i64::MAX };
        }
    };
    if !trailing.is_empty() {
        warn_numeric(arg, "value not completely converted", had_error, io);
    }
    val
}

fn parse_unsigned_arg(
    args: &[String],
    arg_index: &mut usize,
    had_error: &mut bool,
    ctx: &Ctx,
    io: &mut Io,
) -> u64 {
    if *arg_index >= args.len() {
        return 0;
    }
    let arg = &args[*arg_index];
    *arg_index += 1;

    if let Some(cv) = consume_char_constant(arg, had_error, ctx, io) {
        return cv as u64;
    }

    let trimmed = arg.trim_start();
    if trimmed.is_empty() {
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return 0;
    }
    let (neg, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('+') {
        (false, r)
    } else {
        (false, trimmed)
    };
    let (radix, digits_str) = if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        (16u32, r)
    } else if rest.starts_with('0') && rest.len() > 1 && rest.as_bytes()[1].is_ascii_digit() {
        (8u32, &rest[1..])
    } else {
        (10u32, rest)
    };

    let mut end_idx = 0usize;
    for (idx, ch) in digits_str.char_indices() {
        if ch.is_digit(radix) {
            end_idx = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if end_idx == 0 {
        if radix == 8 && digits_str.is_empty() {
            return 0;
        }
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return 0;
    }
    let num_part = &digits_str[..end_idx];
    let trailing = &digits_str[end_idx..];

    let val = match u64::from_str_radix(num_part, radix) {
        Ok(m) => {
            if neg {
                m.wrapping_neg()
            } else {
                m
            }
        }
        Err(_) => {
            warn_numeric(arg, "Numerical result out of range", had_error, io);
            return u64::MAX;
        }
    };
    if !trailing.is_empty() {
        warn_numeric(arg, "value not completely converted", had_error, io);
    }
    val
}

fn parse_float_arg(
    args: &[String],
    arg_index: &mut usize,
    had_error: &mut bool,
    ctx: &Ctx,
    io: &mut Io,
) -> f64 {
    if *arg_index >= args.len() {
        return 0.0;
    }
    let arg = &args[*arg_index];
    *arg_index += 1;

    if let Some(cv) = consume_char_constant(arg, had_error, ctx, io) {
        return cv as f64;
    }

    let trimmed = arg.trim_start();
    if trimmed.is_empty() {
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return 0.0;
    }
    match trimmed.parse::<f64>() {
        Ok(v) => v,
        Err(_) => {
            warn_numeric(arg, "expected a numeric value", had_error, io);
            0.0
        }
    }
}

fn format_int_spec(spec: &FormatSpec, signed: Option<i64>, unsigned: u64) -> String {
    let plus = spec.flags.contains('+');
    let space = spec.flags.contains(' ');
    let alt = spec.flags.contains('#');
    let zero_pad = !spec.left_adjust && !spec.has_precision && spec.flags.contains('0');
    let prec = if spec.has_precision {
        Some(parse_count(&spec.precision, 0))
    } else {
        None
    };

    let (sign, mut digits, mut prefix) = if let Some(sv) = signed {
        let neg = sv < 0;
        let mag = sv.unsigned_abs();
        let d = if prec == Some(0) && mag == 0 {
            String::new()
        } else {
            format!("{mag}")
        };
        let s = if neg {
            "-"
        } else if plus {
            "+"
        } else if space {
            " "
        } else {
            ""
        };
        (s, d, "")
    } else {
        let d = if prec == Some(0) && unsigned == 0 {
            String::new()
        } else {
            match spec.conversion {
                'o' => format!("{unsigned:o}"),
                'x' => format!("{unsigned:x}"),
                'X' => format!("{unsigned:X}"),
                _ => format!("{unsigned}"),
            }
        };
        let p = if alt && unsigned != 0 {
            match spec.conversion {
                'o' => "0",
                'x' => "0x",
                'X' => "0X",
                _ => "",
            }
        } else if alt && spec.conversion == 'o' && d.is_empty() {
            "0"
        } else {
            ""
        };
        ("", d, p)
    };

    if let Some(p) = prec {
        if digits.len() < p {
            digits = format!("{}{digits}", "0".repeat(p - digits.len()));
        }
        if spec.conversion == 'o' && prefix == "0" && digits.starts_with('0') {
            prefix = "";
        }
    }

    let width = parse_count(&spec.width, 0);
    let body_len = sign.len() + prefix.len() + digits.len();
    if width <= body_len {
        return format!("{sign}{prefix}{digits}");
    }
    let pad = width - body_len;
    if spec.left_adjust {
        format!("{sign}{prefix}{digits}{}", " ".repeat(pad))
    } else if zero_pad {
        format!("{sign}{prefix}{}{digits}", "0".repeat(pad))
    } else {
        format!("{}{sign}{prefix}{digits}", " ".repeat(pad))
    }
}

fn format_float_spec(spec: &FormatSpec, val: f64) -> String {
    let plus = spec.flags.contains('+');
    let space = spec.flags.contains(' ');
    let alt = spec.flags.contains('#');
    let zero_pad = !spec.left_adjust && spec.flags.contains('0');
    let upper = spec.conversion.is_ascii_uppercase();
    let prec = if spec.has_precision {
        parse_count(&spec.precision, 0)
    } else {
        6
    };

    let neg = val.is_sign_negative() && !val.is_nan();
    let sign = if neg {
        "-"
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };
    let abs_v = val.abs();

    let body = if abs_v.is_nan() {
        if upper { "NAN".to_string() } else { "nan".to_string() }
    } else if abs_v.is_infinite() {
        if upper { "INF".to_string() } else { "inf".to_string() }
    } else {
        match spec.conversion {
            'f' | 'F' => {
                let mut s = format!("{abs_v:.prec$}");
                if alt && prec == 0 && !s.contains('.') {
                    s.push('.');
                }
                s
            }
            'e' | 'E' => {
                let raw = format!("{abs_v:.prec$e}");
                let (mant, exp_part) = raw.split_once('e').unwrap_or((&raw, "0"));
                let exp_i: i32 = exp_part.parse().unwrap_or(0);
                let exp_ch = if upper { 'E' } else { 'e' };
                let exp_sign = if exp_i < 0 { '-' } else { '+' };
                let exp_abs = exp_i.unsigned_abs();
                let mut m = mant.to_string();
                if alt && prec == 0 && !m.contains('.') {
                    m.push('.');
                }
                format!("{m}{exp_ch}{exp_sign}{exp_abs:02}")
            }
            'g' | 'G' => {
                let sig = prec.max(1);
                let exp = if abs_v == 0.0 {
                    0
                } else {
                    abs_v.log10().floor() as i32
                };
                if exp < -4 || exp >= sig as i32 {
                    let p = sig - 1;
                    let raw = format!("{abs_v:.p$e}");
                    let (mant, exp_part) = raw.split_once('e').unwrap_or((&raw, "0"));
                    let exp_i: i32 = exp_part.parse().unwrap_or(0);
                    let exp_ch = if upper { 'E' } else { 'e' };
                    let exp_sign = if exp_i < 0 { '-' } else { '+' };
                    let mut m = mant.to_string();
                    if !alt && m.contains('.') {
                        while m.ends_with('0') {
                            m.pop();
                        }
                        if m.ends_with('.') {
                            m.pop();
                        }
                    } else if alt && !m.contains('.') {
                        m.push('.');
                    }
                    format!("{m}{exp_ch}{exp_sign}{:02}", exp_i.unsigned_abs())
                } else {
                    let dec_prec = (sig as i32 - 1 - exp).max(0) as usize;
                    let mut m = format!("{abs_v:.dec_prec$}");
                    if !alt && m.contains('.') {
                        while m.ends_with('0') {
                            m.pop();
                        }
                        if m.ends_with('.') {
                            m.pop();
                        }
                    } else if alt && !m.contains('.') {
                        m.push('.');
                    }
                    m
                }
            }
            'a' | 'A' => {
                let bits = abs_v.to_bits();
                let exp_bits = ((bits >> 52) & 0x7FF) as i32;
                let frac = bits & ((1u64 << 52) - 1);
                let (lead, exp) = if exp_bits == 0 {
                    if frac == 0 {
                        ('0', 0)
                    } else {
                        ('0', -1022)
                    }
                } else {
                    ('1', exp_bits - 1023)
                };
                let mut hex_frac = if upper {
                    format!("{frac:013X}")
                } else {
                    format!("{frac:013x}")
                };
                if !spec.has_precision {
                    while hex_frac.ends_with('0') {
                        hex_frac.pop();
                    }
                } else if prec < hex_frac.len() {
                    hex_frac.truncate(prec);
                } else if prec > hex_frac.len() {
                    hex_frac.push_str(&"0".repeat(prec - hex_frac.len()));
                }
                let pfx = if upper { "0X" } else { "0x" };
                let p_ch = if upper { 'P' } else { 'p' };
                let e_sign = if exp < 0 { '-' } else { '+' };
                if hex_frac.is_empty() && !alt {
                    format!("{pfx}{lead}{p_ch}{e_sign}{}", exp.unsigned_abs())
                } else {
                    format!("{pfx}{lead}.{hex_frac}{p_ch}{e_sign}{}", exp.unsigned_abs())
                }
            }
            _ => format!("{abs_v}"),
        }
    };

    let width = parse_count(&spec.width, 0);
    let total = sign.len() + body.len();
    if width <= total {
        return format!("{sign}{body}");
    }
    let pad = width - total;
    if spec.left_adjust {
        format!("{sign}{body}{}", " ".repeat(pad))
    } else if zero_pad && abs_v.is_finite() {
        format!("{sign}{}{body}", "0".repeat(pad))
    } else {
        format!("{}{sign}{body}", " ".repeat(pad))
    }
}

fn render_directive(
    spec: &FormatSpec,
    args: &[String],
    arg_index: &mut usize,
    had_error: &mut bool,
    stop_output: &mut bool,
    ctx: &Ctx,
    io: &mut Io,
) -> Vec<u8> {
    match spec.conversion {
        '%' => b"%".to_vec(),
        's' => {
            let s = if *arg_index < args.len() {
                let v = args[*arg_index].as_bytes().to_vec();
                *arg_index += 1;
                v
            } else {
                Vec::new()
            };
            format_string_bytes(s, spec)
        }
        'b' => {
            let raw = if *arg_index < args.len() {
                let v = args[*arg_index].as_bytes();
                *arg_index += 1;
                v
            } else {
                b""
            };
            let esc = interpret_escapes(raw, true);
            if esc.bad_unicode {
                *had_error = true;
                *stop_output = true;
                let _ = writeln!(io.stderr, "printf: missing hexadecimal number in escape");
            } else {
                *stop_output = esc.stop_output;
            }
            format_string_bytes(esc.text, spec)
        }
        'q' => {
            if *arg_index >= args.len() {
                return Vec::new();
            }
            let val = &args[*arg_index];
            *arg_index += 1;
            let quoted = ls::shell_escape_quote_display_name(val, false);
            format_string_bytes(quoted.into_bytes(), spec)
        }
        'c' => {
            let ch = if *arg_index < args.len() {
                let b = args[*arg_index].as_bytes().first().copied().unwrap_or(0);
                *arg_index += 1;
                b
            } else {
                0
            };
            format_string_bytes(vec![ch], spec)
        }
        'd' | 'i' => {
            let v = parse_signed_arg(args, arg_index, had_error, ctx, io);
            format_int_spec(spec, Some(v), 0).into_bytes()
        }
        'u' | 'o' | 'x' | 'X' => {
            let v = parse_unsigned_arg(args, arg_index, had_error, ctx, io);
            format_int_spec(spec, None, v).into_bytes()
        }
        'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 'a' | 'A' => {
            let v = parse_float_arg(args, arg_index, had_error, ctx, io);
            format_float_spec(spec, v).into_bytes()
        }
        other => format!("%{other}").into_bytes(),
    }
}

fn render_once(
    format: &[u8],
    args: &[String],
    arg_index: &mut usize,
    had_error: &mut bool,
    ctx: &Ctx,
    io: &mut Io,
) -> RenderResult {
    let mut res = RenderResult::default();
    let mut i = 0usize;
    while i < format.len() {
        if format[i] == b'\\' {
            let esc = interpret_escape_at(format, &mut i, false);
            res.text.extend_from_slice(&esc.text);
            if esc.bad_unicode {
                *had_error = true;
                res.stop_output = true;
                let _ = writeln!(io.stderr, "printf: missing hexadecimal number in escape");
                return res;
            }
            if esc.stop_output {
                res.stop_output = true;
                return res;
            }
            i += 1;
            continue;
        }
        if format[i] != b'%' {
            res.text.push(format[i]);
            i += 1;
            continue;
        }

        let spec_start = i;
        let mut spec = parse_format_spec(format, &mut i);
        if !spec.valid || !is_known_conversion(spec.conversion) {
            let directive = String::from_utf8_lossy(&format[spec_start..=(i.min(format.len() - 1))]);
            let d = if directive.is_empty() { "%" } else { directive.as_ref() };
            *had_error = true;
            res.stop_output = true;
            let _ = writeln!(io.stderr, "printf: {d}: invalid conversion specification");
            return res;
        }

        if spec.dynamic_width {
            let w = parse_signed_arg(args, arg_index, had_error, ctx, io);
            if w < 0 {
                spec.left_adjust = true;
                spec.width = w.unsigned_abs().to_string();
            } else {
                spec.width = w.to_string();
            }
        }
        if spec.dynamic_precision {
            let p = parse_signed_arg(args, arg_index, had_error, ctx, io);
            if p >= 0 {
                spec.has_precision = true;
                spec.precision = p.to_string();
            } else {
                spec.has_precision = false;
                spec.precision.clear();
            }
        }

        if spec.consumes_argument {
            res.had_argument_directive = true;
            if *arg_index < args.len() {
                res.consumed_argument = true;
            }
        }

        let mut dir_stopped = false;
        let rendered = render_directive(&spec, args, arg_index, had_error, &mut dir_stopped, ctx, io);
        res.text.extend_from_slice(&rendered);
        if dir_stopped {
            res.stop_output = true;
            return res;
        }
        i += 1;
    }
    res
}

pub fn printf_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut pos: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    if pos.len() == 1 {
        if pos[0] == "--help" {
            let _ = write!(io.stdout, "{HELP}");
            return Ok(0);
        }
        if pos[0] == "--version" {
            let _ = write!(
                io.stdout,
                "{}",
                gnuhelp::coreutils_version("printf", "WinuxCmd")
            );
            return Ok(0);
        }
    }
    if pos.first().map(String::as_str) == Some("--") {
        pos.remove(0);
    }

    if pos.is_empty() {
        let _ = writeln!(
            io.stderr,
            "printf: missing operand\nTry 'printf --help' for more information."
        );
        return Ok(1);
    }

    let format = pos[0].as_bytes().to_vec();
    let mut arg_index = 1usize;
    let mut had_error = false;
    let mut format_stopped = false;
    let mut result = Vec::new();

    loop {
        let rendered = render_once(&format, &pos, &mut arg_index, &mut had_error, ctx, io);
        result.extend_from_slice(&rendered.text);
        format_stopped = rendered.stop_output;
        if rendered.stop_output || !rendered.had_argument_directive || !rendered.consumed_argument {
            break;
        }
        if arg_index >= pos.len() {
            break;
        }
    }

    if let Err(e) = io.stdout.write_all(&result) {
        if e.kind() == ErrorKind::BrokenPipe {
            return Ok(141);
        }
        let _ = writeln!(io.stderr, "printf: write error: {}", fsutil::reason(&e));
        return Ok(1);
    }

    if !format_stopped && arg_index < pos.len() {
        let _ = writeln!(
            io.stderr,
            "printf: warning: ignoring excess arguments, starting with '{}'",
            pos[arg_index]
        );
    }

    Ok(u32::from(had_error))
}

#[cfg(test)]
mod tests {
    use super::printf_cmd;
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(args: &[&str]) -> (u32, String, String) {
        let sc = ScratchCtx::new("printf");
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = printf_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn basic_formats_and_reuse() {
        let (rc, out, err) = run(&["%s=%d\\n", "a", "-1", "b", "255"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "a=-1\nb=255\n");
    }

    #[test]
    fn hex_octal_char_const_and_percent_b() {
        let (rc, out, err) = run(&["%x %o %d %b", "255", "8", "'A", "hi\\n\\cbye"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "ff 10 65 hi\n");
    }

    #[test]
    fn floats_and_dynamic_width() {
        let (rc, out, err) = run(&["%*.2f %.2e %g", "6", "3.14159", "1234.5", "0.0000123"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "  3.14 1.23e+03 1.23e-05");
    }

    #[test]
    fn excess_args_warning_and_invalid_spec() {
        let (rc, out, err) = run(&["hi\\n", "extra"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "hi\n");
        assert!(err.contains("ignoring excess arguments"));

        let (rc2, _, err2) = run(&["%y", "1"]);
        assert_eq!(rc2, 1);
        assert!(err2.contains("invalid conversion specification"));
    }
}
