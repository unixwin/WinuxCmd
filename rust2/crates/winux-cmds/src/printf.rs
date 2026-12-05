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

fn split_sign(s: &str) -> (bool, &str) {
    if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    }
}

/// Byte length of the longest prefix `strtold` would consume (leading
/// whitespace included), or 0 when the string does not start a conversion.
fn numeric_prefix_len(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && (b[i] == b' ' || (0x09..=0x0d).contains(&b[i])) {
        i += 1;
    }
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let after_sign = i;
    let rest = &s[after_sign..];
    let lower = rest.to_ascii_lowercase();
    if lower.starts_with("infinity") {
        return after_sign + 8;
    }
    if lower.starts_with("inf") {
        return after_sign + 3;
    }
    if lower.starts_with("nan") {
        // strtold also accepts nan(n-char-sequence); the sequence cannot
        // contain ')' by construction of the grammar.
        if rest.as_bytes().get(3) == Some(&b'(') {
            if let Some(pos) = rest[4..].find(')') {
                return after_sign + 4 + pos + 1;
            }
        }
        return after_sign + 3;
    }
    if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] | 0x20) == b'x' {
        let mut j = i + 2;
        let mut digits = 0usize;
        while j < b.len() && b[j].is_ascii_hexdigit() {
            j += 1;
            digits += 1;
        }
        if j < b.len() && b[j] == b'.' {
            j += 1;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            // "0x" with no hex digit converts only the leading 0.
            return after_sign + 1;
        }
        if j < b.len() && (b[j] | 0x20) == b'p' {
            let mut k = j + 1;
            if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
                k += 1;
            }
            let first = k;
            while k < b.len() && b[k].is_ascii_digit() {
                k += 1;
            }
            if k > first {
                j = k;
            }
        }
        return j;
    }
    let mut j = i;
    let mut digits = 0usize;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
        digits += 1;
    }
    if j < b.len() && b[j] == b'.' {
        j += 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0;
    }
    if j < b.len() && (b[j] | 0x20) == b'e' {
        let mut k = j + 1;
        if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
            k += 1;
        }
        let first = k;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k > first {
            j = k;
        }
    }
    j
}

/// Mantissa and binary exponent of the hex-float body that follows "0x":
/// value = mant * 2^exp2.
fn hex_mantissa(body: &str) -> (BigUint, i64) {
    let mut mant = BigUint::default();
    let mut frac_nibbles = 0i64;
    let mut seen_dot = false;
    let mut exp10 = 0i64;
    let b = body.as_bytes();
    let mut i = 0usize;
    let mut p_at = None;
    while i < b.len() {
        match b[i] {
            b'.' => {
                seen_dot = true;
                i += 1;
            }
            c if c.is_ascii_hexdigit() => {
                mant.mul_add_u32(16, hex_value(c).unwrap_or(0));
                if seen_dot {
                    frac_nibbles += 1;
                }
                i += 1;
            }
            _ => {
                p_at = Some(i);
                break;
            }
        }
    }
    if let Some(p) = p_at {
        let mut j = p + 1;
        let mut eneg = false;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            eneg = b[j] == b'-';
            j += 1;
        }
        let mut ev = 0i64;
        while j < b.len() && b[j].is_ascii_digit() {
            ev = ev.saturating_mul(10).saturating_add(i64::from(b[j] - b'0'));
            j += 1;
        }
        exp10 = if eneg { -ev } else { ev };
    }
    (mant, exp10.saturating_sub(4 * frac_nibbles))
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
                let mut val = if percent_b_mode {
                    0
                } else {
                    u32::from(esc - b'0')
                };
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

