//! `tr` — GNU coreutils tr.c (9.4) semantics, probed byte-for-byte
//! against WSL coreutils 9.4 (rust2/target/probe/p-tr.sh + p2/p-fin).
//!
//! Byte-oriented translation: an operand char is one BYTE (probed:
//! `tr 'é' 'X'` maps BOTH bytes of é to X), even though the oracle runs
//! under a UTF-8 locale. SET grammar (tr.c parse order): `\NNN` octal
//! (1-3 digits), `\a\b\f\n\r\t\v\\` escapes (unknown `\z` degrades to
//! `z` silently, probed), `c1-c2` ranges (bare trailing `-` is literal,
//! probed), `[:class:]` with the C-locale byte tables expanded in BYTE
//! order (probed: `[:alpha:]` = A-Za-z, so `tr '[:alpha:][:digit:]' aXY`
//! maps b and c to Y), `[=c=]` equivalence, `[c*n]` repeats (count
//! decimal, octal when leading 0, empty or 0 = fill; a bad count dies
//! with `invalid repeat count 'b' in [c*n] construct`), and `[a-z]`
//! bracketed ranges. A `[` that opens none of these is a literal.
//!
//! Errors (rc 1): `missing operand`/`missing operand after 'a'` (+ the
//! translating / delete-squeeze second line, + try tail), the two-line
//! `when translating, the only character classes that may appear in
//! string2 are 'upper' and 'lower'`, `misaligned [:upper:] and/or
//! [:lower:] construct`, `range-endpoints of ... are in reverse
//! collating sequence order` (tr.c append_range).
//!
//! Modes: translate (SET2 shorter repeats its last char; `-t` truncates
//! SET1 to SET2's length first); `-c` translate maps EVERY complement
//! byte to SET2's LAST char (probed 3x: `-c a xyz` sends b..e to z);
//! `-d` deletes (only one operand without `-s`); `-ds` deletes then
//! squeezes SET2 (SET2 required); `-s` squeezes the last-specified
//! array after translate/delete. `[:upper:]`/`[:lower:]` in SET2 only
//! as an aligned pair with the opposite class at the same element index
//! in SET1 (probed: `tr a-z '[:upper:]'` misaligned error,
//! `tr '[:lower:]' '[:upper:]'` works).

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{tr, CmdResult, Ctx, Io};

const INPUT_CHUNK_SIZE: usize = 8192;

// The catalog supplies the UTF-8 delimiters. Match the entire quoted
// binding so that quote characters inside the operand survive unchanged.
fn locale_quotes(ctx: &Ctx, value: &str, message: String) -> String {
    if winux_core::locale::locale_is_utf8(ctx.env) {
        message
    } else {
        message.replace(&format!("\u{2018}{value}\u{2019}"), &format!("'{value}'"))
    }
}

fn missing_after(ctx: &Ctx, operand: &str) -> String {
    let message = tr!(
        ctx,
        "command.tr.error.missing_after",
        "missing operand after \u{2018}{operand}\u{2019}",
        operand = operand
    );
    locale_quotes(ctx, operand, message)
}

fn extra_operand(ctx: &Ctx, operand: &str) -> String {
    let message = tr!(
        ctx,
        "command.tr.error.extra_operand",
        "extra operand \u{2018}{operand}\u{2019}",
        operand = operand
    );
    locale_quotes(ctx, operand, message)
}

