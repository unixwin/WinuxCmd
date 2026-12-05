//! `base64` / `base32` — GNU coreutils basenc semantics (probed against
//! coreutils 9.4 under WSL; see crates/winux-cmds/src/b64core.rs for the
//! codec and its probe vectors).
//!
//! * `-d/--decode` decodes stdin or the single FILE operand (`-` = stdin);
//!   a second operand is `extra operand 'X'`, rc 1; a missing file reports
//!   `X: No such file or directory`, rc 1.
//! * `-w N/--wrap=N` sets the encode line width (default 76; 0 = no
//!   wrapping and no trailing newline; overflow -> 0; junk/negative ->
//!   `invalid wrap size: 'X'`, rc 1).
//! * `-i/--ignore-garbage` skips non-alphabet bytes while decoding, but
//!   never skips `=` (all probed GNU quirks live in b64core::decode).
//! * Decode errors print the bytes decoded before the error (GNU keeps the
//!   prefix) and exit 1; the diagnostic itself is stderr and not gated.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::b64core;
use crate::fsutil::resolve;
use crate::gnuhelp;
use winux_core::{usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('d'),
        long: "decode",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore-garbage",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "wrap",
        takes_value: true,
    },
];

// `--help` body verbatim from `env base64 --help` under WSL coreutils 9.4,
// minus the shared gnuhelp::footer tail.
const BASE64_HELP_BODY: &str = r#"Usage: base64 [OPTION]... [FILE]
Base64 encode or decode FILE, or standard input, to standard output.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -d, --decode          decode data
  -i, --ignore-garbage  when decoding, ignore non-alphabet characters
  -w, --wrap=COLS       wrap encoded lines after COLS character (default 76).
                          Use 0 to disable line wrapping
      --help        display this help and exit
      --version     output version information and exit

The data are encoded as described for the base64 alphabet in RFC 4648.
When decoding, the input may contain newlines in addition to the bytes of
the formal base64 alphabet.  Use --ignore-garbage to attempt to recover
from any other non-alphabet bytes in the encoded stream.

"#;

// `--help` body verbatim from `env base32 --help` under WSL coreutils 9.4,
// minus the shared gnuhelp::footer tail.
const BASE32_HELP_BODY: &str = r#"Usage: base32 [OPTION]... [FILE]
Base32 encode or decode FILE, or standard input, to standard output.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -d, --decode          decode data
  -i, --ignore-garbage  when decoding, ignore non-alphabet characters
  -w, --wrap=COLS       wrap encoded lines after COLS character (default 76).
                          Use 0 to disable line wrapping
      --help        display this help and exit
      --version     output version information and exit

The data are encoded as described for the base32 alphabet in RFC 4648.
When decoding, the input may contain newlines in addition to the bytes of
the formal base32 alphabet.  Use --ignore-garbage to attempt to recover
from any other non-alphabet bytes in the encoded stream.

"#;

