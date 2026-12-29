//! `hexdump` — display file contents in hexadecimal, decimal, octal, or ASCII (`#1488`).
//!
//! Ported from `src/commands/hexdump.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};

use winux_core::{tr, CmdResult, Ctx, Io};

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
    /// Literal text as raw bytes: util-linux hands the format's bytes to
    /// printf untouched, and an escape can leave a cut multibyte character
    /// behind (see `decode_format_escapes`).
    literal: Vec<u8>,
    kind: ConvKind,
    conv: char,
    /// The address conversion is `%_A` (the end-of-data address), not `%_A`'s
    /// per-block sibling `%_a`.
    end_address: bool,
    flags: String,
    color: Option<ColorSpec>,
}

#[derive(Clone)]
struct FormatUnit {
    /// util-linux keeps the repetition count in a C `int`.
    reps: i32,
    /// `*` before the byte count: repeat the unit to the end of the block
    /// (a BSD spelling the port accepts; util-linux rejects it).
    star: bool,
    /// A repetition count was written (util-linux F_SETREP).
    reps_specified: bool,
    /// util-linux keeps the byte count in a C `int`; 0 means "unspecified".
    byte_count: i32,
    items: Vec<FmtItem>,
    consumes_input: bool,
    /// The unit holds `%_A`: util-linux marks it F_IGNORE, so every block
    /// skips it together with the units after it, and prints the last such
    /// unit once, with the end address, after the final block.
    is_end: bool,
}

#[derive(Default)]
struct FormatProgram {
    strings: Vec<Vec<FormatUnit>>,
}

/// A rejected format program, in util-linux's diagnostic families
/// (hexdump-parse.c 2.39.3). The echoed bytes are kept raw because the C
/// parser truncates its buffer exactly where the error is, which can cut a
/// multibyte character.
#[derive(Debug, PartialEq, Eq)]
enum FormatError {
    /// `bad format {..}`: the whole format text is echoed.
    BadFormat(Vec<u8>),
    /// `bad conversion character %..`: the bytes after the `%`.
    BadConversion(Vec<u8>),
    /// `bad byte count for conversion character ..` ("d", "c", "_u", ...).
    BadByteCount(&'static str),
    SNeedsPrecisionOrByteCount,
    ByteCountWithMultipleConversions,
    /// The port's own `_L[...]` color-spec diagnostics (util-linux ignores
    /// a color spec it cannot read).
    BadColorName,
    BadColorValue,
}

impl FormatError {
    fn write_stderr(&self, ctx: &Ctx, stderr: &mut dyn Write) {
        const SENTINEL: &str = "\x1eRAW_BYTES\x1f";
        match self {
            FormatError::BadFormat(bytes) => {
                let tpl = tr!(
                    ctx,
                    "command.hexdump.error.bad_format",
                    "bad format {{{text}}}",
                    text = SENTINEL
                );
                let _ = stderr.write_all(b"hexdump: ");
                if let Some((prefix, suffix)) = tpl.split_once(SENTINEL) {
                    let _ = stderr.write_all(prefix.as_bytes());
                    let _ = stderr.write_all(bytes);
                    let _ = stderr.write_all(suffix.as_bytes());
                } else {
                    let _ = stderr.write_all(tpl.as_bytes());
                }
                let _ = stderr.write_all(b"\n");
            }
            FormatError::BadConversion(bytes) => {
                let tpl = tr!(
                    ctx,
                    "command.hexdump.error.bad_conversion_character",
                    "bad conversion character %{text}",
                    text = SENTINEL
                );
                let _ = stderr.write_all(b"hexdump: ");
                if let Some((prefix, suffix)) = tpl.split_once(SENTINEL) {
                    let _ = stderr.write_all(prefix.as_bytes());
                    let _ = stderr.write_all(bytes);
                    let _ = stderr.write_all(suffix.as_bytes());
                } else {
                    let _ = stderr.write_all(tpl.as_bytes());
                }
                let _ = stderr.write_all(b"\n");
            }
            _ => {
                let _ = writeln!(stderr, "hexdump: {}", self.message(ctx));
            }
        }
    }