fn consume_char_constant(arg: &str, had_error: &mut bool, ctx: &Ctx, io: &mut Io) -> Option<i64> {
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
    let (radix, digits_str) =
        if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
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
    let (radix, digits_str) =
        if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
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

#[derive(Clone, Default)]
struct BigUint {
    limbs: Vec<u32>, // little-endian base 2^32
}

impl BigUint {
    fn from_u64(mut v: u64) -> Self {
        let mut limbs = Vec::new();
        while v > 0 {
            limbs.push((v & 0xFFFF_FFFF) as u32);
            v >>= 32;
        }
        Self { limbs }
    }
    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }
    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }
    fn bit_len(&self) -> usize {
        if let Some(&top) = self.limbs.last() {
            (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize)
        } else {
            0
        }
    }
    fn shl_bits(&mut self, shift: usize) {
        if self.is_zero() || shift == 0 {
            return;
        }
        let word_shift = shift / 32;
        let bit_shift = shift % 32;
        let mut out = vec![0u32; word_shift];
        let mut carry = 0u64;
        for &l in &self.limbs {
            let v = (u64::from(l) << bit_shift) | carry;
            out.push((v & 0xFFFF_FFFF) as u32);
            carry = v >> 32;
        }
        if carry > 0 {
            out.push(carry as u32);
        }
        self.limbs = out;
        self.trim();
    }
    fn mul_add_u32(&mut self, mul: u32, add: u32) {
        let mut carry = u64::from(add);
        for l in &mut self.limbs {
            let v = u64::from(*l) * u64::from(mul) + carry;
            *l = (v & 0xFFFF_FFFF) as u32;
            carry = v >> 32;
        }
        while carry > 0 {
            self.limbs.push((carry & 0xFFFF_FFFF) as u32);
            carry >>= 32;
        }
        self.trim();
    }
    fn mul_pow5(&mut self, mut p: usize) {
        while p >= 13 {
            self.mul_add_u32(1_220_703_125, 0); // 5^13
            p -= 13;
        }
        if p > 0 {
            let mut m = 1u32;
            for _ in 0..p {
                m *= 5;
            }
            self.mul_add_u32(m, 0);
        }
    }
    fn cmp_val(&self, other: &Self) -> std::cmp::Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for i in (0..self.limbs.len()).rev() {
            if self.limbs[i] != other.limbs[i] {
                return self.limbs[i].cmp(&other.limbs[i]);
            }
        }
        std::cmp::Ordering::Equal
    }
    fn sub_assign(&mut self, other: &Self) {
        let mut borrow = 0i64;
        for i in 0..self.limbs.len() {
            let a = i64::from(self.limbs[i]);
            let b = if i < other.limbs.len() {
                i64::from(other.limbs[i])
            } else {
                0
            };
            let mut d = a - b - borrow;
            if d < 0 {
                d += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            self.limbs[i] = d as u32;
        }
        self.trim();
    }
    // Divide self by divisor, returning (quotient_u64_clamped, remainder).
    // Intended when quotient fits in u64 (or small digit).
    fn div_rem_big(&self, divisor: &Self) -> (Self, Self) {
        if self.cmp_val(divisor) == std::cmp::Ordering::Less {
            return (Self::default(), self.clone());
        }
        let mut rem = Self::default();
        let mut q = vec![0u32; self.limbs.len()];
        for i in (0..self.bit_len()).rev() {
            rem.shl_bits(1);
            if (self.limbs[i / 32] >> (i % 32)) & 1 != 0 {
                if rem.limbs.is_empty() {
                    rem.limbs.push(1);
                } else {
                    rem.limbs[0] |= 1;
                }
            }
            if rem.cmp_val(divisor) != std::cmp::Ordering::Less {
                rem.sub_assign(divisor);
                q[i / 32] |= 1u32 << (i % 32);
            }
        }
        let mut q_big = Self { limbs: q };
        q_big.trim();
        (q_big, rem)
    }
    fn to_u64(&self) -> u64 {
        let lo = u64::from(*self.limbs.first().unwrap_or(&0));
        let hi = u64::from(*self.limbs.get(1).unwrap_or(&0));
        lo | (hi << 32)
    }
    fn bit(&self, index: usize) -> bool {
        let limb = index / 32;
        limb < self.limbs.len() && (self.limbs[limb] >> (index % 32)) & 1 != 0
    }
    // Low 64 bits of self >> shift; the caller sizes the result.
    fn shr_to_u64(&self, shift: usize) -> u64 {
        let mut out = 0u64;
        for bit in 0..64 {
            if self.bit(shift + bit) {
                out |= 1u64 << bit;
            }
        }
        out
    }
    // True when any of the low `n` bits is set.
    fn any_bits_below(&self, n: usize) -> bool {
        let whole = n / 32;
        if self.limbs.iter().take(whole).any(|&l| l != 0) {
            return true;
        }
        let extra = n % 32;
        extra != 0 && whole < self.limbs.len() && (self.limbs[whole] & ((1u32 << extra) - 1)) != 0
    }
    fn div_u32(&mut self, d: u32) -> u32 {
        let mut rem = 0u64;
        for i in (0..self.limbs.len()).rev() {
            let cur = (rem << 32) | u64::from(self.limbs[i]);
            self.limbs[i] = (cur / u64::from(d)) as u32;
            rem = cur % u64::from(d);
        }
        self.trim();
        rem as u32
    }
}

#[derive(Clone, Copy)]
enum Ext80Kind {
    Zero,
    Normal,
    Inf,
    Nan,
}

#[derive(Clone, Copy)]
struct Ext80 {
    neg: bool,
    kind: Ext80Kind,
    sig: u64,  // bit 63 = 1 when Normal
    exp2: i32, // value = sig * 2^exp2
}

/// A `strtold`-style conversion: the value, the number of input bytes consumed
/// (leading whitespace included) and whether errno would be ERANGE - overflow,
/// or an underflow that discarded nonzero bits.
struct ParsedNum {
    val: Ext80,
    used: usize,
    range_error: bool,
}

