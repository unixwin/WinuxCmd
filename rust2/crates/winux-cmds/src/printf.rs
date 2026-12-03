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
    /// printf.c print_esc dies on a malformed escape (`\x` without a hex
    /// digit, `\u`/`\U` short of its 4/8 hex digits, a surrogate code
    /// point): the diagnostic. The text formatted before the escape is
    /// still output, nothing after it (#1995).
    fatal: Option<String>,
}

const MISSING_HEX: &str = "missing hexadecimal number in escape";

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
    /// The `'` grouping flag (or glibc's `I`) appeared.
    grouping: bool,
    /// The conversion char directly follows the `%`: no flag, width,
    /// precision or length modifier (the only shape printf.c accepts for
    /// `%%`, `%b` and `%q`).
    bare: bool,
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
            // [GNU] printf.c print_esc: `\x` needs one or two hex digits
            // and dies without one (`printf 'abc\xg'` prints abc, rc 1).
            if digits == 0 {
                res.fatal = Some(MISSING_HEX.to_owned());
                return res;
            }
            res.text.push((val & 0xFF) as u8);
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
            // [GNU] print_esc: every one of the 4/8 digits is required
            // (`\UD800` has four of eight), and a surrogate is rejected
            // by name with lowercase hex at the escape's width.
            if digits < wanted {
                res.fatal = Some(MISSING_HEX.to_owned());
                return res;
            }
            if (0xD800..=0xDFFF).contains(&val) {
                res.fatal = Some(format!(
                    "invalid universal character name \\{}{val:0wanted$x}",
                    char::from(esc)
                ));
                return res;
            }
            if val <= 0x10_FFFF {
                append_utf8(&mut res.text, val);
            } else {
                // gnulib unicodeio fallback_failure_callback: a value no
                // charset can hold prints as \UXXXXXXXX (probed 9.4:
                // `printf '\U00110000'` echoes it, rc 0).
                res.text
                    .extend_from_slice(format!("\\U{val:08X}").as_bytes());
            }
        }
        b'0'..=b'7' => {
            // [GNU] print_esc: up to three octal digits. Under %b
            // (octal_0) one leading 0 is skipped first, so `\NNN` and
            // `\0NNN` both work there (`%b '\1'` is 0x01); in FORMAT the
            // 0 counts as one of the three (`\0101` is BS then '1').
            let mut j = *i;
            if percent_b_mode && esc == b'0' {
                j += 1;
            }
            let mut val = 0u32;
            let mut digits = 0;
            while j < input.len() && digits < 3 && (b'0'..=b'7').contains(&input[j]) {
                val = val * 8 + u32::from(input[j] - b'0');
                j += 1;
                digits += 1;
            }
            *i = j - 1;
            res.text.push((val & 0xFF) as u8);
        }
        // [GNU] print_esc: any other escape is output as written,
        // backslash included (`\8` stays `\8`, in FORMAT and in %b).
        _ => res.text.extend_from_slice(&[b'\\', esc]),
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
        if esc.fatal.is_some() {
            res.fatal = esc.fatal;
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

/// printf.c's `ok[]` table: whether a directive may end in its conversion
/// char, as narrowed by its flags (#1995). `%%`, `%b` and `%q` are only
/// recognized bare (`%5%`, `%-b`, `%.1q` are invalid); `'`/`I` rule out
/// a A c e E o s x X, `#` rules out c d i s u, `0` rules out c and s, and
/// a precision rules out c (`%.2c`, `%05c`: "invalid conversion
/// specification", rc 1, probed coreutils 9.4).
fn conversion_allowed(spec: &FormatSpec) -> bool {
    let alt = spec.flags.contains('#');
    let zero = spec.flags.contains('0');
    match spec.conversion {
        '%' | 'b' | 'q' => spec.bare,
        'c' => !spec.grouping && !alt && !zero && !spec.has_precision,
        's' => !spec.grouping && !alt && !zero,
        'd' | 'i' | 'u' => !alt,
        'o' | 'x' | 'X' | 'e' | 'E' | 'a' | 'A' => !spec.grouping,
        'f' | 'F' | 'g' | 'G' => true,
        _ => false,
    }
}

fn parse_format_spec(format: &[u8], pos: &mut usize) -> FormatSpec {
    let mut spec = FormatSpec::default();
    let start = *pos;
    let mut i = start + 1;

    while i < format.len() {
        let c = format[i];
        if matches!(c, b'-' | b'+' | b' ' | b'#' | b'0') {
            spec.flags.push(c as char);
            if c == b'-' {
                spec.left_adjust = true;
            }
            i += 1;
        } else if c == b'\'' || c == b'I' {
            // [GNU] printf.c takes glibc's `I` like `'`: accepted, and
            // only narrows the conversions it may combine with.
            spec.grouping = true;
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

    spec.bare = i == start + 1;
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

    // strtoimax: an out-of-range magnitude saturates with ERANGE.
    let scan = scan_int(arg.as_bytes());
    let (val, out_of_range) = match scan.magnitude {
        Some(m) if scan.neg && m <= 1u64 << 63 => ((m as i64).wrapping_neg(), false),
        Some(m) if !scan.neg && m <= i64::MAX as u64 => (m as i64, false),
        _ => (if scan.neg { i64::MIN } else { i64::MAX }, true),
    };
    verify_int_scan(arg, &scan, out_of_range, had_error, io);
    val
}

/// glibc `strtoimax`/`strtoumax` with base 0, as printf.c's STRTOX calls
/// them (coreutils 9.4 on glibc 2.39, which takes C2x binary constants,
/// #1995): optional white space and sign, then a `0x`/`0X` (hex),
/// `0b`/`0B` (binary) or leading-`0` (octal) prefix and the longest run of
/// digits of that base. A `0x`/`0b` prefix with no digit of its base
/// after it is not part of the number: the `0` converts and the scan
/// stops at the letter (`0x`, `0b2` are 0 with an unconverted tail), and
/// an octal run stops at its first non-octal digit (`08` is 0, `019` 1).
struct IntScan {
    neg: bool,
    /// The digits' value; `None` when it does not fit in 64 bits.
    magnitude: Option<u64>,
    /// Bytes converted; 0 means no conversion (glibc leaves endptr at the
    /// start of the argument, white space included).
    consumed: usize,
}

fn scan_int(s: &[u8]) -> IntScan {
    let at = |k: usize| s.get(k).copied();
    let digit = |b: Option<u8>, radix: u32| b.and_then(|b| char::from(b).to_digit(radix));
    let mut i = 0;
    while matches!(at(i), Some(b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')) {
        i += 1;
    }
    let neg = at(i) == Some(b'-');
    if matches!(at(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let (radix, start) = match (at(i), at(i + 1)) {
        (Some(b'0'), Some(b'x' | b'X')) if digit(at(i + 2), 16).is_some() => (16, i + 2),
        (Some(b'0'), Some(b'b' | b'B')) if digit(at(i + 2), 2).is_some() => (2, i + 2),
        (Some(b'0'), _) => (8, i),
        _ => (10, i),
    };
    let mut end = start;
    let mut magnitude = Some(0u64);
    while let Some(d) = digit(at(end), radix) {
        magnitude = magnitude
            .and_then(|m| m.checked_mul(u64::from(radix)))
            .and_then(|m| m.checked_add(u64::from(d)));
        end += 1;
    }
    if end == start {
        return IntScan {
            neg: false,
            magnitude: Some(0),
            consumed: 0,
        };
    }
    IntScan {
        neg,
        magnitude,
        consumed: end,
    }
}

/// printf.c verify(): ERANGE wins, then an unconverted tail is "expected
/// a numeric value" when nothing converted and "value not completely
/// converted" otherwise. An empty argument has no tail, so it is 0
/// without a warning (`printf %d ''`: 0, rc 0, #1995).
fn verify_int_scan(
    arg: &str,
    scan: &IntScan,
    out_of_range: bool,
    had_error: &mut bool,
    io: &mut Io,
) {
    if out_of_range {
        warn_numeric(arg, "Numerical result out of range", had_error, io);
    } else if scan.consumed < arg.len() {
        let msg = if scan.consumed == 0 {
            "expected a numeric value"
        } else {
            "value not completely converted"
        };
        warn_numeric(arg, msg, had_error, io);
    }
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

    // strtoumax: a leading '-' negates in the unsigned type; only a
    // magnitude beyond 64 bits is ERANGE (UINTMAX_MAX).
    let scan = scan_int(arg.as_bytes());
    let (val, out_of_range) = match scan.magnitude {
        Some(m) if scan.neg => (m.wrapping_neg(), false),
        Some(m) => (m, false),
        None => (u64::MAX, true),
    };
    verify_int_scan(arg, &scan, out_of_range, had_error, io);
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

    // [GNU] strtold("") converts nothing and leaves no tail: 0, no
    // warning (#1995); white space alone still is no number.
    if arg.is_empty() {
        return 0.0;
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
            let b = if i < other.limbs.len() { i64::from(other.limbs[i]) } else { 0 };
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
    sig: u64,   // bit 63 = 1 when Normal
    exp2: i32,  // value = sig * 2^exp2
}

impl Ext80 {
    fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self { neg: false, kind: Ext80Kind::Zero, sig: 0, exp2: 0 };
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

    fn parse(s: &str) -> Result<Self, ()> {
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
            return Ok(Self { neg, kind: Ext80Kind::Inf, sig: 0, exp2: 0 });
        }
        if lower.starts_with("nan") {
            return Ok(Self { neg, kind: Ext80Kind::Nan, sig: 0, exp2: 0 });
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
                    ev = ev.saturating_mul(10).saturating_add(i32::from(bytes[i] - b'0'));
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
            return Ok(Self { neg, kind: Ext80Kind::Zero, sig: 0, exp2: 0 });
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
            return Ok(Self { neg, kind: Ext80Kind::Inf, sig: 0, exp2: 0 });
        }
        if exp10 < -4950 {
            return Ok(Self { neg, kind: Ext80Kind::Zero, sig: 0, exp2: 0 });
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
        Ok(Self { neg, kind: Ext80Kind::Normal, sig: qv, exp2: base_exp2 })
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
                            if alt { "0.".into() } else { "0".into() }
                        } else {
                            format!("0.{}", "0".repeat(p))
                        }
                    }
                    'e' | 'E' => {
                        let ech = if upper { 'E' } else { 'e' };
                        if p == 0 {
                            if alt { format!("0.{ech}+00") } else { format!("0{ech}+00") }
                        } else {
                            format!("0.{}{ech}+00", "0".repeat(p))
                        }
                    }
                    'g' | 'G' => {
                        if alt {
                            let sig = p.max(1);
                            if sig <= 1 { "0.".into() } else { format!("0.{}", "0".repeat(sig - 1)) }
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
            if alt { spec.flags.push('#'); }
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
                let int_s: String = all[..new_int_len].iter().map(|d| (b'0' + *d) as char).collect();
                let frac_s: String = all[new_int_len..new_int_len + p].iter().map(|d| (b'0' + *d) as char).collect();
                if p == 0 {
                    if alt { format!("{int_s}.") } else { int_s }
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
                    if alt { format!("{lead}.{ech}{esign}{eabs:02}") } else { format!("{lead}{ech}{esign}{eabs:02}") }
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
                    let int_s: String = all[..new_int_len].iter().map(|d| (b'0' + *d) as char).collect();
                    let mut frac_s: String = all[new_int_len..new_int_len + dec_prec].iter().map(|d| (b'0' + *d) as char).collect();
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

    // [GNU] strtold("") converts nothing and leaves no tail: 0, no
    // warning (#1995).
    if arg.is_empty() {
        return Ext80::from_i64(0);
    }
    let trimmed = arg.trim_start();
    if trimmed.is_empty() {
        warn_numeric(arg, "expected a numeric value", had_error, io);
        return Ext80::from_i64(0);
    }
    match Ext80::parse(trimmed) {
        Ok(v) => v,
        Err(()) => {
            warn_numeric(arg, "expected a numeric value", had_error, io);
            Ext80::from_i64(0)
        }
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
            if let Some(msg) = &esc.fatal {
                *had_error = true;
                *stop_output = true;
                let _ = writeln!(io.stderr, "printf: {msg}");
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
            let v = parse_float_arg(args, arg_index, had_error, ctx, io);
            format_float_spec_f64(spec, v).into_bytes()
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
            if let Some(msg) = &esc.fatal {
                *had_error = true;
                res.stop_output = true;
                let _ = writeln!(io.stderr, "printf: {msg}");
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
        if !spec.valid || !conversion_allowed(&spec) {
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

    fn run_bytes(args: &[&str]) -> (u32, Vec<u8>, String) {
        let sc = ScratchCtx::new("printf");
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = printf_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        let err = io.err();
        (rc, io.output, err)
    }

    // #1995 gap 1: glibc 2.38+ base-0 strtol takes C2x 0b/0B constants in
    // every integer conversion and in `*` width/precision; a 0x/0b prefix
    // without a digit of its base converts only the 0 (probed coreutils
    // 9.4 on glibc 2.39).
    #[test]
    fn integer_arguments_follow_glibc_base0_strtol() {
        let (rc, out, err) = run(&[
            "%d %u %x %i %d|%*d|%.*d\\n",
            "0b101",
            "0b11",
            "0b101",
            "0B101",
            "-0b101",
            "0b101",
            "7",
            "0b11",
            "7",
        ]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (0, "5 3 5 5 -5|    7|007\n", "")
        );

        let (rc, out, err) = run(&[
            "%d|%d|%u|%d|%d|%d|%d",
            "0b",
            "0b2",
            "0b1012",
            "0x",
            "0x1G",
            "08",
            "019",
        ]);
        assert_eq!(rc, 1);
        assert_eq!(out, "0|0|5|0|1|0|1");
        assert_eq!(
            err,
            "printf: '0b': value not completely converted\n\
             printf: '0b2': value not completely converted\n\
             printf: '0b1012': value not completely converted\n\
             printf: '0x': value not completely converted\n\
             printf: '0x1G': value not completely converted\n\
             printf: '08': value not completely converted\n\
             printf: '019': value not completely converted\n"
        );

        // 2^64 overflows both conversions (ERANGE saturation); -2^63 fits.
        let big = format!("0b1{}", "0".repeat(64));
        let (rc, out, err) = run(&["%d|%u", big.as_str(), big.as_str()]);
        assert_eq!(rc, 1);
        assert_eq!(out, "9223372036854775807|18446744073709551615");
        assert_eq!(
            err,
            format!("printf: '{big}': Numerical result out of range\n").repeat(2)
        );
        let min = format!("-0b1{}", "0".repeat(63));
        let (rc, out, err) = run(&["%d", min.as_str()]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (0, "-9223372036854775808", "")
        );
    }

    // #1995 gap 2: an empty argument converts to 0 with no tail to report.
    #[test]
    fn empty_numeric_argument_is_zero_without_warning() {
        let (rc, out, err) = run(&[
            "%d|%u|%x|%i|%f|%e|%g|%a|%*d|",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "5",
        ]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (0, "0|0|0|0|0.000000|0.000000e+00|0|0x0p+0|5|", "")
        );
        // white space alone still converts nothing
        let (rc, out, err) = run(&["%d|%f|", " ", " "]);
        assert_eq!(rc, 1);
        assert_eq!(out, "0|0.000000|");
        assert_eq!(err, "printf: ' ': expected a numeric value\n".repeat(2));
    }

    // #1995 gap 3: print_esc dies on `\x` without a hex digit; the text
    // formatted before the escape is still written.
    #[test]
    fn hex_escape_without_digits_is_fatal() {
        let msg = "printf: missing hexadecimal number in escape\n".to_owned();
        assert_eq!(run(&["\\x"]), (1, String::new(), msg.clone()));
        assert_eq!(run(&["abc\\xg"]), (1, "abc".to_owned(), msg.clone()));
        assert_eq!(run(&["%s\\x", "foo"]), (1, "foo".to_owned(), msg.clone()));
        assert_eq!(run(&["%b|%s", "ab\\xz", "next"]), (1, "ab".to_owned(), msg));
        // one or two digits still convert, and \x reads at most two
        let (rc, out, err) = run_bytes(&["\\x41\\x4a\\x4G"]);
        assert_eq!((rc, out, err.as_str()), (0, b"AJ\x04G".to_vec(), ""));
    }

    // #1995 gap 4: \u/\U need all 4/8 hex digits (`\UD800` has four of
    // eight); a surrogate is "invalid universal character name", spelled
    // in lowercase hex at the escape's width.
    #[test]
    fn unicode_escapes_need_every_digit_and_no_surrogate() {
        for (fmt, msg) in [
            ("\\UD800", "missing hexadecimal number in escape"),
            ("\\u12G4", "missing hexadecimal number in escape"),
            ("\\u", "missing hexadecimal number in escape"),
            ("\\uD800", "invalid universal character name \\ud800"),
            (
                "\\U0000DFFF",
                "invalid universal character name \\U0000dfff",
            ),
        ] {
            let (rc, out, err) = run(&[fmt]);
            assert_eq!((rc, out.as_str()), (1, ""), "{fmt}");
            assert_eq!(err, format!("printf: {msg}\n"), "{fmt}");
        }
        let (rc, out, err) = run(&["a%b|", "x\\uDBFFy"]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (
                1,
                "ax",
                "printf: invalid universal character name \\udbff\n"
            )
        );
        // scalar values encode as UTF-8; past U+10FFFF the gnulib fallback
        // spelling is printed
        let (rc, out, err) = run(&["\\u0041\\u00e9\\U0001F600|\\U00110000"]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (0, "A\u{e9}\u{1F600}|\\U00110000", "")
        );
    }

    // #1995 gap 5: under %b one leading 0 is optional before the up to
    // three octal digits; in FORMAT the 0 counts as one of the three. An
    // escape that is no escape (`\8`) keeps its backslash.
    #[test]
    fn percent_b_octal_takes_an_optional_leading_zero() {
        let (rc, out, err) = run_bytes(&[
            "%b|%b|%b|%b|%b|%b|%b|%b",
            "\\1",
            "\\12",
            "\\1012",
            "\\0101",
            "\\0",
            "\\08",
            "\\8",
            "\\777",
        ]);
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, b"\x01|\n|A2|A|\x00|\x008|\\8|\xff".to_vec());
        let (rc, out, _) = run_bytes(&["\\0101|\\101|\\400|\\8"]);
        assert_eq!((rc, out), (0, b"\x081|A|\x00|\\8".to_vec()));
    }

    // #1995 gap 6: printf.c's ok[] table. A precision or the 0 flag on %c
    // (and every other flag/conversion pair it rules out) dies with
    // "invalid conversion specification" before anything is consumed;
    // output from earlier directives stays.
    #[test]
    fn invalid_flag_conversion_pairs_are_rejected() {
        for spec in [
            "%.2c", "%05c", "%03c", "%.0c", "%.c", "%#c", "%'c", "%.*c", "%-05c", "%05s", "%#s",
            "%'s", "%#d", "%#i", "%#u", "%'x", "%'X", "%'o", "%'e", "%'E", "%'a", "%'A", "%Ix",
            "%5b", "%-b", "%.1q", "%lq", "%5%", "%l%",
        ] {
            let fmt = format!("ab{spec}|");
            let (rc, out, err) = run(&[fmt.as_str(), "1", "A"]);
            assert_eq!((rc, out.as_str()), (1, "ab"), "{spec}");
            assert_eq!(
                err,
                format!("printf: {spec}: invalid conversion specification\n"),
                "{spec}"
            );
        }
        // the directive dies even with no argument left
        let (rc, out, err) = run(&["%.2c|"]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (1, "", "printf: %.2c: invalid conversion specification\n")
        );
        // still valid: width and -/+/space on %c, '/I on d i u f g, # on o x
        let (rc, out, err) = run(&[
            "%-3c|%3c|%+c|% c|%'d|%'u|%Id|%#x|%#o|%'f|%'g|%%",
            "A",
            "B",
            "C",
            "D",
            "12345",
            "7",
            "5",
            "5",
            "5",
            "1",
            "2",
        ]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (0, "A  |  B|C|D|12345|7|5|0x5|05|1.000000|2|%", "")
        );
    }
}