    fn message(&self, ctx: &Ctx) -> String {
        // The English fallbacks are util-linux 2.39.3's texts.
        match self {
            FormatError::BadFormat(text) => tr!(
                ctx,
                "command.hexdump.error.bad_format",
                "bad format {{{text}}}",
                text = String::from_utf8_lossy(text)
            ),
            FormatError::BadConversion(text) => tr!(
                ctx,
                "command.hexdump.error.bad_conversion_character",
                "bad conversion character %{text}",
                text = String::from_utf8_lossy(text)
            ),
            FormatError::BadByteCount(conv) => tr!(
                ctx,
                "command.hexdump.error.bad_byte_count",
                "bad byte count for conversion character {conv}",
                conv = conv
            ),
            FormatError::SNeedsPrecisionOrByteCount => tr!(
                ctx,
                "command.hexdump.error.s_needs_precision_or_byte_count",
                "%s requires a precision or a byte count"
            ),
            FormatError::ByteCountWithMultipleConversions => tr!(
                ctx,
                "command.hexdump.error.byte_count_with_multiple_conversions",
                "byte count with multiple conversion characters"
            ),
            FormatError::BadColorName => tr!(
                ctx,
                "command.hexdump.error.bad_color_name",
                "bad color name"
            ),
            FormatError::BadColorValue => tr!(
                ctx,
                "command.hexdump.error.bad_color_value",
                "bad color value"
            ),
        }
    }
}

fn badfmt(text: &[u8]) -> FormatError {
    FormatError::BadFormat(text.to_vec())
}

fn badconv(text: &[u8]) -> FormatError {
    FormatError::BadConversion(text.to_vec())
}

/// util-linux's escape() (hexdump-parse.c 2.39.3), byte for byte, on a
/// NUL-terminated copy of the body. It rewrites in place: the seven
/// alphabetic escapes shrink to one control byte, `\\` keeps one backslash
/// and any other escaped byte is copied alone, so the backslash disappears.
/// Because the write pointer then trails the read pointer, every plain byte
/// after the first escape is left where it lies: `"a\qb"` becomes `aqq`
/// (probed 2.39.3: `-e '"a\qb" 1/1 "%02x "'` prints `aqq61 aqq62 aqq63 `).
/// A lone trailing backslash writes the terminator early, which ends the
/// text there (the C code then walks past its buffer; the printed text is
/// the same). Working on bytes is what keeps a multibyte character intact.
fn decode_format_escapes(raw: &[u8]) -> Vec<u8> {
    let mut buf = raw.to_vec();
    buf.push(0);
    let mut read = 0usize;
    let mut write = 0usize;
    // A trailing backslash steps the read pointer onto the terminator that
    // was just consumed, which is where the C walk leaves its buffer; the
    // text is complete at that point.
    while read < buf.len() && buf[read] != 0 {
        if buf[read] == b'\\' {
            read += 1;
            buf[write] = match buf[read] {
                b'a' => 0x07,
                b'b' => 0x08,
                b'f' => 0x0C,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'v' => 0x0B,
                other => other,
            };
        }
        read += 1;
        write += 1;
    }
    // The C loop closes the text at the write pointer (`*p2 = *p1`).
    buf[write] = 0;
    // A trailing backslash may have put the terminator earlier still.
    let end = buf.iter().position(|&b| b == 0).unwrap_or(write);
    buf.truncate(end);
    buf
}

fn parse_format_body(body: &[u8]) -> Result<Vec<FmtItem>, FormatError> {
    let s = decode_format_escapes(body);
    let mut items = Vec::new();
    let mut literal: Vec<u8> = Vec::new();

    fn flush_lit(literal: &mut Vec<u8>, items: &mut Vec<FmtItem>) {
        if !literal.is_empty() {
            items.push(FmtItem {
                is_conversion: false,
                literal: std::mem::take(literal),
                kind: ConvKind::Int,
                conv: '\0',
                end_address: false,
                flags: String::new(),
                color: None,
            });
        }
    }

    let mut i = 0usize;
    while i < s.len() {
        if s[i] != b'%' {
            literal.push(s[i]);
            i += 1;
            continue;
        }
        if i + 1 < s.len() && s[i + 1] == b'%' {
            // util-linux does not fold `%%` to a literal percent: the second
            // `%` is simply a bad conversion character (probed 2.39.3:
            // `-e '"%%"'` fails with `bad conversion character %%`).
            return Err(badconv(b"%"));
        }
        flush_lit(&mut literal, &mut items);
        i += 1;
        let mut spec = String::new();
        while i < s.len() && matches!(s[i], b'-' | b'+' | b' ' | b'#' | b'0' | b'\'') {
            spec.push(s[i] as char);
            i += 1;
        }
        while i < s.len() && s[i].is_ascii_digit() {
            spec.push(s[i] as char);
            i += 1;
        }
        if i < s.len() && s[i] == b'.' {
            spec.push('.');
            i += 1;
            while i < s.len() && s[i].is_ascii_digit() {
                spec.push(s[i] as char);
                i += 1;
            }
        }
        if i >= s.len() {
            // A `%` (or its width) left dangling at the end of the body is a
            // structural error: util-linux's block_size phase reports it with
            // the whole body echoed (probed 2.39.3: `-e '"abc%"'` is
            // `bad format {abc%}`).
            return Err(badfmt(&s));
        }
        // Bound both padding and precision before any formatter allocates.
        const MAX_FIELD: usize = 1 << 20;
        let (_, _, _, _, _, width, precision) = parse_printf_spec(&spec);
        if width > MAX_FIELD || precision.unwrap_or(0) > MAX_FIELD {
            return Err(badfmt(&s));
        }
        let mut kind;
        let mut conv;
        let mut end_address = false;
        if s[i] == b'_' {
            if i + 1 >= s.len() {
                return Err(badconv(b"_"));
            }
            let special = s[i + 1];
            match special {
                special @ (b'A' | b'a') => {
                    kind = ConvKind::Addr;
                    end_address = special == b'A';
                    if i + 2 >= s.len() {
                        // A bare `%_a`/`%_A` is accepted: util-linux's
                        // first_letter("") succeeds on the NUL, the address
                        // unit renders nothing, and an address-only program
                        // prints nothing at rc 0 (probed 2.39.3). The '\0'
                        // radix marks it as rendering nothing.
                        conv = '\0';
                        i += 2;
                    } else if matches!(s[i + 2], b'd' | b'o' | b'x') {
                        conv = s[i + 2] as char;
                        i += 3;
                    } else {
                        // The C parser writes its terminator two bytes past
                        // the `_`, so the message carries that one raw byte.
                        return Err(badconv(&[b'_', special, s[i + 2]]));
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
                _ => return Err(badconv(&[b'_', special])),
            }
        } else {
            kind = match s[i] {
                b'd' | b'i' | b'o' | b'u' | b'x' | b'X' => ConvKind::Int,
                b'c' => ConvKind::Char,
                b's' => ConvKind::Str,
                b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => ConvKind::Float,
                other => return Err(badconv(&[other])),
            };
            conv = s[i] as char;
            i += 1;
        }
        // An optional `_L[spec]` unit suffix colors this conversion. The
        // suffix is not printed; with color off the whole unit is dropped
        // (probed util-linux 2.39.3: `--color=never` prints plain bytes).
        let mut color = None;
        if s[i..].starts_with(b"_L[") {
            if let Some(end) = s[i..].iter().position(|&b| b == b']') {
                let spec_text = String::from_utf8_lossy(&s[i + 3..i + end]).into_owned();
                color = Some(parse_color_spec(&spec_text)?);
                i += end + 1;
            }
        }
        items.push(FmtItem {
            is_conversion: true,
            literal: Vec::new(),
            kind,
            conv,
            end_address,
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

fn parse_color_spec(text: &str) -> Result<ColorSpec, FormatError> {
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
        _ => return Err(FormatError::BadColorName),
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
            Some(parsed.ok_or(FormatError::BadColorValue)? as u8)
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
/// util-linux's next_number(): strtol into a `long` (64-bit on the oracle),
/// where ERANGE makes add_fmt report `bad format`. The parser then stores the
/// value in a C `int`, so a number that fits the `long` is truncated to 32
/// bits (probed 2.39.3: `/4294967297 "%d"` reads 1-byte ints, while
/// `/9223372036854775808 "%d"` is `bad format`). The untruncated value is
/// returned so a rule that must not see the wrap (`*` byte count, 1..8) can
/// judge it first.
fn parse_c_count(bytes: &[u8], i: &mut usize) -> Option<i64> {
    let mut value = 0i64;
    while *i < bytes.len() && bytes[*i].is_ascii_digit() {
        value = value
            .checked_mul(10)?
            .checked_add((bytes[*i] - b'0') as i64)?;
        *i += 1;
    }
    Some(value)
}

fn parse_format_string(text: &str, program: &mut FormatProgram) -> Result<(), FormatError> {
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
        let mut reps = 1i32;
        let mut star = false;
        let mut reps_specified = false;
        if bytes[i] == b'*' {
            star = true;
            reps_specified = true;
            i += 1;
            // util-linux has no `*` marker: every spelling of it is bad
            // format. The port keeps the marker where `main` (7a9bcdc6) had
            // it: `*"<fmt>"`, the quote right after the star (`*"%d "`,
            // `*"hello"`), and `*/N "<fmt>"` with a byte count N of 1..8 and
            // white space allowed around it (`*/1 "%d "`, `*/2 "%d "`,
            // `*/8 "%d "`, `*/1 "%02x "`, `*/ 1 "%d "`, `*/1  "%d "`) exit 0
            // on `main` and here (util-linux 2.39.3: `bad format` on each).
            // Behind a star nothing else is accepted: a count read right
            // after it (`*1 "%d "`; rc 1 on `main` too), a slash without a
            // byte count of 1..8 (`*/ "%d"`, `*/0 "%d"`, `*/9 "%02x "`,
            // `*/16 "%s"`; rc 1 on `main` as well; the value is judged as
            // written, before the C-int truncation, so `*/4294967297 "%d"`
            // is bad format too), and the forms only a plain unit accepts,
            // as on util-linux (`/ "%d"`, `/16 "%s"`).
            if i < bytes.len() && bytes[i].is_ascii_digit() {
                return Err(badfmt(bytes));
            }
        } else if bytes[i].is_ascii_digit() {
            reps = parse_c_count(bytes, &mut i).ok_or_else(|| badfmt(bytes))? as i32;
            reps_specified = true;
            // The repetition count must be followed by white space or the
            // byte-count slash, and exactly that one separator is consumed
            // (hexdump-parse.c: `3"%d"` is bad format, `3 1 "%d"` means
            // repeat 3 with byte count 1 — probed 2.39.3).
            if i >= bytes.len() || !(bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
                return Err(badfmt(bytes));
            }
            i += 1;
            skip_ws(&mut i);
        }
        // The byte-count slash. Behind a `*` it must carry a byte count, as
        // on `main` (`*/ "fmt"` exited 1 there); without one it is valid on a
        // plain unit only, as on util-linux 2.39.3.
        let mut star_slash = false;
        if i < bytes.len() && bytes[i] == b'/' {
            i += 1;
            skip_ws(&mut i);
            star_slash = star;
            if star_slash && (i >= bytes.len() || !bytes[i].is_ascii_digit()) {
                return Err(badfmt(bytes));
            }
        }
        // Optional byte count. A count of 0 (also spelled `/0`) means
        // "unspecified" and falls back to each conversion's default size,
        // exactly like util-linux's zero tfu->bcnt (probed 2.39.3: `/0 "%d"`
        // on abc prints the default 4-byte int). Behind a `*` the count is
        // the 1..8 that `main` accepted (`*/0 "%d"`, `*/9 "%02x "` and
        // `*/16 "%s"` exited 1 there too); anything else is bad format
        // there, with util-linux's text, judged on the value as written so a
        // 2^32 wrap cannot turn into a retained count.
        let mut byte_count = 0i32;
        if i < bytes.len() && bytes[i].is_ascii_digit() {
            let raw_count = parse_c_count(bytes, &mut i).ok_or_else(|| badfmt(bytes))?;
            // The byte count must be followed by white space (`/3"%d"` is
            // bad format, probed 2.39.3).
            if i >= bytes.len() || !bytes[i].is_ascii_whitespace() {
                return Err(badfmt(bytes));
            }
            i += 1;
            skip_ws(&mut i);
            if star_slash && !(1..=8).contains(&raw_count) {
                return Err(badfmt(bytes));
            }
            byte_count = raw_count as i32;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            return Err(badfmt(bytes));
        }
        i += 1;
        let body_start = i;
        // The C scanner ends the body at the next quote without honoring
        // backslash escapes (escape() runs on the slice afterwards), and a
        // missing closer is a structural badfmt error.
        loop {
            if i >= bytes.len() {
                return Err(badfmt(bytes));
            }
            if bytes[i] == b'"' {
                break;
            }
            i += 1;
        }
        let items = parse_format_body(&bytes[body_start..i])?;
        i += 1;
        // Per-conversion byte-count rules from rewrite_rules(): a byte count
        // outside a conversion's legal set is badcnt(<conversion text>), a
        // bare `%s` needs a precision or the byte count, and a byte count
        // with more than one conversion in the unit is rejected. Address
        // units take any byte count and do not participate in the count.
        let mut consuming = 0usize;
        let mut consumes_input = false;
        let mut is_end = false;
        for item in &items {
            if !item.is_conversion {
                continue;
            }
            if item.kind == ConvKind::Addr {
                is_end |= item.end_address;
                continue;
            }
            consumes_input = true;
            consuming += 1;
            match item.kind {
                ConvKind::Int if !matches!(byte_count, 0 | 1 | 2 | 4 | 8) => {
                    return Err(FormatError::BadByteCount(conv_text(item.conv)));
                }
                ConvKind::Float if !matches!(byte_count, 0 | 4 | 8) => {
                    return Err(FormatError::BadByteCount(conv_text(item.conv)));
                }
                ConvKind::Char if !matches!(byte_count, 0 | 1) => {
                    return Err(FormatError::BadByteCount("c"));
                }
                ConvKind::Escaped if !matches!(byte_count, 0 | 1) => {
                    return Err(FormatError::BadByteCount("_c"));
                }
                ConvKind::Name if !matches!(byte_count, 0 | 1) => {
                    return Err(FormatError::BadByteCount("_u"));
                }
                ConvKind::PrintOrDot if !matches!(byte_count, 0 | 1) => {
                    return Err(FormatError::BadByteCount("_p"));
                }
                ConvKind::Str if byte_count == 0 && !has_precision(&item.flags) => {
                    return Err(FormatError::SNeedsPrecisionOrByteCount);
                }
                _ => {}
            }
            if byte_count != 0 && consuming > 1 {
                return Err(FormatError::ByteCountWithMultipleConversions);
            }
        }
        units.push(FormatUnit {
            reps,
            star,
            reps_specified,
            byte_count,
            items,
            consumes_input,
            is_end,
        });
        skip_ws(&mut i);
    }
    if !units.is_empty() {
        program.strings.push(units);
    }
    Ok(())
}

fn conv_text(conv: char) -> &'static str {
    match conv {
        'd' => "d",
        'i' => "i",
        'o' => "o",
        'u' => "u",
        'x' => "x",
        'X' => "X",
        'e' => "e",
        'E' => "E",
        'f' => "f",
        'F' => "F",
        'g' => "g",
        _ => "G",
    }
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

/// Bytes one conversion consumes per repetition: the unit's byte count when
/// it has one, else the conversion's default size from rewrite_rules() (4
/// for integers, 8 for floats, the precision for `%s`, 1 for the character
/// families).
fn unit_byte_count(unit: &FormatUnit, item: &FmtItem) -> usize {
    if unit.byte_count != 0 {
        return unit.byte_count.max(0) as usize;
    }
    match item.kind {
        ConvKind::Str => parse_printf_spec(&item.flags).6.unwrap_or(0),
        ConvKind::Float => 8,
        ConvKind::Char | ConvKind::PrintOrDot | ConvKind::Escaped | ConvKind::Name => 1,
        _ => 4,
    }
}

/// util-linux block_size() for one format string, in C `int` arithmetic: a
/// unit with a byte count contributes `byte count * reps` whatever its
/// conversions (an address unit too), one without contributes the sum of its
/// conversions' default sizes times its reps. A `*` unit has no count.
fn effective_unit_byte_count(unit: &FormatUnit) -> i32 {
    if unit.byte_count != 0 {
        unit.byte_count
    } else {
        let mut bcnt = 0i32;
        for item in &unit.items {
            if item.is_conversion && item.kind != ConvKind::Addr {
                bcnt = bcnt.wrapping_add(unit_byte_count(unit, item).min(i32::MAX as usize) as i32);
            }
        }
        bcnt
    }
}

fn fs_block_size(units: &[FormatUnit]) -> i32 {
    let mut cursize = 0i32;
    for unit in units {
        let reps = if unit.star { 0 } else { unit.reps };
        let per_rep = effective_unit_byte_count(unit);
        cursize = cursize.wrapping_add(per_rep.wrapping_mul(reps));
    }
    cursize
}

fn format_address(item: &FmtItem, address: u64) -> String {
    if item.conv == 'd' {
        format_int_like(&item.flags, 'd', address, Some(address as i64))
    } else {
        format_int_like(&item.flags, item.conv, address, None)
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
        width = width
            .saturating_mul(10)
            .saturating_add((bytes[i] - b'0') as usize);
        i += 1;
    }
    let mut prec = None;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let mut p = 0usize;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            p = p
                .saturating_mul(10)
                .saturating_add((bytes[i] - b'0') as usize);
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
    out: &mut Vec<u8>,
) -> bool {
    let mut local = *cursor;
    let mut rendered: Vec<u8> = Vec::new();
    let mut first_consume = true;
    for item in &unit.items {
        if !item.is_conversion {
            rendered.extend_from_slice(&item.literal);
            continue;
        }
        if item.kind == ConvKind::Addr {
            // The accepted bare `%_a`/`%_A` quirk: the address unit renders
            // nothing (probed util-linux 2.39.3).
            if item.conv != '\0' {
                rendered.extend_from_slice(
                    format_address(item, (base_offset + local) as u64).as_bytes(),
                );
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
                // Precision limits display, not the bytes consumed by an explicit count.
                let shown = parse_printf_spec(&item.flags).6.unwrap_or(avail).min(avail);
                for k in 0..shown {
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
                rendered.extend_from_slice(b"\x1b[");
                rendered.extend_from_slice(spec.sgr.as_bytes());
                rendered.push(b'm');
                rendered.extend_from_slice(cell.as_bytes());
                rendered.extend_from_slice(b"\x1b[0m");
            } else {
                rendered.extend_from_slice(cell.as_bytes());
            }
        } else {
            rendered.extend_from_slice(cell.as_bytes());
        }
        local += avail;
    }
    *cursor = local;
    out.extend_from_slice(&rendered);
    true
}

fn render_string(
    units: &[FormatUnit],
    block: &[u8],
    block_offset: usize,
    block_size: usize,
    color: bool,
    out: &mut Vec<u8>,
) {
    let mut cursor = 0usize;
    let total_units = units.len();
    let fs_size = fs_block_size(units);
    for (unit_index, unit) in units.iter().enumerate() {
        // F_IGNORE: a `%_A` unit waits for the end of the data, and so does
        // everything this format string lists after it.
        if unit.is_end {
            break;
        }
        let is_last = unit_index + 1 == total_units;
        if unit.star {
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
        // util-linux repeats the last unit of a format string only when it has
        // a positive effective byte count, has no written count, and the string's
        // own block is shorter than the block size (rewrite_rules), adding only
        // whole repetitions: (block_size - cursize) / per_rep.
        let base_reps = unit.reps.max(0) as usize;
        let per_rep = effective_unit_byte_count(unit);
        // A wrapped negative size cannot describe a padding deficit.
        let extra_reps = if is_last
            && !unit.reps_specified
            && per_rep > 0
            && fs_size >= 0
            && fs_size < block_size as i32
        {
            (block_size - fs_size as usize) / per_rep as usize
        } else {
            0
        };
        // A negative count would make util-linux loop past its data (it
        // crashes there); nothing is printed for such a unit instead.
        let reps = base_reps.saturating_add(extra_reps);
        let mut rep = 0usize;
        let mut rep_width = 0usize;
        let unit_start = out.len();
        // A counted address or literal can print more than once at the
        // same offset. Only the unbounded star loop needs a cursor check.
        while rep < reps {
            if !apply_unit(unit, block, block_offset, &mut cursor, color, out) {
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
        if reps > 1 && rep >= 1 && out.last() == Some(&b' ') {
            out.pop();
        }
        if reps > 1 && rep < reps && rep >= 1 {
            for _ in rep..reps {
                out.extend(std::iter::repeat_n(b' ', rep_width));
            }
        }
    }
}

/// The unit printed after the last block: the last `%_A` unit of the program
/// (util-linux's `endfu`, which every later `%_A` overwrites).
fn end_unit(program: &FormatProgram) -> Option<&FormatUnit> {
    program
        .strings
        .iter()
        .flat_map(|fs| fs.iter())
        .rfind(|u| u.is_end)
}

/// util-linux's end-of-data block: the `%_A` unit prints its address
/// conversions with the end address, the text that leads up to one, and the
/// text after the last conversion. Text that leads up to any other
/// conversion belongs to that conversion's print unit and is not printed,
/// like the conversion itself, and nothing at all is printed at address 0.
fn print_end_unit(unit: &FormatUnit, eaddress: u64, color: bool, io: &mut Io) {
    if eaddress == 0 {
        return;
    }
    let mut rendered: Vec<u8> = Vec::new();
    for (index, item) in unit.items.iter().enumerate() {
        if !item.is_conversion {
            let feeds_data_conversion = unit
                .items
                .get(index + 1)
                .is_some_and(|next| next.is_conversion && next.kind != ConvKind::Addr);
            if !feeds_data_conversion {
                rendered.extend_from_slice(&item.literal);
            }
        } else if item.kind == ConvKind::Addr && item.conv != '\0' {
            let text = format_address(item, eaddress);
            let colorize = color
                && item
                    .color
                    .as_ref()
                    .is_some_and(|spec| spec.value.is_none_or(|want| u64::from(want) == eaddress));
            if colorize {
                let spec = item.color.as_ref().unwrap();
                rendered.extend_from_slice(b"\x1b[");
                rendered.extend_from_slice(spec.sgr.as_bytes());
                rendered.push(b'm');
                rendered.extend_from_slice(text.as_bytes());
                rendered.extend_from_slice(b"\x1b[0m");
            } else {
                rendered.extend_from_slice(text.as_bytes());
            }
        }
    }
    let _ = io.stdout.write_all(&rendered);
}

fn print_formats(
    data: &[u8],
    base_offset: usize,
    program: &FormatProgram,
    no_squeeze: bool,
    color: bool,
    io: &mut Io,
) {
    let mut block_size = 0i32;
    let mut star = false;
    for fs in &program.strings {
        star |= fs.iter().any(|u| u.star);
        block_size = block_size.max(fs_block_size(fs));
    }
    let end = end_unit(program);
    if block_size <= 0 && !star {
        // util-linux's get() returns no block for a zero block size, so the
        // address never moves past the skip offset.
        if let Some(unit) = end {
            print_end_unit(unit, base_offset as u64, color, io);
        }
        return;
    }
    let block_size = if star || block_size <= 0 {
        data.len()
    } else {
        block_size as usize
    };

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
        let mut rendered: Vec<u8> = Vec::new();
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
        let _ = io.stdout.write_all(&rendered);
        if block_len == block_size {
            previous_block.clear();
            previous_block.extend_from_slice(block);
            have_previous = true;
        }
        star_printed = false;
        cursor += block_len;
    }
    if let Some(unit) = end {
        // eaddress: the address after the last byte (the last partial block
        // sets it; an exact multiple leaves the address there already).
        print_end_unit(unit, (base_offset + data.len()) as u64, color, io);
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
            // getline() keeps the line terminator, and util-linux echoes the
            // line as read in `bad format {..}` (probed 2.39.3: a `-f` line
            // `%q` is reported as "bad format {%q\n}").
            for line in content.split_inclusive('\n') {
                let trimmed = line.trim_start_matches([' ', '\t', '\r', '\x0C', '\x0B']);
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Err(e) = parse_format_string(trimmed, &mut program) {
                    e.write_stderr(ctx, &mut io.stderr);
                    return Ok(1);
                }
            }
        } else if ev.key == "format" {
            has_formats = true;
            let val = ev.value.as_deref().unwrap_or("");
            if let Err(e) = parse_format_string(val, &mut program) {
                // The parse errors carry util-linux's diagnostic text
                // ("bad conversion character %q", "bad format {..}", ...).
                e.write_stderr(ctx, &mut io.stderr);
                return Ok(1);
            }
        }
    }

    // The block size of the whole program, and whether it reads a block at
    // all. util-linux's get() reads no block for a zero block size, so a
    // program without a data unit prints nothing (probed 2.39.3: `-e "hello"`
    // exits 0 silently) — but it still opens every operand first, and a
    // missing one is reported with exit status 1 (`-e '"hello"' nosuch`).
    // A `*` unit matters only when it consumes data; a `%_A` unit prints
    // once after the data without reading a block.
    let mut format_block_size = 0i32;
    let mut format_star = false;
    let mut format_reads_data = false;
    if has_formats {
        for fs in &program.strings {
            format_star |= fs.iter().any(|u| u.star && u.consumes_input);
            format_block_size = format_block_size.max(fs_block_size(fs));
        }
        format_reads_data = format_block_size > 0 || format_star;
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
    // `-n 0` caps at skip and dumps nothing. A format program that reads no
    // block never gets one either: only the skip is read then, to learn
    // where the end address of a `%_A` unit lies.
    let read_cap = if has_formats && !format_reads_data {
        Some(skip)
    } else if length_given {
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
        // Bare -L/--color and the default follow stdout, just like --color=auto.
        let color_on = match color_mode.as_deref() {
            Some("always") => true,
            Some("never") => false,
            _ => ctx.host.stdio().is_tty(1),
        };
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
    fn end_address_and_format_diagnostics() {
        let sc = ScratchCtx::new("hexdump-end");
        let mut io = MemIo::new("abc");
        let args = ["-e", r#"1/1 "%02x ""#, "-e", r#""%07_Ax""#].map(OsString::from);
        assert_eq!(hexdump_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(io.out(), "61 62 63 0000003");
        for (format, message) in [
            (r#""%q""#, "bad conversion character %q"),
            (r#"1/3 "%d""#, "bad byte count for conversion character d"),
            ("bad", "bad format {bad}"),
        ] {
            let mut io = MemIo::new("abc");
            let args = ["-e", format].map(OsString::from);
            assert_eq!(hexdump_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 1);
            assert_eq!(io.err(), format!("hexdump: {message}\n"));
        }
    }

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
    fn color_tracks_stdout_unless_forced() {
        let sc = ScratchCtx::new("hexdump-color");
        let base = sc.ctx();
        for tty in [false, true] {
            let mut host = winux_core::host::MapHost::default();
            host.stdio.tty = [!tty, tty, !tty];
            let ctx = Ctx::with_host(base.cwd.clone(), base.env, &host);
            for (option, enabled) in [
                ("", tty),
                ("-L", tty),
                ("--color", tty),
                ("--color=auto", tty),
                ("--color=always", true),
                ("--color=never", false),
            ] {
                let args: Vec<_> = [option, "-e", r#"1/1 "%02x_L[red]""#]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .map(OsString::from)
                    .collect();
                let mut io = MemIo::new("a");
                assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
                let expected = if enabled { "\x1b[31m61\x1b[0m" } else { "61" };
                assert_eq!(io.out(), expected, "{option} stdout tty={tty}");
            }
        }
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

    /// Runs hexdump with `args` on the stdin bytes `input` and returns
    /// (rc, stdout bytes, stderr bytes).
    fn run_bytes(args: &[&str], input: &[u8]) -> (u32, Vec<u8>, Vec<u8>) {
        let sc = ScratchCtx::new("hexdump-run");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut mem = MemIo {
            input: std::io::Cursor::new(input.to_vec()),
            output: Vec::new(),
            errout: Vec::new(),
        };
        let rc = hexdump_cmd(&owned, &mut mem.split(), &ctx).unwrap();
        (rc, mem.output, mem.errout)
    }

    /// stdout bytes of `-e fmt` on stdin `abc` (rc must be 0, stderr empty).
    fn stdout_of(fmt: &str) -> Vec<u8> {
        let (rc, out, err) = run_bytes(&["-e", fmt], b"abc");
        let err = String::from_utf8_lossy(&err).into_owned();
        assert_eq!(rc, 0, "format {fmt:?}: {err}");
        assert!(err.is_empty(), "format {fmt:?}: {err}");
        out
    }

    #[test]
    fn multibyte_bytes_around_escapes_are_byte_safe() {
        // util-linux 2.39.3 walks bytes: `-e '"a\éb"'` drops the backslash
        // and copies the first byte of `é`, leaving the second one where it
        // lies (rc 0, no consuming unit, no output). The port used to slice
        // the body as a `str` and panicked at the cut boundary.
        let (rc, out, err) = run_bytes(&["-e", "\"a\\éb\""], b"abc");
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            (0, b"".as_slice(), b"".as_slice())
        );
        // `"\é" 1/1 "%02x "` prints the stale second byte C3 before each int.
        assert_eq!(
            stdout_of("\"\\é\" 1/1 \"%02x \""),
            b"\xc3\xc361 \xc3\xc362 \xc3\xc363 "
        );
        // `"a\é" 1/1 "%02x"`: a, the lone C3, the stale C3; the A9 is
        // where the terminator lands.
        assert_eq!(
            stdout_of("\"a\\é\" 1/1 \"%02x\""),
            b"a\xc3\xc361a\xc3\xc362a\xc3\xc363"
        );
        // Plain multibyte text passes through untouched.
        assert_eq!(stdout_of("\"é\" 1/1 \"%02x \""), "é61 é62 é63 ".as_bytes());
        assert_eq!(
            stdout_of("1/1 \"%02x \" \"é\\n\""),
            "61 é\n62 é\n63 é\n".as_bytes()
        );
        assert_eq!(
            stdout_of("\"中文\" 1/1 \"%02x \""),
            "中文61 中文62 中文63 ".as_bytes()
        );
        // A multibyte character where a conversion character belongs is
        // rejected like any other (util-linux reports the byte it stops at).
        for fmt in ["\"%_é\"", "\"%é\""] {
            let (rc, out, err) = run_bytes(&["-e", fmt], b"abc");
            assert_eq!((rc, out.as_slice()), (1, b"".as_slice()), "format {fmt:?}");
            let err = String::from_utf8_lossy(&err);
            assert!(
                err.starts_with("hexdump: bad conversion character %"),
                "{err}"
            );
        }
    }

    #[test]
    fn escape_decoding_is_util_linux_in_place_rewrite() {
        // escape() rewrites in place, so the bytes after the first collapsed
        // escape stay where they were: `"a\qb"` is the text `aqq` (probed
        // 2.39.3: `-e '"a\qb" 1/1 "%02x "'` prints `aqq61 aqq62 aqq63 `).
        assert_eq!(stdout_of(r#""a\qb" 1/1 "%02x ""#), b"aqq61 aqq62 aqq63 ");
        // Digits are not escape introducers: `\0\1x\n` leaves `01`, a stale
        // backslash and the newline.
        assert_eq!(
            stdout_of(r#""\0\1x\n" 1/1 "%02x""#),
            b"01\\\n6101\\\n6201\\\n63"
        );
        // `\\` keeps one backslash.
        assert_eq!(stdout_of(r#""x\\" 1/1 "%02x""#), b"x\\61x\\62x\\63");
        // A lone trailing backslash ends the text there.
        assert_eq!(stdout_of(r#""a\" 1/1 "%02x""#), b"a61a62a63");
        assert_eq!(stdout_of(r#""\" 1/1 "%02x""#), b"616263");
        // The quote scan ignores backslashes: `\"` closes the body.
        let (rc, out, err) = run_bytes(&["-e", r#""a\"b" 1/1 "%02x""#], b"abc");
        assert_eq!((rc, out.as_slice()), (1, b"".as_slice()));
        assert_eq!(
            String::from_utf8_lossy(&err),
            "hexdump: bad format {\"a\\\"b\" 1/1 \"%02x\"}\n"
        );
    }

    #[test]
    fn excessive_fields_and_wrapped_auto_repeat_are_bounded() {
        for fmt in [
            r#""%99999999999999999999d""#,
            r#""%.99999999999999999999d""#,
        ] {
            assert!(fmt_err(fmt).contains("bad format"));
        }
        let (rc, out, err) = run_bytes(
            &["-e", r#"/2147483648 "%s" /1 "%x""#, "-e", r#"2/1 "%x""#],
            b"ab",
        );
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert!(out.ends_with(b"6162") && out.len() <= 8);
    }

    #[test]
    fn count_overflow_is_bad_format_not_a_panic() {
        // next_number() is strtol: a value past the 64-bit long range makes
        // add_fmt report `bad format` with the whole program echoed.
        for fmt in [
            r#"2/9223372036854775808 "%s""#,
            r#"9223372036854775808 "%d""#,
            r#"99999999999999999999999 "%d""#,
            r#"/9223372036854775808 "%s""#,
            r#"/18446744073709551616 "%d""#,
        ] {
            assert_eq!(
                fmt_err(fmt),
                format!("hexdump: bad format {{{fmt}}}\n"),
                "format {fmt:?}"
            );
        }
        // A value that fits the long is stored in a C int, i.e. truncated to
        // 32 bits (probed 2.39.3).
        assert_eq!(stdout_of(r#"/4294967297 "%d""#), b"979899");
        assert_eq!(
            fmt_err(r#"/2147483649 "%d""#),
            "hexdump: bad byte count for conversion character d\n"
        );
        // 0x80000000 and 0x7fffffffffffffff both wrap to a negative count:
        // util-linux prints nothing and exits 0.
        for fmt in [
            r#"2147483648/1 "%d""#,
            r#"9223372036854775807/1 "%d""#,
            r#"/9223372036854775807 "%s""#,
        ] {
            let (rc, out, err) = run_bytes(&["-e", fmt], b"abc");
            assert_eq!(
                (rc, out.as_slice(), err.as_slice()),
                (0, b"".as_slice(), b"".as_slice()),
                "format {fmt:?}"
            );
        }
    }

    #[test]
    fn upper_a_is_the_end_of_data_address() {
        // util-linux marks the `%_A` unit F_IGNORE and prints it once, with
        // the end address, after the last block; the units after it in the
        // same format string are never printed, and a format string whose
        // last unit is the `%_A` one does not repeat its data unit
        // (probed 2.39.3; issue #1988 item 2).
        assert_eq!(stdout_of("1/1 \"%02x \" \"%_Ax\\n\""), b"61 62 63 3\n");
        assert_eq!(stdout_of("1/1 \"%02x\\n\" \"%_Ax\\n\""), b"61\n62\n63\n3\n");
        assert_eq!(stdout_of("3/1 \"%02x \" \"%_Ax\\n\""), b"61 62 633\n");
        assert_eq!(stdout_of("\"%07_Ax\\n\" 1/1 \"%02x \""), b"0000003\n");
        assert_eq!(stdout_of("\"%_Ad\\n\" 1/1 \"%d\""), b"3\n");
        assert_eq!(stdout_of("1/1 \"%02x \" \"%_A\""), b"61 62 63 ");
        // A bare `%_A` is accepted only at the very end of its body.
        assert_eq!(
            fmt_err("1/1 \"%02x \" \"%_A\\n\""),
            "hexdump: bad conversion character %_A\n\n"
        );
        // Text that leads up to a data conversion is that conversion's and
        // is not printed at the end; the trailing text is.
        assert_eq!(stdout_of("1/1 \"%02x \" \"%_Ax %d\\n\""), b"61 3\n");
        assert_eq!(
            stdout_of("1/1 \"%02x \" \"%_Ax\\n\" \"zz\""),
            b"61 62 63 3\n"
        );
        // The last `%_A` unit of the program is the one printed.
        let (rc, out, err) = run_bytes(
            &[
                "-e",
                "\"%_Ax\\n\"",
                "-e",
                "1/1 \"%02x \"",
                "-e",
                "\"%_Ax\\n\"",
            ],
            b"abc",
        );
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            (0, b"61 62 63 3\n".as_slice(), b"".as_slice())
        );
        // An address conversion colors like any other when color is on.
        let (rc, out, _) = run_bytes(
            &["--color=always", "-e", "1/1 \"%02x \" \"%_Ax_L[red]\\n\""],
            b"abc",
        );
        assert_eq!(
            (rc, out.as_slice()),
            (0, b"61 62 63 \x1b[31m3\x1b[0m\n".as_slice())
        );
        let (rc, out, _) = run_bytes(
            &["--color=never", "-e", "1/1 \"%02x \" \"%_Ax_L[red]\\n\""],
            b"abc",
        );
        assert_eq!((rc, out.as_slice()), (0, b"61 62 63 3\n".as_slice()));

        // The end address follows -s and -n, and nothing prints at address 0.
        let sc = ScratchCtx::new("hexdump-endaddr");
        let ctx = sc.ctx();
        std::fs::write(sc.path("a3"), b"abc").unwrap();
        std::fs::write(sc.path("empty"), b"").unwrap();
        let run = |args: &[&str], file: &str| {
            let mut argv: Vec<OsString> = args.iter().map(OsString::from).collect();
            argv.push(sc.path(file).into_os_string());
            let mut io = MemIo::new("");
            let rc = hexdump_cmd(&argv, &mut io.split(), &ctx).unwrap();
            (rc, io.out())
        };
        assert_eq!(
            run(&["-s", "1", "-e", "1/1 \"%02x \" \"%_Ax\\n\""], "a3"),
            (0, "62 63 3\n".to_string())
        );
        assert_eq!(
            run(&["-s", "3", "-e", "\"%_Ax\\n\""], "a3"),
            (0, "3\n".to_string())
        );
        assert_eq!(
            run(&["-s", "100", "-e", "\"%_Ax\\n\""], "a3"),
            (0, "3\n".to_string())
        );
        assert_eq!(
            run(&["-n", "2", "-e", "1/1 \"%02x \" \"%_Ax\\n\""], "a3"),
            (0, "61 62 2\n".to_string())
        );
        // A zero block size reads no block, so the address never leaves 0.
        assert_eq!(run(&["-e", "\"%_Ax\\n\""], "empty"), (0, String::new()));
        assert_eq!(run(&["-e", "\"%_Ax\\n\""], "a3"), (0, String::new()));
    }

    #[test]
    fn byte_count_of_an_address_unit_sets_the_block_size() {
        // block_size() counts a written byte count whatever the conversions
        // are, so `/N "%_a.."` walks N-byte blocks (probed 2.39.3).
        assert_eq!(stdout_of("/1 \"%_ad\\n\""), b"0\n1\n2\n");
        assert_eq!(stdout_of("/2 \"%_ad\""), b"02");
        assert_eq!(stdout_of("1/1 \"%_ax \" \"%_Ax\\n\""), b"0 1 2 3\n");
        // Without a byte count an address-only program reads no block.
        assert_eq!(stdout_of("\"%_ad\""), b"");
    }

    #[test]
    fn s_precision_and_float_default_are_byte_counts() {
        // A `%s` precision is its byte count when the unit has none
        // (rewrite_rules USEPREC), and a float conversion reads 8 bytes by
        // default (probed 2.39.3).
        assert_eq!(stdout_of("\"%.2s \""), b"ab c ");
        assert_eq!(stdout_of("\"%.0s\""), b"");
        assert_eq!(stdout_of("/ \"%e\""), b"3.217973e-317");
    }

    #[test]
    fn string_precision_preserves_explicit_byte_consumption() {
        let data = b"abcdefghijklmnopQRSTUVWXabcdefgh";
        for (fmt, input, expected) in [
            (r#"/16 "%.2s""#, &data[..16], "ab"),
            (r#"/16 "%.2s""#, &data[..], "abQR"),
            (r#"/16 "%.2s" /1 "%02x""#, &data[..17], "ab51"),
            (r#"/16 "%5.2s""#, &data[..16], "   ab"),
            (r#"/16 "%-5.2s""#, &data[..16], "ab   "),
            (r#"/16 "%.0s""#, &data[..16], ""),
            (r#"/16 "%.2s""#, &data[..17], "abQ"),
            (r#"/16 "%.2s""#, &b"a\0cdefghijklmnop"[..], "a"),
            (r#"/16 "%s""#, &data[..16], "abcdefghijklmnop"),
        ] {
            let (rc, out, err) = run_bytes(&["-e", fmt], input);
            assert_eq!(rc, 0, "{fmt}");
            assert!(err.is_empty(), "{fmt}: {err:?}");
            assert_eq!(out, expected.as_bytes(), "{fmt}");
        }
    }

    #[test]
    fn format_file_reports_bad_format_with_the_line_terminator() {
        // getline() keeps the line terminator and util-linux echoes the
        // line as read (probed 2.39.3).
        let sc = ScratchCtx::new("hexdump-fmt-file");
        let ctx = sc.ctx();
        let run = |line: &[u8]| {
            std::fs::write(sc.path("fmt"), line).unwrap();
            let args = vec![OsString::from("-f"), sc.path("fmt").into_os_string()];
            let mut io = MemIo::new("abc");
            let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
            (rc, io.err())
        };
        assert_eq!(
            run(b"%q\n"),
            (1, "hexdump: bad format {%q\n}\n".to_string())
        );
        assert_eq!(run(b"  %q\n"), run(b"%q\n"));
        assert_eq!(
            run(b"2/9223372036854775808 \"%s\"\n"),
            (
                1,
                "hexdump: bad format {2/9223372036854775808 \"%s\"\n}\n".to_string()
            )
        );
        assert_eq!(
            run(b"/3 \"%d\"\n"),
            (
                1,
                "hexdump: bad byte count for conversion character d\n".to_string()
            )
        );
    }

    #[test]
    fn zero_block_program_reports_its_operands() {
        // util-linux opens every operand before its first block, also for a
        // program that reads no block: `-e '"hello"' nosuch` exits 1 with the
        // operand error and `all input file arguments failed`, and a bad -n
        // or -s is still reported (probed 2.39.3). Only -n 0 opens nothing.
        let sc = ScratchCtx::new("hexdump-zero-block");
        let ctx = sc.ctx();
        std::fs::write(sc.path("a3"), b"abc").unwrap();
        let a3 = sc.path("a3").into_os_string();
        let missing = sc.path("nosuch").into_os_string();
        let missing_text = missing.to_string_lossy().into_owned();
        let run = |args: &[OsString]| {
            let mut io = MemIo::new("abc");
            let rc = hexdump_cmd(args, &mut io.split(), &ctx).unwrap();
            (rc, io.out(), io.err())
        };
        let with = |operands: &[OsString]| -> Vec<OsString> {
            let mut args = vec![OsString::from("-e"), OsString::from("\"hello\"")];
            args.extend_from_slice(operands);
            args
        };
        assert_eq!(
            run(&with(&[missing.clone()])),
            (
                1,
                String::new(),
                format!(
                    "hexdump: {missing_text}: No such file or directory\n\
                     hexdump: all input file arguments failed\n"
                )
            )
        );
        assert_eq!(
            run(&with(&[OsString::from("-")])),
            (
                1,
                String::new(),
                "hexdump: -: No such file or directory\n\
                 hexdump: all input file arguments failed\n"
                    .to_string()
            )
        );
        assert_eq!(run(&with(&[a3.clone()])), (0, String::new(), String::new()));
        let one_line = || {
            (
                1,
                String::new(),
                format!("hexdump: {missing_text}: No such file or directory\n"),
            )
        };
        assert_eq!(run(&with(&[missing.clone(), a3.clone()])), one_line());
        assert_eq!(run(&with(&[a3.clone(), missing.clone()])), one_line());
        let option = |flag: &str, value: &str, message: &str| {
            let mut args = vec![OsString::from("-e"), OsString::from("\"hello\"")];
            args.extend([OsString::from(flag), OsString::from(value)]);
            assert_eq!(
                run(&args),
                (1, String::new(), format!("hexdump: {message}\n"))
            );
        };
        option(
            "-n",
            "1.5",
            "failed to parse length: '1.5': Invalid argument",
        );
        option(
            "-s",
            "bogus",
            "failed to parse offset: 'bogus': Invalid argument",
        );
        let mut args = vec![OsString::from("-e"), OsString::from("\"hello\"")];
        args.extend([OsString::from("-n"), OsString::from("0"), missing.clone()]);
        assert_eq!(run(&args), (0, String::new(), String::new()));
    }

    #[test]
    fn star_followed_by_a_count_is_bad_format() {
        // util-linux has no `*` repetition marker: every spelling of it is
        // `bad format` with the whole program echoed (probed 2.39.3). The
        // port keeps its marker where `main` already accepted it; a `*` that
        // is immediately followed by a count is not such a place. The parser
        // used to read that count as the marker unit's byte count, so
        // `*1 "%d "` exited 0 and `*12 "%d "` said `bad byte count`.
        for fmt in [
            r#"*1 "%d ""#,
            r#"*0 "%d ""#,
            r#"*01 "%d ""#,
            r#"*2 "%02x ""#,
            r#"*12 "%d ""#,
            r#"*4294967297 "%d ""#,
            r#"1/1 "%02x " *1 "%d ""#,
        ] {
            assert_eq!(
                fmt_err(fmt),
                format!("hexdump: bad format {{{fmt}}}\n"),
                "format {fmt:?}"
            );
        }
        let expected: (u32, &[u8], &[u8]) = (1, b"", b"hexdump: bad format {*1 \"%d \"}\n");
        let check = |args: &[&str], input: &[u8]| {
            let (rc, out, err) = run_bytes(args, input);
            assert_eq!(
                (rc, out.as_slice(), err.as_slice()),
                expected,
                "args {args:?}"
            );
        };
        // A second -e program after a valid one.
        check(&["-e", r#"1/1 "%02x ""#, "-e", r#"*1 "%d ""#], b"abc");
        // The long option spells the same thing.
        check(&["--format", r#"*1 "%d ""#], b"abc");
        // An empty input reports it as well.
        check(&["-e", r#"*1 "%d ""#], b"");
    }

    #[test]
    fn star_slash_without_a_count_is_bad_format() {
        // Behind a `*` the port keeps only what `main` accepted: the quote
        // right behind the star, or the byte-count slash and a byte count of
        // 1..8. The bare-slash rule above (`/ "%d"` is the default size, as
        // on util-linux) and the byte counts above 8 (`/16 "%s"`, as on
        // util-linux) must not reach a star unit: there every `*` is `bad
        // format` with the program echoed (probed 2.39.3), and `main` exited
        // 1 on each of these. The count rework had let `*/ "%d"`, `*/0 "%d"`
        // and `*/16 "%s"` through at rc 0.
        for fmt in [
            r#"*/ "%d""#,
            r#"*/ "%d\n""#,
            r#"*/"%d""#,
            r#"*/0 "%d""#,
            r#"*/00 "%d""#,
            r#"*/0 "%02x ""#,
            r#"*/ "hello""#,
            r#"*/9 "hello""#,
            r#"*/12 "hello""#,
            r#"*/010 "%d""#,
        ] {
            assert_eq!(
                fmt_err(fmt),
                format!("hexdump: bad format {{{fmt}}}\n"),
                "format {fmt:?}"
            );
        }
        let check = |args: &[&str], input: &[u8], expected: (u32, &[u8], &[u8])| {
            let (rc, out, err) = run_bytes(args, input);
            assert_eq!(
                (rc, out.as_slice(), err.as_slice()),
                expected,
                "args {args:?}"
            );
        };
        // A second -e program after a valid one, with data to print.
        check(
            &["-e", r#"1/1 "%02x ""#, "-e", r#"*/ "%d""#],
            b"abc",
            (1, b"", b"hexdump: bad format {*/ \"%d\"}\n"),
        );
        // A byte count that a plain unit accepts, behind a star.
        check(
            &["-e", r#"*/16 "%s""#],
            b"0123456789abcdef",
            (1, b"", b"hexdump: bad format {*/16 \"%s\"}\n"),
        );
        // A -f line is echoed with its terminator, as in the other -f errors.
        let sc = ScratchCtx::new("hexdump-star-slash");
        let ctx = sc.ctx();
        std::fs::write(sc.path("fmt"), b"*/ \"%d\"\n").unwrap();
        let args = vec![OsString::from("-f"), sc.path("fmt").into_os_string()];
        let mut io = MemIo::new("abc");
        let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
        let expected: (u32, &[u8], &[u8]) = (1, b"", b"hexdump: bad format {*/ \"%d\"\n}\n");
        assert_eq!((rc, io.out().as_bytes(), io.err().as_bytes()), expected);
    }

    #[test]
    fn star_byte_count_is_judged_before_the_c_int_truncation() {
        // A byte count that fits util-linux's `long` is stored in a C `int`
        // (truncated to 32 bits) on a plain unit, and the oracle accepts
        // those (`/16 "%s"`, `/4294967297 "%d"`). Behind a `*` the port keeps
        // only the byte count 1..8 that `main` accepted, and the bound is
        // checked on the value as written: 2^32+1, 2^32+8 and 2^33+1 would
        // wrap to 1, 8 and 1, truncate into that range and exit 0 (probed
        // 2.39.3: `bad format` on each, and `main` exited 1 on each too).
        for fmt in [
            r#"*/4294967297 "%d""#,
            r#"*/4294967298 "%d ""#,
            r#"*/8589934593 "%d ""#,
            r#"*/4294967304 "%d ""#,
            r#"*/4294967304 "%s""#,
            r#"*/ 4294967297 "%d ""#,
            r#"*/4294967297 "%c""#,
            r#"*/12884901889 "%d ""#,
            r#"*/8589934594 "%d ""#,
        ] {
            assert_eq!(
                fmt_err(fmt),
                format!("hexdump: bad format {{{fmt}}}\n"),
                "format {fmt:?}"
            );
        }
        let check = |args: &[&str], input: &[u8], expected: (u32, &[u8], &[u8])| {
            let (rc, out, err) = run_bytes(args, input);
            assert_eq!(
                (rc, out.as_slice(), err.as_slice()),
                expected,
                "args {args:?}"
            );
        };
        // A plain unit keeps the oracle's truncation: /16 is 16 bytes and
        // 4294967297 reads 1-byte ints.
        check(
            &["-e", r#"/16 "%s""#],
            b"0123456789abcdef",
            (0, b"0123456789abcdef", b""),
        );
        check(
            &["-e", r#"/4294967297 "%d""#],
            b"0123456789abcdef",
            (0, b"48495051525354555657979899100101102", b""),
        );
        // The retained count 1..8 and the leading-zero spelling 08 stay.
        check(&["-e", r#"*/1 "%d ""#], b"abc", (0, b"97 98 99 ", b""));
        check(&["-e", r#"*/08 "%d ""#], b"abc", (0, b"6513249 ", b""));
    }

    #[test]
    fn counted_addresses_repeat_at_the_same_input_offset() {
        for (format, data, expected) in [
            (r#"2/1 "%_ad ""#, "ab", "0 0"),
            (r#"2/1 "%_ad ""#, "abcd", "0 02 2"),
            (r#"2/1 "x ""#, "ab", "x x"),
            (r#"2/1 "%_ad " 2/1 "%02x ""#, "abcd", "0 061 62"),
        ] {
            let (rc, out, err) = run_bytes(&["-e", format], data.as_bytes());
            assert_eq!(rc, 0, "{format}");
            assert!(err.is_empty(), "{format}");
            assert_eq!(out, expected.as_bytes(), "{format}");
        }
    }

    #[test]
    fn auto_repeat_uses_positive_effective_byte_count_and_whole_reps() {
        // Zero-byte trailing unit (`%.0s`) must not auto-repeat forever.
        let (rc, out, err) =
            run_bytes(&["-e", r#"/1 "%02x" "%.0s""#, "-e", r#"2/1 "%02x""#], b"ab");
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            (0, b"616162".as_slice(), b"".as_slice())
        );
        // Partial gap (1 byte left for a 2-byte unit) adds zero repetitions.
        let (rc, out, err) = run_bytes(&["-e", r#"/2 "%x ""#, "-e", r#"3/1 "%x""#], b"abc");
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            (0, b"6261 616263".as_slice(), b"".as_slice())
        );
        // Full gap (2 bytes left for a 2-byte unit) adds one whole repetition
        // and trims the trailing space of the repeated unit.
        let (rc, out, err) = run_bytes(&["-e", r#"/2 "%x ""#, "-e", r#"4/1 "%x""#], b"abcd");
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            (0, b"6261 646361626364".as_slice(), b"".as_slice())
        );
    }
}