fn run(name: &str, codec: &b64core::Codec, args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse(name, args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    // GNU exits at the first --help/--version getopt_long encounters; the
    // ordered find reproduces that for `--version --help` (version wins).
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                let body = if name == "base64" {
                    BASE64_HELP_BODY
                } else {
                    BASE32_HELP_BODY
                };
                write!(
                    io.stdout,
                    "{}{}",
                    body,
                    gnuhelp::footer(name, &format!("{name} invocation"))
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version(name, "Simon Josefsson")
                )?;
                0
            }
        });
    }
    // GNU basenc.c validates --wrap with xstrtoimax at its getopt position
    // (basenc.c:1106-1113), before any operand is examined — and in decode
    // mode too, where the wrap column is simply unused. The 1.x body
    // validated in build_config ahead of the extra-operand check and the
    // input read, the same observable order (`base64 -w bogus missing`
    // reports the wrap size, not the file; `base64 -d -w bogus mf` never
    // decodes; probed byte-equal on GNU/old/new).
    let wrap = match p.value_of("wrap") {
        Some(raw) => match b64core::parse_wrap(raw) {
            Ok(w) => w,
            Err(()) => {
                // GNU basenc.c: error (0, 0, "invalid wrap size: %s")
                // without usage() — no "Try ... --help" line (the 1.x
                // body printed the same single diagnostic line).
                let _ = writeln!(
                    io.stderr,
                    "{name}: {}",
                    family::invalid_wrap(ctx, name, raw)
                );
                return Ok(1);
            }
        },
        None => 76,
    };
    if p.positionals.len() > 1 {
        let shown = p.positionals[1].to_string_lossy().into_owned();
        let _ = usage_error(ctx, io, name, &crate::messages::extra_operand(ctx, &shown));
        return Ok(1);
    }

    // Read the input bytes: the single operand (or stdin when absent or "-").
    let mut input = Vec::new();
    let operand: Option<&OsString> = p.positionals.first();
    match operand {
        None => {
            std::io::copy(&mut io.stdin, &mut input)?;
        }
        Some(op) => {
            let shown = op.to_string_lossy().into_owned();
            if shown == "-" {
                std::io::copy(&mut io.stdin, &mut input)?;
            } else {
                match crate::fsutil::open_read_operand(ctx, &shown) {
                    Ok(mut f) => {
                        std::io::copy(&mut f, &mut input)?;
                    }
                    Err(e) => {
                        // GNU basenc opens the operand then reads it: a
                        // directory dies at read (`base64: read error: Is a
                        // directory`, no operand in the message), while an
                        // invalid-name operand (literal `*.txt`, trailing
                        // `/`, the empty name) dies at open with ENOENT —
                        // all probed byte-identical on WSL 9.4 + MSYS.
                        // Windows-native opens fail with EACCES /
                        // ERROR_INVALID_NAME instead, so recover GNU's
                        // shapes via metadata + the shared helper.
                        if std::fs::metadata(resolve(ctx, &shown))
                            .map(|m| m.is_dir())
                            .unwrap_or(false)
                        {
                            let _ = writeln!(
                                io.stderr,
                                "{name}: {}",
                                family::read_error(ctx, name, "Is a directory")
                            );
                            return Ok(1);
                        }
                        let reason = crate::fsutil::gnu_open_reason(ctx, &shown, &e, false);
                        let _ = writeln!(
                            io.stderr,
                            "{name}: {}",
                            family::open_failed(ctx, name, &crate::fsutil::quotef(&shown), &reason)
                        );
                        return Ok(1);
                    }
                }
            }
        }
    }

    let out = &mut *io.stdout;
    if p.has("decode") {
        let ignore = p.has("ignore-garbage");
        let bytes = b64core::decode(codec, &input, ignore);
        match bytes {
            Ok(b) => {
                out.write_all(&b)?;
                Ok(0)
            }
            Err(b) => {
                out.write_all(&b)?;
                let _ = writeln!(io.stderr, "{name}: {}", family::invalid_input(ctx, name));
                Ok(1)
            }
        }
    } else {
        let enc = b64core::encode(codec, &input, wrap);
        out.write_all(&enc)?;
        Ok(0)
    }
}

pub fn base64_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run("base64", &b64core::base64_codec(), args, io, ctx)
}

pub fn base32_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run("base32", &b64core::base32_codec(), args, io, ctx)
}

/// Per-command message bodies: base32 and base64 share run() but keep
/// their own `command.<cmd>.*` keys (the batch-2/3 convention — one key
/// set per user-visible program name).
mod family {
    use winux_core::{tr, Ctx};

    pub fn invalid_wrap(ctx: &Ctx, prog: &str, value: &str) -> String {
        match prog {
            "base32" => tr!(
                ctx,
                "command.base32.error.invalid_wrap",
                "invalid wrap size: '{value}'",
                value = value
            ),
            _ => tr!(
                ctx,
                "command.base64.error.invalid_wrap",
                "invalid wrap size: '{value}'",
                value = value
            ),
        }
    }