const OPTS: &[OptSpec] = &[
    // [GNU] -A: undocumented historical no-op. coreutils tr.c keeps 'A' in
    // its getopt string purely for BSD compatibility and ignores it
    // (probed WSL 9.4: `printf abc | tr -A a-z A-Z` -> ABC, rc 0). The 1.x
    // C++ body modelled it as an accepted flag and
    // tests/unit/tr/tr_unit_test.cpp pins that contract; the library
    // rejected it before the wire, so add it here rather than retire a GNU
    // spelling.
    OptSpec {
        short: Some('A'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "complement",
        takes_value: false,
    },
    OptSpec {
        short: Some('C'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "delete",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "squeeze-repeats",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "truncate-set1",
        takes_value: false,
    },
];

/// tr.c make_printable_char(): a printable byte stands for itself, any
/// other byte prints as a three-digit octal escape. Used only inside the
/// reverse-range diagnostic.
fn printable_char(c: u8) -> String {
    if (0x20..=0x7e).contains(&c) {
        (c as char).to_string()
    } else {
        format!("\\{c:03o}")
    }
}

/// tr.c append_range()'s fatal: the endpoints are printed in their
/// printable form inside literal single quotes (probed 9.4:
/// `tr 'z-a' x` -> range-endpoints of 'z-a' are in reverse collating
/// sequence order; `tr '\\200-\\100' x` -> '\\200-@').
fn reverse_range_err(lo: u8, hi: u8) -> SetErr {
    SetErr::Plain(format!(
        "range-endpoints of '{}-{}' are in reverse collating sequence order",
        printable_char(lo),
        printable_char(hi)
    ))
}

/// C-locale byte tables for the tr classes, expanded in byte order
/// ([:alpha:] = A-Za-z, probed).
fn class_bytes(name: &str) -> Option<Vec<u8>> {
    let all = |f: &dyn Fn(u8) -> bool| -> Vec<u8> { (0u8..=255).filter(|b| f(*b)).collect() };
    match name {
        "alnum" => Some(all(&|b| b.is_ascii_alphanumeric())),
        "alpha" => Some(all(&|b| b.is_ascii_alphabetic())),
        "blank" => Some(vec![b'\t', b' ']),
        "cntrl" => Some(all(&|b| b.is_ascii_control())),
        "digit" => Some(all(&|b| b.is_ascii_digit())),
        "graph" => Some(all(&|b| (0x21..=0x7e).contains(&b))),
        "lower" => Some(all(&|b| b.is_ascii_lowercase())),
        "print" => Some(all(&|b| (0x20..=0x7e).contains(&b))),
        "punct" => Some(all(&|b| b.is_ascii_punctuation())),
        "space" => Some(vec![b'\t', b'\n', 0x0b, 0x0c, b'\r', b' ']),
        "upper" => Some(all(&|b| b.is_ascii_uppercase())),
        "xdigit" => Some(all(&|b| b.is_ascii_hexdigit())),
        _ => None,
    }
}

enum SetErr {
    /// message printed verbatim, no try tail
    Plain(String),
}

/// A parsed SET: expanded bytes plus fill-marker bookkeeping.
struct SetSpec {
    bytes: Vec<u8>,
    /// Some(byte-index) of the `[c*]` fill request (and its char)
    fill_at: Option<(usize, u8)>,
    /// [:upper:]/[:lower:] anchors recorded as (element index, name)
    class_anchors: Vec<(usize, String)>,
}

fn escape_byte(input: &[u8], i: &mut usize, warnings: &mut Vec<String>, ctx: &Ctx) -> u8 {
    // input[*i] is the char after the backslash
    let c = input[*i];
    let out = match c {
        b'a' => 0x07,
        b'b' => 0x08,
        b'f' => 0x0c,
        b'n' => 0x0a,
        b'r' => 0x0d,
        b't' => 0x09,
        b'v' => 0x0b,
        b'\\' => 0x5c,
        b'0'..=b'7' => {
            // tr.c unquote(): up to three octal digits, but a third digit
            // that would push the value past 0377 is NOT consumed; GNU
            // warns and interprets the two-digit value followed by the
            // literal digit (probed 9.4: `tr '\400' x` warns
            // "the ambiguous octal escape \400 is being\n\tinterpreted as
            // the 2-byte sequence \040, 0" and maps space + '0').
            let mut val: u32 = 0;
            let mut n = 0;
            while n < 3 && *i < input.len() && (b'0'..=b'7').contains(&input[*i]) {
                let digit = (input[*i] - b'0') as u32;
                if n == 2 && val * 8 + digit > 0xff {
                    let d1 = input[*i - 2] as char;
                    let d2 = input[*i - 1] as char;
                    let d3 = input[*i] as char;
                    warnings.push(tr!(
                        ctx,
                        "command.tr.warn.ambiguous_octal",
                        "tr: warning: the ambiguous octal escape \\{d1}{d2}{d3} is being\n\
                         \tinterpreted as the 2-byte sequence \\0{d1}{d2}, {d3}",
                        d1 = d1,
                        d2 = d2,
                        d3 = d3
                    ));
                    return val as u8;
                }
                val = val * 8 + digit;
                *i += 1;
                n += 1;
            }
            return val as u8;
        }
        _ => c, // unknown escape degrades to the char itself
    };
    *i += 1;
    out
}

fn find_sub(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() || from > hay.len() - needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}

/// Index of the matching ']' for the '[' at `open` (no nesting).
fn find_close_bracket(hay: &[u8], open: usize) -> Option<usize> {
    (open + 1..hay.len()).find(|&i| hay[i] == b']')
}

fn valid_count(s: &[u8]) -> bool {
    !s.is_empty() && s.iter().all(|b| b.is_ascii_digit())
}

/// `[c*NN]` count: octal when it starts with '0', else decimal; None when
/// empty (the `[c*]` fill form). The leading-0 octal form with invalid
/// octal digits ("08") degrades to decimal, like GNU's strtoul fallback.
fn parse_repeat_count(s: &[u8]) -> Option<u64> {
    let text = String::from_utf8_lossy(s).into_owned();
    if text.starts_with('0') && text.len() > 1 {
        if let Ok(v) = u64::from_str_radix(&text, 8) {
            return Some(v);
        }
    }
    text.parse::<u64>().ok()
}

/// Parse one SET operand into bytes, handling classes, equivalence,
/// repeats and ranges. `second && translating` enables the SET2 class
/// restrictions.
fn parse_set(
    input: &[u8],
    ctx: &Ctx,
    second: bool,
    translating: bool,
    warnings: &mut Vec<String>,
) -> Result<SetSpec, SetErr> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut fill_at: Option<(usize, u8)> = None;
    let mut class_anchors: Vec<(usize, String)> = Vec::new();
    let mut i = 0usize;
    while i < input.len() {
        let c = input[i];
        if c == b'\\' {
            if i + 1 >= input.len() {
                // tr.c unquote() case '\0': POSIX is unclear, so warn and
                // treat the backslash as itself.
                warnings.push(tr!(
                    ctx,
                    "command.tr.warn.trailing_backslash",
                    "tr: warning: an unescaped backslash at end of string is not portable"
                ));
                bytes.push(0x5c);
                i += 1;
            } else {
                i += 1;
                let lo = escape_byte(input, &mut i, &mut *warnings, ctx);
                // tr.c build_spec_list() works on the UNQUOTED bytes, so an
                // escaped endpoint still forms a range when the '-' after it
                // is unescaped (probed: `tr '\\200-\\100' x` ->
                // "range-endpoints of '\\200-@' are in reverse collating
                // sequence order").
                if i + 1 < input.len() && input[i] == b'-' {
                    let mut j = i + 1;
                    let hi = if input[j] == b'\\' && j + 1 < input.len() {
                        j += 1;
                        escape_byte(input, &mut j, &mut *warnings, ctx)
                    } else {
                        j += 1;
                        input[i + 1]
                    };
                    if hi < lo {
                        return Err(reverse_range_err(lo, hi));
                    }
                    let mut b = lo;
                    loop {
                        bytes.push(b);
                        if b == hi {
                            break;
                        }
                        b += 1;
                    }
                    i = j;
                    continue;
                }
                bytes.push(lo);
            }
            continue;
        }
        if c == b'[' {
            // [:class:] / [=c=]
            if i + 1 < input.len() && (input[i + 1] == b':' || input[i + 1] == b'=') {
                let marker = input[i + 1];
                let close = if marker == b':' { b':' } else { b'=' };
                if let Some(end) = find_sub(input, i + 2, &[close, b']']) {
                    let name_bytes = &input[i + 2..end];
                    if marker == b':' {
                        let name = String::from_utf8_lossy(name_bytes).into_owned();
                        let cb = class_bytes(&name).ok_or_else(|| {
                            let message = tr!(
                                ctx,
                                "command.tr.error.invalid_character_class",
                                "invalid character class \u{2018}{name}\u{2019}",
                                name = name
                            );
                            SetErr::Plain(locale_quotes(ctx, &name, message))
                        })?;
                        if second && translating {
                            if name != "upper" && name != "lower" {
                                return Err(SetErr::Plain(tr!(
                                    ctx,
                                    "command.tr.error.set2_restricted_class",
                                    "when translating, the only character classes that may \
                                     appear in\nstring2 are 'upper' and 'lower'"
                                )));
                            }
                            class_anchors.push((bytes.len(), name));
                        } else {
                            class_anchors.push((bytes.len(), name));
                        }
                        bytes.extend_from_slice(&cb);
                        i = end + 2;
                        continue;
                    } else if name_bytes.len() == 1 {
                        // tr.c validate(): [=c=] in string2 while
                        // translating is a fatal (probed 9.4).
                        if second && translating {
                            return Err(SetErr::Plain(tr!(
                                ctx,
                                "command.tr.error.equiv_in_string2",
                                "[=c=] expressions may not appear in string2 when translating"
                            )));
                        }
                        bytes.push(name_bytes[0]);
                        i = end + 2;
                        continue;
                    }
                }
            }
            // [c*n] / [c1-c2]
            if let Some(end) = find_close_bracket(input, i) {
                let content = &input[i + 1..end];
                if let Some(star) = content.iter().rposition(|&b| b == b'*') {
                    let count_str = &content[star + 1..];
                    let char_part = &content[..star];
                    // the repeated char: first char of content (escape-aware)
                    let (ch, consumed) =
                        if !char_part.is_empty() && char_part[0] == b'\\' && char_part.len() > 1 {
                            let mut ci = 1usize;
                            (escape_byte(char_part, &mut ci, &mut *warnings, ctx), ci)
                        } else if !char_part.is_empty() {
                            (char_part[0], 1usize)
                        } else {
                            (0u8, 0usize)
                        };
                    if consumed == char_part.len() {
                        if !count_str.is_empty() && !valid_count(count_str) {
                            let count = String::from_utf8_lossy(count_str).into_owned();
                            let message = tr!(
                                ctx,
                                "command.tr.error.invalid_repeat_count",
                                "invalid repeat count \u{2018}{count}\u{2019} in [c*n] construct",
                                count = count
                            );
                            return Err(SetErr::Plain(locale_quotes(ctx, &count, message)));
                        }
                        match parse_repeat_count(count_str) {
                            Some(0) | None => {
                                if fill_at.is_none() {
                                    fill_at = Some((bytes.len(), ch));
                                }
                                bytes.push(ch);
                            }
                            Some(n) => {
                                for _ in 0..n {
                                    bytes.push(ch);
                                }
                            }
                        }
                        i = end + 1;
                        continue;
                    }
                }
                // bracketed range [c1-c2]
                if content.len() >= 3 && content[1] == b'-' {
                    let (lo, hi) = (content[0], content[2]);
                    if hi < lo {
                        return Err(reverse_range_err(lo, hi));
                    }
                    let mut b = lo;
                    loop {
                        bytes.push(b);
                        if b == hi {
                            break;
                        }
                        b += 1;
                    }
                    i = end + 1;
                    continue;
                }
            }
            // no construct matched: literal '['
            bytes.push(b'[');
            i += 1;
            continue;
        }
        // bare range c1-c2
        if i + 2 < input.len() && input[i + 1] == b'-' && input[i + 2] != b']' {
            let lo = c;
            let hi;
            if input[i + 2] == b'\\' && i + 3 < input.len() {
                let mut j = i + 3;
                hi = escape_byte(input, &mut j, &mut *warnings, ctx);
                i = j;
            } else {
                hi = input[i + 2];
                i += 3;
            }
            if hi < lo {
                return Err(reverse_range_err(lo, hi));
            }
            let mut b = lo;
            loop {
                bytes.push(b);
                if b == hi {
                    break;
                }
                b += 1;
            }
            continue;
        }
        bytes.push(c);
        i += 1;
    }
    Ok(SetSpec {
        bytes,
        fill_at,
        class_anchors,
    })
}

/// Validate the [:upper:]/[:lower:] pairing: every class anchor in SET2
/// needs the OPPOSITE class anchored at the same element index in SET1.
fn validate_class_alignment(set1: &SetSpec, set2: &SetSpec, ctx: &Ctx) -> Result<(), SetErr> {
    for (idx, name) in &set2.class_anchors {
        let want = if name == "upper" { "lower" } else { "upper" };
        let ok = set1
            .class_anchors
            .iter()
            .any(|(i1, n1)| i1 == idx && n1 == want);
        if !ok {
            return Err(SetErr::Plain(tr!(
                ctx,
                "command.tr.error.misaligned_case_class",
                "misaligned [:upper:] and/or [:lower:] construct"
            )));
        }
    }
    Ok(())
}

/// Apply `[c*]` fill + last-char repeat to shape SET2 to SET1's length.
fn shape_set2(set2: SetSpec, len1: usize) -> Vec<u8> {
    if let Some((marker_pos, fill_char)) = set2.fill_at {
        // [c*]: the marker char repeats to len1 between the fixed parts
        let before = set2.bytes[..marker_pos].to_vec();
        let after = set2.bytes[marker_pos + 1..].to_vec();
        let fill_len = len1.saturating_sub(before.len() + after.len());
        let mut result = before;
        result.extend(std::iter::repeat(fill_char).take(fill_len));
        result.extend(after);
        return result;
    }
    let mut bytes = set2.bytes;
    if bytes.is_empty() {
        return bytes;
    }
    let last = *bytes.last().unwrap();
    while bytes.len() < len1 {
        bytes.push(last);
    }
    bytes
}

/// Byte membership bitmap.
fn to_bitmap(bytes: &[u8]) -> [bool; 256] {
    let mut m = [false; 256];
    for &b in bytes {
        m[b as usize] = true;
    }
    m
}

// `--help` body verbatim from `env tr --help` under WSL coreutils 9.4,
// minus the shared gnuhelp::footer tail.
const TR_HELP_BODY: &str = r#"Usage: tr [OPTION]... STRING1 [STRING2]
Translate, squeeze, and/or delete characters from standard input,
writing to standard output.  STRING1 and STRING2 specify arrays of
characters ARRAY1 and ARRAY2 that control the action.

  -c, -C, --complement    use the complement of ARRAY1
  -d, --delete            delete characters in ARRAY1, do not translate
  -s, --squeeze-repeats   replace each sequence of a repeated character
                            that is listed in the last specified ARRAY,
                            with a single occurrence of that character
  -t, --truncate-set1     first truncate ARRAY1 to length of ARRAY2
      --help        display this help and exit
      --version     output version information and exit

ARRAYs are specified as strings of characters.  Most represent themselves.
Interpreted sequences are:

  \NNN            character with octal value NNN (1 to 3 octal digits)
  \\              backslash
  \a              audible BEL
  \b              backspace
  \f              form feed
  \n              new line
  \r              return
  \t              horizontal tab
  \v              vertical tab
  CHAR1-CHAR2     all characters from CHAR1 to CHAR2 in ascending order
  [CHAR*]         in ARRAY2, copies of CHAR until length of ARRAY1
  [CHAR*REPEAT]   REPEAT copies of CHAR, REPEAT octal if starting with 0
  [:alnum:]       all letters and digits
  [:alpha:]       all letters
  [:blank:]       all horizontal whitespace
  [:cntrl:]       all control characters
  [:digit:]       all digits
  [:graph:]       all printable characters, not including space
  [:lower:]       all lower case letters
  [:print:]       all printable characters, including space
  [:punct:]       all punctuation characters
  [:space:]       all horizontal or vertical whitespace
  [:upper:]       all upper case letters
  [:xdigit:]      all hexadecimal digits
  [=CHAR=]        all characters which are equivalent to CHAR

Translation occurs if -d is not given and both STRING1 and STRING2 appear.
-t is only significant when translating.  ARRAY2 is extended to length of
ARRAY1 by repeating its last character as necessary.  Excess characters
of ARRAY2 are ignored.  Character classes expand in unspecified order;
while translating, [:lower:] and [:upper:] may be used in pairs to
specify case conversion.  Squeezing occurs after translation or deletion.

"#;

pub fn tr_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("tr", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    TR_HELP_BODY,
                    gnuhelp::footer("tr", "tr invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("tr", "Jim Meyering")
                )?;
                0
            }
        });
    }

    let complement = p.has("complement") || p.has("C");
    let delete = p.has("delete");
    let squeeze = p.has("squeeze-repeats");
    let truncate = p.has("truncate-set1");

    let operands: Vec<String> = p
        .positionals
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    // operand count diagnostics (probed shapes)
    if operands.is_empty() {
        let _ = writeln!(
            io.stderr,
            "tr: {}",
            tr!(ctx, "common.error.missing_operand", "missing operand")
        );
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "tr"));
        return Ok(1);
    }
    if operands.len() == 1 && !delete && !squeeze {
        let _ = writeln!(io.stderr, "tr: {}", missing_after(ctx, &operands[0]));
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.tr.error.two_strings_translating",
                "Two strings must be given when translating."
            )
        );
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "tr"));
        return Ok(1);
    }
    if operands.len() == 1 && delete && squeeze {
        let _ = writeln!(io.stderr, "tr: {}", missing_after(ctx, &operands[0]));
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.tr.error.two_strings_delete_squeeze",
                "Two strings must be given when both deleting and squeezing repeats."
            )
        );
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "tr"));
        return Ok(1);
    }
    if delete && !squeeze && operands.len() >= 2 {
        let _ = writeln!(io.stderr, "tr: {}", extra_operand(ctx, &operands[1]));
        // GNU tr.c only prints the explanatory second line when exactly two
        // operands were supplied with -d (without -s); 3+ operands stop at
        // the standard extra-operand diagnostic.
        if operands.len() == 2 {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.tr.error.one_string_delete_only",
                    "Only one string may be given when deleting without squeezing repeats."
                )
            );
        }
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "tr"));
        return Ok(1);
    }
    if operands.len() > 2 {
        let _ = writeln!(io.stderr, "tr: {}", extra_operand(ctx, &operands[2]));
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "tr"));
        return Ok(1);
    }

    let translating = !delete && operands.len() >= 2;
    let mut warnings: Vec<String> = Vec::new();
    let set1 = parse_set(
        operands[0].as_bytes(),
        ctx,
        false,
        translating,
        &mut warnings,
    );
    // tr.c unquote() prints its warnings while parsing, so they survive a
    // later operand's failure.
    for warning in &warnings {
        let _ = writeln!(io.stderr, "{warning}");
    }
    let set1 = match set1 {
        Ok(s) => s,
        Err(SetErr::Plain(msg)) => {
            let _ = writeln!(io.stderr, "tr: {msg}");
            return Ok(1);
        }
    };

    let mut table: [u8; 256] = (0u8..=255).collect::<Vec<u8>>().try_into().unwrap();
    let mut delete_map = [false; 256];
    let mut squeeze_map = [false; 256];

    if delete {
        let mut s1 = set1.bytes.clone();
        if complement {
            let m = to_bitmap(&s1);
            s1 = (0u8..=255).filter(|b| !m[*b as usize]).collect();
        }
        for &b in &s1 {
            delete_map[b as usize] = true;
        }
        if squeeze && operands.len() >= 2 {
            let mut warnings: Vec<String> = Vec::new();
            let parsed = parse_set(operands[1].as_bytes(), ctx, true, false, &mut warnings);
            for warning in &warnings {
                let _ = writeln!(io.stderr, "{warning}");
            }
            match parsed {
                Ok(s2) => {
                    for &b in &s2.bytes {
                        squeeze_map[b as usize] = true;
                    }
                }
                Err(SetErr::Plain(msg)) => {
                    let _ = writeln!(io.stderr, "tr: {msg}");
                    return Ok(1);
                }
            }
        }
    } else if operands.len() >= 2 {
        // translate
        let mut warnings: Vec<String> = Vec::new();
        let parsed = parse_set(operands[1].as_bytes(), ctx, true, true, &mut warnings);
        for warning in &warnings {
            let _ = writeln!(io.stderr, "{warning}");
        }
        let set2 = match parsed {
            Ok(s) => s,
            Err(SetErr::Plain(msg)) => {
                let _ = writeln!(io.stderr, "tr: {msg}");
                return Ok(1);
            }
        };
        if let Err(SetErr::Plain(msg)) = validate_class_alignment(&set1, &set2, ctx) {
            let _ = writeln!(io.stderr, "tr: {msg}");
            return Ok(1);
        }
        let mut set1_bytes = set1.bytes.clone();
        let set2_raw = SetSpec {
            bytes: set2.bytes.clone(),
            fill_at: set2.fill_at,
            class_anchors: set2.class_anchors.clone(),
        };
        if truncate {
            let len2 = set2_raw.bytes.len();
            set1_bytes.truncate(len2);
        }
        // pair [:lower:]/[:upper:] anchors positionally: build the case
        // mapping for the aligned classes, then fall back to positional
        let mut case_pair_ranges: Vec<(usize, usize, bool)> = Vec::new(); // (start1, len, to_upper)
        for (idx2, name2) in &set2_raw.class_anchors {
            if let Some((idx1, name1)) = set1.class_anchors.iter().find(|(i1, _)| i1 == idx2) {
                if (name1 == "lower" && name2 == "upper") || (name1 == "upper" && name2 == "lower")
                {
                    let len = class_bytes(name1).map(|c| c.len()).unwrap_or(0);
                    case_pair_ranges.push((*idx1, len, name2 == "upper"));
                }
            }
        }
        if complement {
            // probed rule: every complement byte maps to SET2's LAST char
            let in_set1 = to_bitmap(&set1_bytes);
            let last = set2_raw.bytes.last().copied().unwrap_or(0);
            for b in 0u8..=255 {
                table[b as usize] = if in_set1[b as usize] { b } else { last };
            }
        } else {
            let set2_bytes = shape_set2(set2_raw, set1_bytes.len());
            for (i, &from) in set1_bytes.iter().enumerate() {
                let to = set2_bytes
                    .get(i)
                    .copied()
                    .unwrap_or_else(|| set2_bytes.last().copied().unwrap_or(from));
                table[from as usize] = to;
            }
            // aligned class pairs override with real case mapping
            for (start, len, to_upper) in case_pair_ranges {
                let end = start + len;
                if end <= set1_bytes.len() {
                    for i in start..end {
                        let from = set1_bytes[i];
                        let to = if to_upper {
                            from.to_ascii_uppercase()
                        } else {
                            from.to_ascii_lowercase()
                        };
                        table[from as usize] = to;
                    }
                }
            }
        }
        if squeeze {
            // squeeze set = SET2 as given (shaped to SET1 length like GNU)
            let mut warnings: Vec<String> = Vec::new();
            let parsed_sq = parse_set(operands[1].as_bytes(), ctx, true, false, &mut warnings);
            for warning in &warnings {
                let _ = writeln!(io.stderr, "{warning}");
            }
            let sq = match parsed_sq {
                Ok(s) => s.bytes,
                Err(SetErr::Plain(msg)) => {
                    let _ = writeln!(io.stderr, "tr: {msg}");
                    return Ok(1);
                }
            };
            for &b in &sq {
                squeeze_map[b as usize] = true;
            }
        }
    } else if squeeze {
        // -s alone: squeeze SET1 (no translation)
        for &b in &set1.bytes {
            squeeze_map[b as usize] = true;
        }
    }

    let mut input = [0u8; INPUT_CHUNK_SIZE];
    let mut output = Vec::with_capacity(INPUT_CHUNK_SIZE);
    let mut last = None;
    loop {
        let n = match io.stdin.read(&mut input) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                let _ = writeln!(
                    io.stderr,
                    "tr: {}",
                    tr!(ctx, "command.tr.error.read_error", "read error")
                );
                return Ok(1);
            }
        };
        if n == 0 {
            break;
        }
        if !delete && !squeeze {
            for b in &mut input[..n] {
                *b = table[*b as usize];
            }
            io.stdout.write_all(&input[..n])?;
        } else {
            // The translation table stays identity for deletion and squeeze-only.
            // Compare after translation, skipping deleted bytes without changing last.
            output.clear();
            for &b in &input[..n] {
                if delete_map[b as usize] {
                    continue;
                }
                let b = table[b as usize];
                if squeeze_map[b as usize] && last == Some(b) {
                    continue;
                }
                last = Some(b);
                output.push(b);
            }
            io.stdout.write_all(&output)?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Read, Write};
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let sc = ScratchCtx::new("tr");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = tr_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn diagnostic_quotes_follow_locale() {
        for (locale, left, right) in [
            ("C", "'", "'"),
            ("POSIX", "'", "'"),
            ("C.UTF-8", "\u{2018}", "\u{2019}"),
        ] {
            let mut sc = ScratchCtx::new("tr-quotes");
            sc.env.set("LC_ALL", locale);
            for (args, value) in [
                (&["a-z"][..], "a-z"),
                (&["[:foo:]", "x"], "foo"),
                (&["[a*b]", "X"], "b"),
                (&["-ds", "a"], "a"),
                (&["-d", "a", "b"], "b"),
                (&["a", "b", "x‘q’y"], "x‘q’y"),
            ] {
                let mut io = MemIo::new("");
                let rc = tr_cmd(&os(args), &mut io.split(), &sc.ctx()).unwrap();
                assert_eq!(rc, 1);
                assert!(io.out().is_empty());
                assert!(
                    io.err().contains(&format!("{left}{value}{right}")),
                    "{}",
                    io.err()
                );
            }
        }
    }

    #[test]
    fn squeeze_uses_last_surviving_byte_across_short_reads() {
        struct Chunks<'a> {
            data: &'a [u8],
            seed: u32,
        }
        impl Read for Chunks<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = buf.len().min(1 + (self.seed >> 24) as usize);
                self.data.read(&mut buf[..n])
            }
        }
        let sc = ScratchCtx::new("tr-chunks");
        let mut data = vec![b'a'; 65536];
        data.extend_from_slice(b"ba\0\xff\r\nbb");
        for seed in [1, 7, 42] {
            for (args, expected) in [
                (["-ds", "b", "a"], &b"a\0\xff\r\n"[..]),
                (["-s", "ab", "X"], &b"X\0\xff\r\nX"[..]),
            ] {
                let mut input = Chunks { data: &data, seed };
                let mut out = Vec::new();
                let mut err = Vec::new();
                let mut io = Io::new(&mut input, &mut out, &mut err);
                assert_eq!(tr_cmd(&os(&args), &mut io, &sc.ctx()).unwrap(), 0);
                assert_eq!(out, expected);
                assert!(err.is_empty());
            }
        }
    }

    #[test]
    fn late_read_error_preserves_the_already_streamed_prefix() {
        struct Failed;
        impl Read for Failed {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::Other.into())
            }
        }
        let sc = ScratchCtx::new("tr-read");
        let mut input = b"abc".as_slice().chain(Failed);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut io = Io::new(&mut input, &mut out, &mut err);
        assert_eq!(tr_cmd(&os(&["a-z", "A-Z"]), &mut io, &sc.ctx()).unwrap(), 1);
        assert_eq!(out, b"ABC");
        assert_eq!(err, b"tr: read error\n");
    }

    #[test]
    fn yes_head_broken_pipe_stops_reading_stdin() {
        struct CountingYes {
            consumed: usize,
            total: usize,
        }
        impl Read for CountingYes {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = (self.total - self.consumed).min(buf.len());
                for b in &mut buf[..n] {
                    *b = b'y';
                }
                self.consumed += n;
                Ok(n)
            }
        }
        struct PipeHead {
            remaining: usize,
            accepted: usize,
        }
        impl Write for PipeHead {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if self.remaining == 0 {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                let n = self.remaining.min(bytes.len());
                self.remaining -= n;
                self.accepted += n;
                Ok(n)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let sc = ScratchCtx::new("tr-broken-pipe");
        let mut input = CountingYes {
            consumed: 0,
            total: 1024 * 1024,
        };
        let mut stdout = PipeHead {
            remaining: 1024,
            accepted: 0,
        };
        let mut stderr = Vec::new();
        let mut io = Io::new(&mut input, &mut stdout, &mut stderr);
        match tr_cmd(&os(&["y", "n"]), &mut io, &sc.ctx()) {
            Err(winux_core::CmdError::Io(e)) => assert_eq!(e.kind(), io::ErrorKind::BrokenPipe),
            other => panic!("tr_cmd did not report the broken pipe: {other:?}"),
        }
        assert_eq!(stdout.accepted, 1024);
        assert!(
            input.consumed <= stdout.accepted + super::INPUT_CHUNK_SIZE,
            "tr consumed {} bytes although stdout accepted only {}",
            input.consumed,
            stdout.accepted
        );
        assert!(input.consumed < input.total);
        assert!(stderr.is_empty());
    }

    #[test]
    fn partial_write_failure_is_contained_after_input_is_consumed() {
        let sc = ScratchCtx::new("tr-write");
        let mut input = b"abccc".as_slice();
        let mut out = [0; 2];
        let mut err = Vec::new();
        let mut short = out.as_mut_slice();
        let mut io = Io::new(&mut input, &mut short, &mut err);
        let result = winux_core::run_contained(tr_cmd, &os(&["a-z", "A-Z"]), &mut io, &sc.ctx());
        assert_eq!(result.status(), winux_core::ABI_FAILURE_STATUS);
        assert_eq!(&out, b"AB");
        assert!(input.is_empty());
        assert!(err.is_empty());
    }

    #[test]
    fn gnu_help_version_surface() {
        let (r, out, err) = run(&["--help"], "");
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert!(out.starts_with("Usage: tr [OPTION]... STRING1 [STRING2]\n"));
        assert!(out.contains("  [=CHAR=]        all characters which are equivalent to CHAR"));
        assert!(out.ends_with("info '(coreutils) tr invocation'\n"));
        let (r, out, _) = run(&["--version"], "");
        assert_eq!(r, 0);
        assert!(out.starts_with("tr (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by Jim Meyering.\n"));
    }

    #[test]
    fn translate_basics() {
        assert_eq!(run(&["a-z", "A-Z"], "hello\n").1, "HELLO\n");
        assert_eq!(run(&["ab", "xy"], "abcdef\n").1, "xycdef\n");
        assert_eq!(run(&["abc", "xyzw"], "abcdef\n").1, "xyzdef\n");
        assert_eq!(run(&["a-e", "XY"], "abcdefg").1, "XYYYYfg");
        assert_eq!(run(&["ab", "ba"], "ab").1, "ba");
        assert_eq!(run(&["ac", "xy"], "abc").1, "xby");
        assert_eq!(run(&["ab", "x"], "ab").1, "xx");
        assert_eq!(run(&["a-d", "1234"], "ab\ncd").1, "12\n34");
    }

    #[test]
    fn set_grammar() {
        assert_eq!(run(&["[a-c]", "[B-D]"], "abc").1, "BCD");
        assert_eq!(run(&["[a-c]", "[x*]"], "abcde").1, "xxxde");
        assert_eq!(run(&["a", "[b*3]"], "abc").1, "bbc");
        assert_eq!(run(&["a", "[b*0]"], "abcd").1, "bbcd");
        assert_eq!(run(&["a", "[b*04]"], "abc").1, "bbc");
        assert_eq!(run(&["a[b]c", "xyz"], "abc").1, "xzz");
        assert_eq!(run(&["[ac*]", "X"], "abc").1, "XbX");
        assert_eq!(run(&["a-", "XY"], "a[b").1, "X[b");
        assert_eq!(run(&["\\t", "-"], "a\tb").1, "a-b");
        assert_eq!(run(&["\\\\", "-"], "a\\b").1, "a-b");
        assert_eq!(run(&["\\101", "Z"], "aAb").1, "aZb");
        assert_eq!(run(&["\\0", "N"], "a\0b").1, "aNb");
        assert_eq!(run(&["\\z", "X"], "z").1, "X");
        assert_eq!(run(&["[=a=]", "X"], "ab").1, "Xb");
        assert_eq!(run(&["a-c", "A-C"], "a-b").1, "A-B");
    }

    #[test]
    fn classes() {
        assert_eq!(run(&["[:lower:]", "[:upper:]"], "hello\n").1, "HELLO\n");
        assert_eq!(run(&["[:upper:]", "[:lower:]"], "HELLO").1, "hello");
        assert_eq!(run(&["[:lower:]", "[:upper:]"], "AB").1, "AB");
        assert_eq!(run(&["-d", "[:digit:]"], "a1b2").1, "ab");
        assert_eq!(run(&["[:blank:]", "_"], "a b\tc").1, "a_b_c");
        assert_eq!(run(&["[:alpha:][:digit:]", "aXY"], "abc").1, "YYY");
        assert_eq!(run(&["[:alpha:]", "[X*]"], "abc").1, "XXX");
        assert_eq!(run(&["[:cntrl:]", "@"], "abc").1, "abc");
        assert_eq!(run(&["-t", "[:lower:]", "[:upper:]"], "hello").1, "HELLO");
    }

    #[test]
    fn delete_squeeze_complement() {
        assert_eq!(run(&["-d", "l"], "hello world").1, "heo word");
        assert_eq!(run(&["-d", "a"], "aaabbb").1, "bbb");
        assert_eq!(run(&["-s", "a"], "aaabbb").1, "abbb");
        assert_eq!(run(&["-s", "ab"], "aabbcc").1, "abcc");
        assert_eq!(run(&["-dc", "a"], "abcabc").1, "aa");
        assert_eq!(run(&["-c", "a", "x"], "abc").1, "axx");
        assert_eq!(run(&["-cs", "a", "xy"], "abc").1, "ay");
        assert_eq!(run(&["-t", "abc", "xy"], "abc").1, "xyc");
        assert_eq!(run(&["-t", "a", "x"], "aaa").1, "xxx");
        assert_eq!(run(&["-s", "ab", "b"], "aaab").1, "b");
        assert_eq!(run(&["-s", "ab", "xy"], "aXbX").1, "xXyX");
        assert_eq!(run(&["-ds", "a", "b"], "ab\n").1, "b\n");
        assert_eq!(run(&["-ds", "ab", "b"], "ab\n").1, "\n");
        assert_eq!(run(&["-s", "b", "a"], "aab\n").1, "a\n");
        assert_eq!(run(&["-c", "a", "[x*]"], "abc").1, "axx");
        assert_eq!(run(&["-c", "a-b", "z"], "ab").1, "ab");
        assert_eq!(run(&["-c", "a", "xyz"], "abcde").1, "azzzz");
        assert_eq!(run(&["-c", "ab", "12"], "abc").1, "ab2");
        assert_eq!(run(&["-c", "a", "xyzw"], "ab").1, "aw");
        // probed: \r and \0 escapes map whole bytes
        assert_eq!(run(&["\\r", "R"], "a\rb").1, "aRb");
    }

    #[test]
    fn errors() {
        let (r, _, e) = run(&[], "a");
        assert_eq!(r, 1);
        assert!(e.contains("tr: missing operand"));
        assert!(e.contains("Try 'tr --help'"));
        let (r, _, e) = run(&["a"], "a");
        assert_eq!(r, 1);
        assert!(e.contains("missing operand after"));
        assert!(e.contains("Two strings must be given when translating."));
        let (r, _, e) = run(&["-ds", "a"], "a");
        assert_eq!(r, 1);
        assert!(e.contains("both deleting and squeezing"));
        let (r, _, e) = run(&["[:bogus:]", "X"], "abc");
        assert_eq!(r, 1);
        assert!(e.contains("invalid character class"));
        let (r, _, e) = run(&["[a*b]", "X"], "abc");
        assert_eq!(r, 1);
        assert!(e.contains("invalid repeat count"));
        let (r, _, e) = run(&["a-z", "[:digit:]"], "ABC");
        assert_eq!(r, 1);
        assert!(e.contains("only character classes"));
        let (r, _, e) = run(&["a-z", "[:upper:]"], "ab");
        assert_eq!(r, 1);
        assert!(e.contains("misaligned"));
        let (r, _, e) = run(&["-d", "a", "b"], "ab");
        assert_eq!(r, 1);
        assert!(e.contains("Only one string may be given when deleting"));
        let (r, out, e) = run(&["-d", "a", "b", "extra"], "ab");
        assert_eq!(r, 1);
        assert!(out.is_empty());
        assert!(e.contains("tr: extra operand \u{2018}b\u{2019}"));
        assert!(!e.contains("Only one string may be given when deleting"));
        assert!(e.contains("Try 'tr --help'"));
        for args in [
            &["a", "b", "extra"][..],
            &["-s", "a", "b", "extra"][..],
            &["-ds", "a", "b", "extra"][..],
            &["-c", "a", "b", "extra"][..],
            &["-t", "a", "b", "extra"][..],
        ] {
            let (r, out, e) = run(args, "aaa\n");
            assert_eq!(r, 1, "expected rc=1 for tr {args:?}");
            assert!(out.is_empty(), "expected no stdout for tr {args:?}");
            assert!(
                e.contains("tr: extra operand \u{2018}extra\u{2019}"),
                "unexpected stderr for tr {args:?}: {e:?}"
            );
            assert!(e.contains("Try 'tr --help'"));
        }
        // Valid 1- and 2-operand forms stay accepted.
        assert_eq!(run(&["-d", "a"], "aba").0, 0);
        assert_eq!(run(&["-s", "a"], "aaa").0, 0);
        assert_eq!(run(&["-s", "a", "b"], "aaa").0, 0);
        assert_eq!(run(&["-ds", "a", "b"], "abb").0, 0);
        assert_eq!(run(&["--bogus"], "").0, 1);
    }

    #[test]
    fn bytes_not_chars() {
        // é = c3 a9: BOTH bytes map to X (byte semantics, probed)
        let mut io = MemIo::new("aéb");
        let sc = ScratchCtx::new("tr-bytes");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["é", "X"].iter().map(Into::into).collect();
        tr_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(io.output, [0x61, 0x58, 0x58, 0x62]);
    }

    #[test]
    fn unquote_warnings_match_gnu() {
        // tr.c unquote(): a lone trailing backslash and an ambiguous
        // three-digit octal escape both warn (probed 9.4).
        let (r, out, e) = run(&["a\\", "X"], "a\\b");
        assert_eq!(r, 0);
        assert_eq!(out, "XXb");
        assert_eq!(
            e,
            "tr: warning: an unescaped backslash at end of string is not portable\n"
        );
        let (r, out, e) = run(&["\\400", "XY"], "a 0");
        assert_eq!(r, 0);
        // \400 -> the 2-byte sequence \040 (space) + '0'
        assert_eq!(out, "aXY");
        assert_eq!(
            e,
            "tr: warning: the ambiguous octal escape \\400 is being\n\
             \tinterpreted as the 2-byte sequence \\040, 0\n"
        );
        // \377 is unambiguous
        let (r, _, e) = run(&["\\377", "Y"], "\u{ff}x");
        assert_eq!(r, 0);
        assert_eq!(e, "");
    }

    #[test]
    fn equiv_class_in_string2_is_a_fatal_when_translating() {
        // tr.c validate(): "[=c=] expressions may not appear in string2
        // when translating" (probed 9.4, differential 103-tr-equiv-string2).
        let (r, out, e) = run(&["a", "[=a=]"], "aba");
        assert_eq!(r, 1);
        assert_eq!(out, "");
        assert_eq!(
            e,
            "tr: [=c=] expressions may not appear in string2 when translating\n"
        );
        // [=a=] is fine in string1
        let (r, out, _) = run(&["[=a=]", "X"], "aba");
        assert_eq!(r, 0);
        assert_eq!(out, "XbX");
    }

    #[test]
    fn reverse_range_diagnostic_matches_gnu() {
        // tr.c append_range(): endpoints print via make_printable_char
        // (printable as itself, else \NNN) inside literal quotes.
        let (r, _, e) = run(&["z-a", "x"], "a");
        assert_eq!(r, 1);
        assert_eq!(
            e,
            "tr: range-endpoints of 'z-a' are in reverse collating sequence order\n"
        );
        let (r, _, e) = run(&["a-[", "x"], "a");
        assert_eq!(r, 1);
        assert_eq!(
            e,
            "tr: range-endpoints of 'a-[' are in reverse collating sequence order\n"
        );
        let (r, _, e) = run(&["\\200-\\100", "x"], "a");
        assert_eq!(r, 1);
        assert_eq!(
            e,
            "tr: range-endpoints of '\\200-@' are in reverse collating sequence order\n"
        );
        // bracketed range spelling keeps the decoded endpoints too
        let (r, _, e) = run(&["[a-[]", "x"], "a");
        assert_eq!(r, 1);
        assert!(e.contains("range-endpoints of 'a-[' are in reverse"));
    }

    #[test]
    fn undocumented_a_flag_is_a_noop() {
        // [GNU] coreutils tr.c keeps 'A' in its getopt string for BSD
        // compatibility and ignores it (probed 9.4: `printf abc | tr -A
        // a-z A-Z` -> ABC, rc 0). The wire must not turn a GNU spelling
        // into "invalid option".
        assert_eq!(run(&["-A", "a-z", "A-Z"], "abc").0, 0);
        assert_eq!(run(&["-A", "a-z", "A-Z"], "abc").1, "ABC");
    }
}