impl Ext80 {
    fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self {
                neg: false,
                kind: Ext80Kind::Zero,
                sig: 0,
                exp2: 0,
            };
        }
        let neg = v < 0;
        let mag = v.unsigned_abs();
        let lz = mag.leading_zeros() as i32;
        Self {
            neg,
            kind: Ext80Kind::Normal,
            sig: mag << lz,
            exp2: -lz,
        }
    }

    /// `strtold`: the longest numeric prefix wins, hex floats included, so
    /// `1.2tail` converts 1.2 (the caller reports the left-over bytes) and
    /// `-v` is not a number at all.
    fn parse(s: &str) -> Option<ParsedNum> {
        let used = numeric_prefix_len(s);
        if used == 0 {
            return None;
        }
        let token = &s[..used];
        let rest = split_sign(token.trim_start()).1;
        let lower = rest.to_ascii_lowercase();
        if lower.starts_with("inf") || lower.starts_with("nan") {
            let val = Self::parse_decimal(token).ok()?;
            return Some(ParsedNum {
                val,
                used,
                range_error: false,
            });
        }
        if rest.len() > 2 && rest.as_bytes()[0] == b'0' && (rest.as_bytes()[1] | 0x20) == b'x' {
            let (mant, exp2) = hex_mantissa(&rest[2..]);
            let (val, range_error) =
                Self::from_mantissa(split_sign(token.trim_start()).0, &mant, exp2);
            return Some(ParsedNum {
                val,
                used,
                range_error,
            });
        }
        let core = Self::parse_decimal(token).ok()?;
        let nonzero = rest.bytes().any(|b| (b'1'..=b'9').contains(&b));
        let (val, mut range_error) = core.clamp();
        // parse_decimal short-circuits 10^|exp| > 4950 before the rounding
        // step can see the range error.
        if nonzero && matches!(val.kind, Ext80Kind::Inf | Ext80Kind::Zero) {
            range_error = true;
        }
        Some(ParsedNum {
            val,
            used,
            range_error,
        })
    }

    /// x87 range clamp of a 64-bit normalized significand.
    fn clamp(self) -> (Self, bool) {
        match self.kind {
            Ext80Kind::Normal => {
                Self::from_mantissa(self.neg, &BigUint::from_u64(self.sig), i64::from(self.exp2))
            }
            _ => (self, false),
        }
    }

    /// Round value = mant * 2^exp2 the way `strtold` stores it: 64 significand
    /// bits for normals, the coarser 2^-16445 subnormal grid below 2^-16382,
    /// infinity above 2^16384. A subnormal that discards nonzero bits is the
    /// ERANGE case coreutils reports as "Numerical result out of range".
    fn from_mantissa(neg: bool, mant: &BigUint, exp2: i64) -> (Self, bool) {
        let zero = Self {
            neg,
            kind: Ext80Kind::Zero,
            sig: 0,
            exp2: 0,
        };
        let nbits = mant.bit_len() as i64;
        if nbits == 0 {
            return (zero, false);
        }
        let e = nbits - 1 + exp2;
        if e > 16383 {
            return (
                Self {
                    neg,
                    kind: Ext80Kind::Inf,
                    sig: 0,
                    exp2: 0,
                },
                true,
            );
        }
        let keep = if e >= -16382 { 64 } else { e + 16446 };
        if keep <= 0 {
            return (zero, true);
        }
        let drop = nbits - keep;
        let (mut sig, mut e2, inexact) = if drop > 0 {
            let q = mant.shr_to_u64(drop as usize);
            let half = mant.bit(drop as usize - 1);
            let sticky = mant.any_bits_below(drop as usize - 1);
            let up = half && (sticky || (q & 1) == 1);
            (q.wrapping_add(u64::from(up)), exp2 + drop, true)
        } else {
            let mut m = mant.clone();
            m.shl_bits((-drop) as usize);
            (m.to_u64(), exp2 + drop, false)
        };
        if sig == 0 {
            // The rounding carried out of 2^64.
            sig = 1u64 << 63;
            e2 += 1;
        }
        let lz = sig.leading_zeros();
        sig <<= lz;
        e2 -= i64::from(lz);
        if e2 + 63 > 16383 {
            return (
                Self {
                    neg,
                    kind: Ext80Kind::Inf,
                    sig: 0,
                    exp2: 0,
                },
                true,
            );
        }
        let range_error = inexact && e < -16382;
        (
            Self {
                neg,
                kind: Ext80Kind::Normal,
                sig,
                exp2: e2 as i32,
            },
            range_error,
        )
    }

    // Decimal-only core: the whole token must be a number (a caller that
    // wants strtold's longest-prefix behaviour passes the prefix).
    fn parse_decimal(s: &str) -> Result<Self, ()> {
        let t = s.trim_start();
        if t.is_empty() {
            return Err(());
        }
        let (neg, rest) = if let Some(r) = t.strip_prefix('-') {
            (true, r)
        } else if let Some(r) = t.strip_prefix('+') {
            (false, r)
        } else {
            (false, t)
        };
        let lower = rest.to_ascii_lowercase();
        if lower == "inf" || lower == "infinity" {
            return Ok(Self {
                neg,
                kind: Ext80Kind::Inf,
                sig: 0,
                exp2: 0,
            });
        }
        if lower.starts_with("nan") {
            return Ok(Self {
                neg,
                kind: Ext80Kind::Nan,
                sig: 0,
                exp2: 0,
            });
        }

        let bytes = rest.as_bytes();
        let mut i = 0usize;
        let mut digits = Vec::new();
        let mut saw_digit = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            saw_digit = true;
            digits.push(bytes[i] - b'0');
            i += 1;
        }
        let mut frac_len = 0i32;
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                saw_digit = true;
                digits.push(bytes[i] - b'0');
                frac_len += 1;
                i += 1;
            }
        }
        if !saw_digit {
            return Err(());
        }
        let mut exp10: i32 = -frac_len;
        if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
            let saved = i;
            i += 1;
            let mut eneg = false;
            if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                eneg = bytes[i] == b'-';
                i += 1;
            }
            if i < bytes.len() && bytes[i].is_ascii_digit() {
                let mut ev = 0i32;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    ev = ev
                        .saturating_mul(10)
                        .saturating_add(i32::from(bytes[i] - b'0'));
                    i += 1;
                }
                exp10 += if eneg { -ev } else { ev };
            } else {
                i = saved;
            }
        }
        if i != bytes.len() {
            return Err(());
        }

        // Trim leading/trailing zeros
        let first_nz = digits.iter().position(|&d| d != 0);
        let Some(start) = first_nz else {
            return Ok(Self {
                neg,
                kind: Ext80Kind::Zero,
                sig: 0,
                exp2: 0,
            });
        };
        let mut end = digits.len();
        while end > start && digits[end - 1] == 0 {
            end -= 1;
            exp10 += 1;
        }
        let mut mant = BigUint::default();
        for &d in &digits[start..end] {
            mant.mul_add_u32(10, u32::from(d));
        }

        // Value = mant * 10^exp10 = mant * 5^exp10 * 2^exp10
        if exp10 > 4950 {
            return Ok(Self {
                neg,
                kind: Ext80Kind::Inf,
                sig: 0,
                exp2: 0,
            });
        }
        if exp10 < -4950 {
            return Ok(Self {
                neg,
                kind: Ext80Kind::Zero,
                sig: 0,
                exp2: 0,
            });
        }

        let (mut num, mut den, mut base_exp2) = if exp10 >= 0 {
            mant.mul_pow5(exp10 as usize);
            (mant, BigUint::from_u64(1), exp10)
        } else {
            let mut d = BigUint::from_u64(1);
            d.mul_pow5((-exp10) as usize);
            (mant, d, exp10)
        };

        // Shift num or den so that floor(num / den) has ~64 bits.
        let nbits = num.bit_len() as i32;
        let dbits = den.bit_len() as i32;
        let shift = (dbits + 64) - nbits;
        if shift >= 0 {
            num.shl_bits(shift as usize);
            base_exp2 -= shift;
        } else {
            den.shl_bits((-shift) as usize);
            base_exp2 -= shift;
        }
        let (mut q, rem) = num.div_rem_big(&den);
        let mut qv = q.to_u64();
        let mut cmp_half = {
            let mut r2 = rem.clone();
            r2.shl_bits(1);
            r2.cmp_val(&den)
        };
        // Ensure bit 63 is set (if q had 65 bits, shift right by 1 including bit 64)
        if q.bit_len() > 64 {
            let odd = (qv & 1) != 0;
            let bit64 = u64::from(*q.limbs.get(2).unwrap_or(&0)) & 1;
            qv = (qv >> 1) | (bit64 << 63);
            base_exp2 += 1;
            let round_up = if odd {
                cmp_half != std::cmp::Ordering::Less || !rem.is_zero() || (qv & 1) != 0
            } else {
                false
            };
            if round_up {
                qv += 1;
            }
        } else {
            let round_up = match cmp_half {
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Equal => (qv & 1) != 0,
                std::cmp::Ordering::Less => false,
            };
            if round_up {
                qv = qv.wrapping_add(1);
                if qv == 0 {
                    qv = 1u64 << 63;
                    base_exp2 += 1;
                }
            }
            if qv != 0 {
                let lz = qv.leading_zeros() as i32;
                qv <<= lz;
                base_exp2 -= lz;
            }
        }
        let _ = &mut q;
        let _ = &mut cmp_half;
        Ok(Self {
            neg,
            kind: Ext80Kind::Normal,
            sig: qv,
            exp2: base_exp2,
        })
    }

    // Round sig * 2^exp2 to decimal with `prec` digits after decimal (for 'f')
    // or `sig_digits` total significant digits (for 'e'/'g').
    fn format_decimal(&self, conv: char, prec: usize, alt: bool, has_prec: bool) -> String {
        let upper = conv.is_ascii_uppercase();
        let p = if has_prec { prec } else { 6 };
        match self.kind {
            Ext80Kind::Nan => return if upper { "NAN".into() } else { "nan".into() },
            Ext80Kind::Inf => return if upper { "INF".into() } else { "inf".into() },
            Ext80Kind::Zero => {
                return match conv {
                    'f' | 'F' => {
                        if p == 0 {
                            if alt {
                                "0.".into()
                            } else {
                                "0".into()
                            }
                        } else {
                            format!("0.{}", "0".repeat(p))
                        }
                    }
                    'e' | 'E' => {
                        let ech = if upper { 'E' } else { 'e' };
                        if p == 0 {
                            if alt {
                                format!("0.{ech}+00")
                            } else {
                                format!("0{ech}+00")
                            }
                        } else {
                            format!("0.{}{ech}+00", "0".repeat(p))
                        }
                    }
                    'g' | 'G' => {
                        if alt {
                            let sig = p.max(1);
                            if sig <= 1 {
                                "0.".into()
                            } else {
                                format!("0.{}", "0".repeat(sig - 1))
                            }
                        } else {
                            "0".into()
                        }
                    }
                    _ => "0".into(),
                };
            }
            Ext80Kind::Normal => {}
        }

        // Convert Normal (sig * 2^exp2) to exact decimal digits + dec_exp
        // Wait: for large |exp2|, approximate via f64 for extreme exponents,
        // and use exact BigUint for normal range (|exp2| <= 500).
        if self.exp2.abs() > 500 {
            let f = (self.sig as f64) * 2f64.powi(self.exp2);
            let mut spec = FormatSpec::default();
            spec.conversion = conv;
            spec.has_precision = has_prec;
            spec.precision = prec.to_string();
            if alt {
                spec.flags.push('#');
            }
            return format_float_spec_f64(&spec, f);
        }

        // Exact decimal conversion of sig * 2^exp2
        let (mut num, mut den) = if self.exp2 >= 0 {
            let mut n = BigUint::from_u64(self.sig);
            n.shl_bits(self.exp2 as usize);
            (n, BigUint::from_u64(1))
        } else {
            let mut d = BigUint::from_u64(1);
            d.shl_bits((-self.exp2) as usize);
            (BigUint::from_u64(self.sig), d)
        };

        // Integer part and fractional part
        let (int_q, mut rem) = num.div_rem_big(&den);
        let mut int_digits = Vec::new();
        {
            let mut iq = int_q;
            if iq.is_zero() {
                int_digits.push(0u8);
            } else {
                while !iq.is_zero() {
                    int_digits.push(iq.div_u32(10) as u8);
                }
                int_digits.reverse();
            }
        }

        // Helper: generate k fractional digits + remainder comparison
        let mut frac_digits = Vec::new();
        let needed_frac = match conv {
            'f' | 'F' => p + 2,
            'e' | 'E' => p + 25,
            'g' | 'G' => p.max(1) + 25,
            _ => p + 2,
        };
        for _ in 0..needed_frac {
            if rem.is_zero() {
                frac_digits.push(0);
                continue;
            }
            rem.mul_add_u32(10, 0);
            let (q, r2) = rem.div_rem_big(&den);
            frac_digits.push(q.to_u64() as u8);
            rem = r2;
        }
        let rem_nz = !rem.is_zero();

        // Round half-to-even at position `round_at` in combined digit stream
        let mut all = int_digits.clone();
        let int_len = int_digits.len();
        all.extend_from_slice(&frac_digits);

        let first_nz = all.iter().position(|&d| d != 0).unwrap_or(0);
        let round_at = match conv {
            'f' | 'F' => int_len + p,
            'e' | 'E' => first_nz + p + 1,
            'g' | 'G' => first_nz + p.max(1),
            _ => int_len + p,
        };

        if round_at < all.len() {
            let next_d = all[round_at];
            let has_tail = all[round_at + 1..].iter().any(|&d| d != 0) || rem_nz;
            let round_up = if next_d > 5 {
                true
            } else if next_d < 5 {
                false
            } else if has_tail {
                true
            } else {
                round_at > 0 && (all[round_at - 1] & 1) != 0
            };
            all.truncate(round_at);
            if round_up {
                let mut carry = 1u8;
                for d in all.iter_mut().rev() {
                    let s = *d + carry;
                    *d = s % 10;
                    carry = s / 10;
                    if carry == 0 {
                        break;
                    }
                }
                if carry > 0 {
                    all.insert(0, carry);
                }
            }
        }
        let carry_len = all.len() as isize - round_at as isize;
        let new_int_len = (int_len as isize + carry_len).max(0) as usize;

        match conv {
            'f' | 'F' => {
                while all.len() < new_int_len + p {
                    all.push(0);
                }
                let int_s: String = all[..new_int_len]
                    .iter()
                    .map(|d| (b'0' + *d) as char)
                    .collect();
                let frac_s: String = all[new_int_len..new_int_len + p]
                    .iter()
                    .map(|d| (b'0' + *d) as char)
                    .collect();
                if p == 0 {
                    if alt {
                        format!("{int_s}.")
                    } else {
                        int_s
                    }
                } else {
                    format!("{int_s}.{frac_s}")
                }
            }
            'e' | 'E' => {
                let fnz = all.iter().position(|&d| d != 0).unwrap_or(0);
                let exp10 = (new_int_len as i32) - 1 - (fnz as i32);
                let lead = (b'0' + all[fnz]) as char;
                let mut frac_s = String::new();
                for k in 1..=p {
                    let d = all.get(fnz + k).copied().unwrap_or(0);
                    frac_s.push((b'0' + d) as char);
                }
                let ech = if upper { 'E' } else { 'e' };
                let esign = if exp10 < 0 { '-' } else { '+' };
                let eabs = exp10.unsigned_abs();
                if p == 0 {
                    if alt {
                        format!("{lead}.{ech}{esign}{eabs:02}")
                    } else {
                        format!("{lead}{ech}{esign}{eabs:02}")
                    }
                } else {
                    format!("{lead}.{frac_s}{ech}{esign}{eabs:02}")
                }
            }
            'g' | 'G' => {
                let sig = p.max(1);
                let fnz = all.iter().position(|&d| d != 0).unwrap_or(0);
                let exp10 = (new_int_len as i32) - 1 - (fnz as i32);
                if exp10 < -4 || exp10 >= sig as i32 {
                    let lead = (b'0' + all[fnz]) as char;
                    let mut frac_s = String::new();
                    for k in 1..sig {
                        let d = all.get(fnz + k).copied().unwrap_or(0);
                        frac_s.push((b'0' + d) as char);
                    }
                    if !alt {
                        while frac_s.ends_with('0') {
                            frac_s.pop();
                        }
                    }
                    let ech = if upper { 'E' } else { 'e' };
                    let esign = if exp10 < 0 { '-' } else { '+' };
                    let eabs = exp10.unsigned_abs();
                    if frac_s.is_empty() && !alt {
                        format!("{lead}{ech}{esign}{eabs:02}")
                    } else {
                        format!("{lead}.{frac_s}{ech}{esign}{eabs:02}")
                    }
                } else {
                    let dec_prec = (sig as i32 - 1 - exp10).max(0) as usize;
                    while all.len() < new_int_len + dec_prec {
                        all.push(0);
                    }
                    let int_s: String = all[..new_int_len]
                        .iter()
                        .map(|d| (b'0' + *d) as char)
                        .collect();
                    let mut frac_s: String = all[new_int_len..new_int_len + dec_prec]
                        .iter()
                        .map(|d| (b'0' + *d) as char)
                        .collect();
                    if !alt {
                        while frac_s.ends_with('0') {
                            frac_s.pop();
                        }
                    }
                    if frac_s.is_empty() && !alt {
                        int_s
                    } else {
                        format!("{int_s}.{frac_s}")
                    }
                }
            }
            _ => unreachable!(),
        }
    }
}