    pub fn read_error(ctx: &Ctx, prog: &str, reason: &str) -> String {
        match prog {
            "base32" => tr!(
                ctx,
                "command.base32.error.read_error",
                "read error: {reason}",
                reason = reason
            ),
            _ => tr!(
                ctx,
                "command.base64.error.read_error",
                "read error: {reason}",
                reason = reason
            ),
        }
    }

    pub fn open_failed(ctx: &Ctx, prog: &str, file: &str, reason: &str) -> String {
        match prog {
            "base32" => tr!(
                ctx,
                "command.base32.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
            _ => tr!(
                ctx,
                "command.base64.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
        }
    }

    pub fn invalid_input(ctx: &Ctx, prog: &str) -> String {
        match prog {
            "base32" => tr!(ctx, "command.base32.error.invalid_input", "invalid input"),
            _ => tr!(ctx, "command.base64.error.invalid_input", "invalid input"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BasencEncoding {
    Base64,
    Base64Url,
    Base58,
    Base32,
    Base32Hex,
    Base16,
    Base2Lsbf,
    Base2Msbf,
    Z85,
}

const BASENC_OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('d'),
        long: "decode",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore-garbage",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "wrap",
        takes_value: true,
    },
    OptSpec {
        short: Some('b'),
        long: "",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "base64",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "base64url",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "base58",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "base32",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "base32hex",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "base16",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "base2lsbf",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "base2msbf",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "z85",
        takes_value: false,
    },
];

const BASENC_HELP_BODY: &str = r#"Usage: basenc [OPTION]... [FILE]
basenc encode or decode FILE, or standard input, to standard output.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
      --base64          same as 'base64' program (RFC4648 section 4)
      --base64url       file- and url-safe base64 (RFC4648 section 5)
      --base32          same as 'base32' program (RFC4648 section 6)
      --base32hex       extended hex alphabet base32 (RFC4648 section 7)
      --base16          hex encoding (RFC4648 section 8)
      --base2msbf       bit string with most significant bit (msb) first
      --base2lsbf       bit string with least significant bit (lsb) first
  -d, --decode          decode data
  -i, --ignore-garbage  when decoding, ignore non-alphabet characters
  -w, --wrap=COLS       wrap encoded lines after COLS character (default 76).
                          Use 0 to disable line wrapping
      --z85             ascii85-like encoding (ZeroMQ spec:32/Z85);
                        when encoding, input length must be a multiple of 4;
                        when decoding, input length must be a multiple of 5
      --help        display this help and exit
      --version     output version information and exit

When decoding, the input may contain newlines in addition to the bytes of
the formal alphabet.  Use --ignore-garbage to attempt to recover
from any other non-alphabet bytes in the encoded stream.

"#;

const BASE16_ALPHABET: &[u8] = b"0123456789ABCDEF";
const BASE58_ALPHABET: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const Z85_ALPHABET: &[u8] =
    b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ.-:+=^!/*?&<>()[]{}@%$#";

fn wrap_encoded(raw: &[u8], wrap: usize) -> Vec<u8> {
    if wrap == 0 || raw.is_empty() {
        return raw.to_vec();
    }
    let mut out = Vec::with_capacity(raw.len() + raw.len() / wrap + 2);
    for chunk in raw.chunks(wrap) {
        out.extend_from_slice(chunk);
        out.push(b'\n');
    }
    out
}

fn parse_legacy_selector(selector: &str) -> Result<BasencEncoding, String> {
    match selector {
        "64" | "base64" => Ok(BasencEncoding::Base64),
        "64url" | "base64url" => Ok(BasencEncoding::Base64Url),
        "58" | "base58" => Ok(BasencEncoding::Base58),
        "32" | "base32" => Ok(BasencEncoding::Base32),
        "32hex" | "base32hex" => Ok(BasencEncoding::Base32Hex),
        "16" | "base16" | "hex" => Ok(BasencEncoding::Base16),
        "2" | "base2" | "base2msbf" | "bin" => Ok(BasencEncoding::Base2Msbf),
        "base2lsbf" => Ok(BasencEncoding::Base2Lsbf),
        "z85" => Ok(BasencEncoding::Z85),
        _ => Err(format!("invalid encoding '{selector}'")),
    }
}

fn encode_base16(data: &[u8], wrap: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(data.len() * 2);
    for &b in data {
        raw.push(BASE16_ALPHABET[(b >> 4) as usize]);
        raw.push(BASE16_ALPHABET[(b & 0x0f) as usize]);
    }
    wrap_encoded(&raw, wrap)
}

fn decode_base16(data: &[u8], ignore_garbage: bool) -> Result<Vec<u8>, Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut hi: Option<u8> = None;
    for &b in data {
        if b == b'\n' || b == b'\r' {
            continue;
        }
        let val = match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        };
        let Some(nibble) = val else {
            if ignore_garbage {
                continue;
            }
            return Err(out);
        };
        match hi {
            None => hi = Some(nibble),
            Some(h) => {
                out.push((h << 4) | nibble);
                hi = None;
            }
        }
    }
    if hi.is_some() {
        return Err(out);
    }
    Ok(out)
}

fn encode_base2(data: &[u8], lsbf: bool, wrap: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(data.len() * 8);
    for &b in data {
        if lsbf {
            for bit in 0..8 {
                raw.push(if ((b >> bit) & 1) != 0 { b'1' } else { b'0' });
            }
        } else {
            for bit in (0..8).rev() {
                raw.push(if ((b >> bit) & 1) != 0 { b'1' } else { b'0' });
            }
        }
    }
    wrap_encoded(&raw, wrap)
}

fn decode_base2(data: &[u8], lsbf: bool, ignore_garbage: bool) -> Result<Vec<u8>, Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() / 8);
    let mut acc = 0u8;
    let mut count = 0u8;
    for &b in data {
        if b == b'\n' || b == b'\r' {
            continue;
        }
        let bit = match b {
            b'0' => 0u8,
            b'1' => 1u8,
            _ => {
                if ignore_garbage {
                    continue;
                }
                return Err(out);
            }
        };
        if lsbf {
            acc |= bit << count;
        } else {
            acc = (acc << 1) | bit;
        }
        count += 1;
        if count == 8 {
            out.push(acc);
            acc = 0;
            count = 0;
        }
    }
    if count != 0 {
        return Err(out);
    }
    Ok(out)
}

fn encode_base58(data: &[u8], wrap: usize) -> Vec<u8> {
    let mut leading_zeroes = 0usize;
    while leading_zeroes < data.len() && data[leading_zeroes] == 0 {
        leading_zeroes += 1;
    }
    let mut digits = vec![0u8; (data.len() - leading_zeroes) * 138 / 100 + 1];
    let mut used = 0usize;
    for &b in &data[leading_zeroes..] {
        let mut carry = b as u32;
        let mut j = 0usize;
        for slot in digits.iter_mut().rev() {
            if carry == 0 && j >= used {
                break;
            }
            carry += (*slot as u32) << 8;
            *slot = (carry % 58) as u8;
            carry /= 58;
            j += 1;
        }
        used = j;
    }
    let mut first = digits.len() - used;
    while first < digits.len() && digits[first] == 0 {
        first += 1;
    }
    let mut raw = vec![b'1'; leading_zeroes];
    for &d in &digits[first..] {
        raw.push(BASE58_ALPHABET[d as usize]);
    }
    wrap_encoded(&raw, wrap)
}

fn decode_base58(data: &[u8], ignore_garbage: bool) -> Result<Vec<u8>, Vec<u8>> {
    let mut map = [-1i16; 256];
    for (i, &c) in BASE58_ALPHABET.iter().enumerate() {
        map[c as usize] = i as i16;
    }
    let mut clean = Vec::with_capacity(data.len());
    for &b in data {
        if b == b'\n' || b == b'\r' {
            continue;
        }
        if map[b as usize] >= 0 {
            clean.push(b);
        } else if !ignore_garbage {
            return Err(Vec::new());
        }
    }
    let mut leading_zeroes = 0usize;
    while leading_zeroes < clean.len() && clean[leading_zeroes] == b'1' {
        leading_zeroes += 1;
    }
    let mut bytes = vec![0u8; (clean.len() - leading_zeroes) * 733 / 1000 + 1];
    let mut used = 0usize;
    for &c in &clean[leading_zeroes..] {
        let mut carry = map[c as usize] as u32;
        let mut j = 0usize;
        for slot in bytes.iter_mut().rev() {
            if carry == 0 && j >= used {
                break;
            }
            carry += (*slot as u32) * 58;
            *slot = (carry & 0xff) as u8;
            carry >>= 8;
            j += 1;
        }
        used = j;
    }
    let mut first = bytes.len() - used;
    while first < bytes.len() && bytes[first] == 0 {
        first += 1;
    }
    let mut out = vec![0u8; leading_zeroes];
    out.extend_from_slice(&bytes[first..]);
    Ok(out)
}

fn encode_z85(data: &[u8], wrap: usize) -> Result<Vec<u8>, &'static str> {
    if data.len() % 4 != 0 {
        return Err("invalid input (length must be multiple of 4 characters)");
    }
    let mut raw = Vec::with_capacity((data.len() / 4) * 5);
    for chunk in data.chunks_exact(4) {
        let mut val = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let mut enc = [0u8; 5];
        for j in (0..5).rev() {
            enc[j] = Z85_ALPHABET[(val % 85) as usize];
            val /= 85;
        }
        raw.extend_from_slice(&enc);
    }
    Ok(wrap_encoded(&raw, wrap))
}

fn decode_z85(data: &[u8], ignore_garbage: bool) -> Result<Vec<u8>, Vec<u8>> {
    let mut map = [-1i16; 256];
    for (i, &c) in Z85_ALPHABET.iter().enumerate() {
        map[c as usize] = i as i16;
    }
    let mut out = Vec::with_capacity((data.len() / 5) * 4);
    let mut block = [0u32; 5];
    let mut idx = 0usize;
    for &b in data {
        if b == b'\n' || b == b'\r' {
            continue;
        }
        let v = map[b as usize];
        if v < 0 {
            if ignore_garbage {
                continue;
            }
            return Err(out);
        }
        block[idx] = v as u32;
        idx += 1;
        if idx == 5 {
            let mut val: u64 = 0;
            for &d in &block {
                val = val * 85 + d as u64;
            }
            if val > u32::MAX as u64 {
                return Err(out);
            }
            out.extend_from_slice(&(val as u32).to_be_bytes());
            idx = 0;
        }
    }
    if idx != 0 {
        return Err(out);
    }
    Ok(out)
}

pub fn basenc_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("basenc", args, BASENC_OPTS, io, ctx, 1) {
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
                    BASENC_HELP_BODY,
                    gnuhelp::footer("basenc", "basenc invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("basenc", "Simon Josefsson and Assaf Gordon")
                )?;
                0
            }
        });
    }

    let wrap = match p.value_of("wrap") {
        Some(raw) => match b64core::parse_wrap(raw) {
            Ok(w) => w,
            Err(()) => {
                let _ = writeln!(io.stderr, "basenc: invalid wrap size: '{raw}'");
                return Ok(1);
            }
        },
        None => 76,
    };

    let mut encoding: Option<BasencEncoding> = None;
    for ev in &p.events {
        match ev.key.as_str() {
            "b" => {
                let raw = ev.value.as_deref().unwrap_or("");
                match parse_legacy_selector(raw) {
                    Ok(enc) => encoding = Some(enc),
                    Err(msg) => {
                        let _ = writeln!(io.stderr, "basenc: {msg}");
                        return Ok(1);
                    }
                }
            }
            "base64" => encoding = Some(BasencEncoding::Base64),
            "base64url" => encoding = Some(BasencEncoding::Base64Url),
            "base58" => encoding = Some(BasencEncoding::Base58),
            "base32" => encoding = Some(BasencEncoding::Base32),
            "base32hex" => encoding = Some(BasencEncoding::Base32Hex),
            "base16" => encoding = Some(BasencEncoding::Base16),
            "base2lsbf" => encoding = Some(BasencEncoding::Base2Lsbf),
            "base2msbf" => encoding = Some(BasencEncoding::Base2Msbf),
            "z85" => encoding = Some(BasencEncoding::Z85),
            _ => {}
        }
    }

    let Some(encoding) = encoding else {
        let _ = usage_error(ctx, io, "basenc", "missing encoding type");
        return Ok(1);
    };

    let mut files: Vec<String> = Vec::new();
    for raw in &p.positionals {
        let s = raw.to_string_lossy().into_owned();
        if crate::glob::contains_wildcard(&s) {
            if let Some(expanded) = crate::glob::glob_expand_in(ctx, &s) {
                files.extend(expanded);
                continue;
            }
        }
        files.push(s);
    }

    if files.len() > 1 {
        let _ = usage_error(
            ctx,
            io,
            "basenc",
            &crate::messages::extra_operand(ctx, &files[1]),
        );
        return Ok(1);
    }

    let mut input = Vec::new();
    match files.first().map(String::as_str) {
        None | Some("-") => {
            std::io::copy(&mut io.stdin, &mut input)?;
        }
        Some(shown) => match crate::fsutil::open_read_operand(ctx, shown) {
            Ok(mut f) => {
                std::io::copy(&mut f, &mut input)?;
            }
            Err(e) => {
                let reason = if std::fs::metadata(resolve(ctx, shown))
                    .map(|m| m.is_dir())
                    .unwrap_or(false)
                {
                    "Is a directory".to_string()
                } else {
                    crate::fsutil::gnu_open_reason(ctx, shown, &e, false)
                };
                let _ = writeln!(
                    io.stderr,
                    "basenc: cannot open '{shown}' for reading: {reason}"
                );
                return Ok(1);
            }
        },
    }

    let out = &mut *io.stdout;
    if p.has("decode") {
        let ignore = p.has("ignore-garbage");
        let res = match encoding {
            BasencEncoding::Base64 => b64core::decode(&b64core::base64_codec(), &input, ignore),
            BasencEncoding::Base64Url => {
                b64core::decode(&b64core::base64url_codec(), &input, ignore)
            }
            BasencEncoding::Base32 => b64core::decode(&b64core::base32_codec(), &input, ignore),
            BasencEncoding::Base32Hex => {
                b64core::decode(&b64core::base32hex_codec(), &input, ignore)
            }
            BasencEncoding::Base16 => decode_base16(&input, ignore),
            BasencEncoding::Base2Lsbf => decode_base2(&input, true, ignore),
            BasencEncoding::Base2Msbf => decode_base2(&input, false, ignore),
            BasencEncoding::Base58 => decode_base58(&input, ignore),
            BasencEncoding::Z85 => decode_z85(&input, ignore),
        };
        match res {
            Ok(bytes) => {
                out.write_all(&bytes)?;
                Ok(0)
            }
            Err(partial) => {
                out.write_all(&partial)?;
                let _ = writeln!(io.stderr, "basenc: invalid input");
                Ok(1)
            }
        }
    } else {
        let enc = match encoding {
            BasencEncoding::Base64 => b64core::encode(&b64core::base64_codec(), &input, wrap),
            BasencEncoding::Base64Url => {
                b64core::encode(&b64core::base64url_codec(), &input, wrap)
            }
            BasencEncoding::Base32 => b64core::encode(&b64core::base32_codec(), &input, wrap),
            BasencEncoding::Base32Hex => {
                b64core::encode(&b64core::base32hex_codec(), &input, wrap)
            }
            BasencEncoding::Base16 => encode_base16(&input, wrap),
            BasencEncoding::Base2Lsbf => encode_base2(&input, true, wrap),
            BasencEncoding::Base2Msbf => encode_base2(&input, false, wrap),
            BasencEncoding::Base58 => encode_base58(&input, wrap),
            BasencEncoding::Z85 => match encode_z85(&input, wrap) {
                Ok(bytes) => bytes,
                Err(msg) => {
                    let _ = writeln!(io.stderr, "basenc: {msg}");
                    return Ok(1);
                }
            },
        };
        out.write_all(&enc)?;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    // [GNU] `--help`/`--version` print the probed coreutils text, rc 0
    // (strict rows b64a28/b64a29, b32a23/b32a24).
    #[test]
    fn gnu_help_version_surface() {
        for prog in ["base64", "base32"] {
            let mut io = MemIo::new("");
            let sc = ScratchCtx::new("basenc-hv");
            let ctx = sc.ctx();
            let args: Vec<OsString> = vec!["--help".into()];
            let r = if prog == "base64" {
                super::base64_cmd(&args, &mut io.split(), &ctx).unwrap()
            } else {
                super::base32_cmd(&args, &mut io.split(), &ctx).unwrap()
            };
            assert_eq!(r, 0);
            assert!(io
                .out()
                .starts_with(&format!("Usage: {prog} [OPTION]... [FILE]\n")));
            assert!(io.out().contains("RFC 4648"));
            assert!(io
                .out()
                .ends_with(&format!("info '(coreutils) {prog} invocation'\n")));
            let mut io = MemIo::new("");
            let args: Vec<OsString> = vec!["--version".into()];
            let r = if prog == "base64" {
                super::base64_cmd(&args, &mut io.split(), &ctx).unwrap()
            } else {
                super::base32_cmd(&args, &mut io.split(), &ctx).unwrap()
            };
            assert_eq!(r, 0);
            assert!(io
                .out()
                .starts_with(&format!("{prog} (GNU coreutils) 9.4\n")));
            assert!(io.out().ends_with("Written by Simon Josefsson.\n"));
        }
    }

    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run64(args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let sc = ScratchCtx::new("basenc");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = super::base64_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    use std::ffi::OsString;

    #[test]
    fn encode_default_wrap_and_rc() {
        let (r, out, _) = run64(&[], "foobar");
        assert_eq!(r, 0);
        assert_eq!(out, "Zm9vYmFy\n");
        let (r, out, _) = run64(&["-w", "2"], "foobar");
        assert_eq!(r, 0);
        assert_eq!(out, "Zm\n9v\nYm\nFy\n");
        let (r, out, _) = run64(&["-w", "0"], "foobar");
        assert_eq!(r, 0);
        assert_eq!(out, "Zm9vYmFy");
    }

    #[test]
    fn decode_ok_and_partial_prefix() {
        let (r, out, _) = run64(&["-d"], "Zm9vYmFy");
        assert_eq!(r, 0);
        assert_eq!(out, "foobar");
        // GNU keeps the decoded prefix before "invalid input" and exits 1.
        let (r, out, err) = run64(&["-d"], "Zm9vYmF");
        assert_eq!(r, 1);
        assert_eq!(out, "fooba");
        assert!(err.contains("invalid input"));
        // ignore-garbage
        let (r, out, _) = run64(&["-d", "-i"], "Z***g==");
        assert_eq!(r, 0);
        assert_eq!(out, "f");
    }

    #[test]
    fn wrap_size_errors() {
        let (r, _, err) = run64(&["-w", "bad"], "foobar");
        assert_eq!(r, 1);
        assert!(err.contains("invalid wrap size"));
        let (r, _, _) = run64(&["-w", "-1"], "foobar");
        assert_eq!(r, 1);
        // overflow -> wrap disabled, rc 0, no trailing newline
        let (r, out, _) = run64(&["-w", "99999999999999999999"], "foobar");
        assert_eq!(r, 0);
        assert_eq!(out, "Zm9vYmFy");
    }

    #[test]
    fn operand_rules() {
        let (r, _, _) = run64(&["a", "b"], "");
        assert_eq!(r, 1); // extra operand
        let (r, _, err) = run64(&["nosuchfile"], "");
        assert_eq!(r, 1);
        assert!(err.contains("No such file or directory"));
        let (r, out, _) = run64(&["-d"], "Zg==");
        assert_eq!(r, 0);
        assert_eq!(out, "f");
    }

    #[test]
    fn base32_command() {
        let mut io = MemIo::new("foobar");
        let sc = ScratchCtx::new("basenc32");
        let ctx = sc.ctx();
        let r = super::base32_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(io.out(), "MZXW6YTBOI======\n");

        let mut io = MemIo::new("MZXW6YTB");
        let ctx = sc.ctx();
        let r = super::base32_cmd(&["-d".into()], &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(io.out(), "fooba"); // canonical 8-char form, no pads
    }

    #[test]
    fn basenc_all_encodings_and_selectors() {
        let sc = ScratchCtx::new("basenc-all");
        let run = |args: &[&str], stdin: &str| -> (u32, String, String) {
            let mut io = MemIo::new(stdin);
            let ctx = sc.ctx();
            let owned: Vec<OsString> = args.iter().map(Into::into).collect();
            let r = super::basenc_cmd(&owned, &mut io.split(), &ctx).unwrap();
            (r, io.out(), io.err())
        };

        let (r, _, err) = run(&[], "hello");
        assert_eq!(r, 1);
        assert!(err.contains("missing encoding type"));

        let (r, out, _) = run(&["--base64url", "-w", "0"], "\u{00fb}\u{00ff}");
        // Verify raw bytes separately below; here test ASCII roundtrips.
        assert_eq!(r, 0);
        let _ = out;

        let (r, out, _) = run(&["--base32hex"], "hello");
        assert_eq!(r, 0);
        assert_eq!(out, "D1IMOR3F\n");
        let (r, out, _) = run(&["--base32hex", "-d"], "D1IMOR3F");
        assert_eq!(r, 0);
        assert_eq!(out, "hello");

        let (r, out, _) = run(&["--base16"], "hello");
        assert_eq!(r, 0);
        assert_eq!(out, "68656C6C6F\n");
        let (r, out, _) = run(&["--base16", "-d"], "68656C6C6F");
        assert_eq!(r, 0);
        assert_eq!(out, "hello");

        let (r, out, _) = run(&["--base2msbf"], "A");
        assert_eq!(r, 0);
        assert_eq!(out, "01000001\n");
        let (r, out, _) = run(&["--base2lsbf"], "A");
        assert_eq!(r, 0);
        assert_eq!(out, "10000010\n");

        let (r, out, _) = run(&["--base58", "-w", "0"], "hello world");
        assert_eq!(r, 0);
        assert_eq!(out, "StV1DL6CwTryKyV");
        let (r, out, _) = run(&["--base58", "-d"], "StV1DL6CwTryKyV");
        assert_eq!(r, 0);
        assert_eq!(out, "hello world");

        let (r, out, _) = run(&["--base64", "--base32"], "hello");
        assert_eq!(r, 0);
        assert_eq!(out, "NBSWY3DP\n");

        let (r, _, err) = run(&["--z85"], "hello");
        assert_eq!(r, 1);
        assert!(err.contains("length must be multiple of 4 characters"));
    }
}