fn format_float_spec_f64(spec: &FormatSpec, val: f64) -> String {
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
        if upper {
            "NAN".to_string()
        } else {
            "nan".to_string()
        }
    } else if abs_v.is_infinite() {
        if upper {
            "INF".to_string()
        } else {
            "inf".to_string()
        }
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

fn parse_ext80_arg(
    args: &[String],
    arg_index: &mut usize,
    had_error: &mut bool,
    ctx: &Ctx,
    io: &mut Io,
) -> Ext80 {
    if *arg_index >= args.len() {
        return Ext80::from_i64(0);
    }
    let arg = &args[*arg_index];
    *arg_index += 1;

    if let Some(cv) = consume_char_constant(arg, had_error, ctx, io) {
        return Ext80::from_i64(cv);
    }

    let Some(parsed) = Ext80::parse(arg) else {
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return Ext80::from_i64(0);
    };
    if parsed.range_error {
        warn_numeric(arg, "Numerical result out of range", had_error, io);
    }
    if parsed.used < arg.len() {
        warn_numeric(arg, "value not completely converted", had_error, io);
    }
    parsed.val
}

/// glibc's `%La` form: the leading hex digit is the top nibble of the 80-bit
/// significand and the exponent is the binade exponent minus three, so
/// 1.5 renders as `0xcp-3` rather than the normalized `0x1.8p+0`.
fn format_ext80_hex(spec: &FormatSpec, val: Ext80) -> String {
    let upper = spec.conversion == 'A';
    let plus = spec.flags.contains('+');
    let space = spec.flags.contains(' ');
    let alt = spec.flags.contains('#');
    let zero_pad = !spec.left_adjust && spec.flags.contains('0');
    let finite = matches!(val.kind, Ext80Kind::Zero | Ext80Kind::Normal);
    let neg = val.neg && !matches!(val.kind, Ext80Kind::Nan);
    let sign = if neg {
        "-"
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };

    let body = match val.kind {
        Ext80Kind::Nan => "nan".to_string(),
        Ext80Kind::Inf => "inf".to_string(),
        _ => {
            let (m, mut exp) = if matches!(val.kind, Ext80Kind::Zero) {
                (0u64, 0i64)
            } else {
                // value = sig * 2^exp2 = (sig / 2^63) * 2^(exp2 + 63)
                let e = i64::from(val.exp2) + 63;
                if e < -16382 {
                    // Subnormals keep printing the 2^-16385-scaled field, so
                    // their leading digit is the top bit group of that field.
                    (val.sig >> ((-(e + 16382)) as u32), -16385)
                } else {
                    (val.sig, e - 3)
                }
            };
            let mask: u64 = (1u64 << 60) - 1;
            let mut lead = m >> 60;
            let frac = m & mask;
            let frac_str = if spec.has_precision {
                let prec = parse_count(&spec.precision, 0);
                if prec >= 15 {
                    let mut s = format!("{frac:015x}");
                    s.push_str(&"0".repeat(prec - 15));
                    s
                } else {
                    let shift = 60 - 4 * prec;
                    let high = m >> shift;
                    let low = m & ((1u64 << shift) - 1);
                    let half = 1u64 << (shift - 1);
                    let mut rounded = high;
                    if low > half || (low == half && (high & 1) == 1) {
                        rounded += 1;
                    }
                    if rounded == 1u64 << (4 + 4 * prec) {
                        // Carry out of the top nibble: 0xf.f... rounds to 0x1p+4.
                        lead = 1;
                        exp += 4;
                        "0".repeat(prec)
                    } else {
                        lead = rounded >> (4 * prec);
                        if prec == 0 {
                            String::new()
                        } else {
                            format!(
                                "{:0width$x}",
                                rounded & ((1u64 << (4 * prec)) - 1),
                                width = prec
                            )
                        }
                    }
                }
            } else {
                let mut s = format!("{frac:015x}");
                while s.ends_with('0') {
                    s.pop();
                }
                s
            };
            let exp_str = format!("p{}{}", if exp < 0 { '-' } else { '+' }, exp.unsigned_abs());
            if frac_str.is_empty() && !alt {
                format!("{lead:x}{exp_str}")
            } else {
                format!("{lead:x}.{frac_str}{exp_str}")
            }
        }
    };

    let body = if upper {
        body.to_ascii_uppercase()
    } else {
        body
    };
    let prefix = if upper { "0X" } else { "0x" };
    let full = if finite {
        format!("{sign}{prefix}{body}")
    } else {
        format!("{sign}{body}")
    };
    let width = parse_count(&spec.width, 0);
    if width <= full.len() {
        return full;
    }
    let pad = width - full.len();
    if spec.left_adjust {
        format!("{full}{}", " ".repeat(pad))
    } else if zero_pad && finite {
        // glibc fills between the 0x prefix and the digits.
        format!("{sign}{prefix}{}{body}", "0".repeat(pad))
    } else {
        format!("{}{full}", " ".repeat(pad))
    }
}

fn format_ext80_spec(spec: &FormatSpec, val: Ext80) -> String {
    let plus = spec.flags.contains('+');
    let space = spec.flags.contains(' ');
    let alt = spec.flags.contains('#');
    let zero_pad = !spec.left_adjust && spec.flags.contains('0');
    let prec = if spec.has_precision {
        parse_count(&spec.precision, 0)
    } else {
        6
    };
    let is_nan = matches!(val.kind, Ext80Kind::Nan);
    let is_finite = matches!(val.kind, Ext80Kind::Zero | Ext80Kind::Normal);
    let sign = if val.neg && !is_nan {
        "-"
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };
    let body = val.format_decimal(spec.conversion, prec, alt, spec.has_precision);
    let width = parse_count(&spec.width, 0);
    let total = sign.len() + body.len();
    if width <= total {
        return format!("{sign}{body}");
    }
    let pad = width - total;
    if spec.left_adjust {
        format!("{sign}{body}{}", " ".repeat(pad))
    } else if zero_pad && is_finite {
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
        'f' | 'F' | 'e' | 'E' | 'g' | 'G' => {
            let v = parse_ext80_arg(args, arg_index, had_error, ctx, io);
            format_ext80_spec(spec, v).into_bytes()
        }
        'a' | 'A' => {
            let v = parse_ext80_arg(args, arg_index, had_error, ctx, io);
            format_ext80_hex(spec, v).into_bytes()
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
            let directive =
                String::from_utf8_lossy(&format[spec_start..=(i.min(format.len() - 1))]);
            let d = if directive.is_empty() {
                "%"
            } else {
                directive.as_ref()
            };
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
        let rendered =
            render_directive(&spec, args, arg_index, had_error, &mut dir_stopped, ctx, io);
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
    let mut pos: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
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
    // WinuxCmd extension (declared by the C++ option table): "-v VAR" ahead of
    // the format assigns the output to a shell variable. The command process
    // owns no shell variables, so the pair is consumed here and the format is
    // the next operand - "-v" must never be taken as the format itself.
    if pos.len() >= 2 && pos[0] == "-v" {
        pos.drain(0..2);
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
    fn ext80_rounding_matches_glibc() {
        let (rc, out, err) = run(&["%.2e %.2f %.2f %.0f", "2.455", "2.455", "0.125", "0.5"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "2.45e+00 2.45 0.12 0");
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

    // GNU parity of the numeric core: strtold converts the longest prefix,
    // and an inexact subnormal is ERANGE while an exact hex one is not.
    #[test]
    fn strtold_prefix_and_numeric_warnings() {
        let (rc, out, err) = run(&["%d:%g", "abc", "1.2tail"]);
        assert_eq!(rc, 1);
        assert_eq!(out, "0:1.2");
        assert!(err.contains("expected a numeric value"), "err={err}");
        assert!(err.contains("value not completely converted"), "err={err}");

        let (rc2, out2, err2) = run(&["%a\\n", "1.5tail"]);
        assert_eq!(rc2, 1);
        assert_eq!(out2, "0xcp-3\n");
        assert!(
            err2.contains("value not completely converted"),
            "err={err2}"
        );

        let (rc3, out3, _) = run(&["%a\\n", "1e-4935"]);
        assert_eq!(rc3, 1);
        assert_eq!(out3, "0x0.009bf0c3ba2738bp-16385\n");
    }

    #[test]
    fn leading_v_extension_is_consumed_and_not_the_format() {
        let (rc, out, err) = run(&["-v", "var", "%s\\n", "x"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "x\n");

        // After the format operand -v is data, exactly like GNU.
        let (rc2, out2, _) = run(&["%s\\n", "-v", "x"]);
        assert_eq!(rc2, 0);
        assert_eq!(out2, "-v\nx\n");
    }

    #[test]
    fn hex_float_glibc_form() {
        let (rc, out, err) = run(&["%a\\n%a\\n%a\\n", "1.5", "3", "0.1"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "0xcp-3\n0xcp-2\n0xc.ccccccccccccccdp-7\n");
    }

    #[test]
    fn hex_float_precision_carry_and_alt() {
        let (rc, out, err) = run(&[
            "%.2a\\n%.0a\\n%#a\\n%A\\n",
            "1.5",
            "0xf.fffffffffffffffp-3",
            "1.5",
            "1.5",
        ]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "0xc.00p-3\n0x1p+1\n0xc.p-3\n0XCP-3\n");
    }

    #[test]
    fn hex_float_wide_significand_rounds_to_80_bits() {
        let (rc, out, err) = run(&[
            "%a\\n%.20a\\n",
            "0x1.23456789abcdef123456789p+100",
            "0x1.23456789abcdef123456789p+100",
        ]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "0x9.1a2b3c4d5e6f789p+97\n0x9.1a2b3c4d5e6f78900000p+97\n"
        );
    }

    #[test]
    fn hex_float_subnormals() {
        let (rc, out, err) = run(&[
            "%a\\n%a\\n%.3a\\n",
            "0x1p-16445",
            "0x0.fffffffffffffffp-16382",
            "0x0.123456789abcdefp-16382",
        ]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "0x0.000000000000001p-16385\n0x7.ffffffffffffff8p-16385\n0x0.91ap-16385\n"
        );
    }

    #[test]
    fn hex_float_zero_sign_and_zero_padding() {
        let (rc, out, err) = run(&["%a\\n%a\\n%a\\n%020a\\n", "0", "-0", "-1.5", "1.5"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "0x0p+0\n-0x0p+0\n-0xcp-3\n0x00000000000000cp-3\n");
    }
}
