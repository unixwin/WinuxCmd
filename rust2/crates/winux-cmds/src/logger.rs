//! `logger` — enter messages into the system log (#1488, compat #1960).
//!
//! util-linux 2.39.3 `misc-utils/logger.c` semantics, `std`-only, explicit
//! `Io`/`Ctx`, zero globals. The wired dispatcher hands the whole argv to this
//! body (`all_args_are_positionals`, the sed/find precedent), so the library
//! owns the getopt_long grammar end to end: optstring `ef:ip:S:st:u:dTn:P:Vh`
//! plus logger.c's longopts, the optional-argument `--id[=<id>]` and
//! `--rfc5424[=<snip>]` forms, `-h`/`-V` anywhere in a cluster (`-sh` prints
//! the usage, rc 0) and errtryhelp's rc 1. Option side effects happen in argv
//! order like logger.c's switch: `-f` opens its file, `-p` runs pencode(),
//! `-S`/`--id` parse, `--msgid`/`--sd-id`/`--sd-param` validate the moment
//! they are seen, so the first bad option in argv order is the one reported.
//!
//! Framing follows write_output() and generate_syslog_header(): every message
//! is `[OCTETS ]HEADER MESSAGE`, where the header is
//! * local (the default without `-n`): `<PRI>Mmm dd hh:mm:ss TAG[PID]: `
//! * `--rfc3164`: `<PRI>Mmm dd hh:mm:ss HOST TAG[PID]: ` (host up to its first
//!   dot, tag cut at 200 bytes)
//! * `--rfc5424` (the default with `-n`):
//!   `<PRI>1 TIME HOST TAG PROCID MSGID SD ` with a microsecond RFC 3339 time,
//!   the automatic `[timeQuality ...]` element, the user `--sd-id` elements
//!   (an element without parameters is omitted), and the 255/48-byte host/tag
//!   limits ("hostname '%s' is too long" / "tag '%s' is too long").
//!
//! `-s` echoes exactly that (newline-terminated) to stderr. Command-line words
//! are packed into messages of at most `-S` bytes (logger_command_line: a word
//! that does not fit starts the next message, a longer word is truncated on
//! its own, so `-S 0` logs one empty message per word); stdin/`-f` input is
//! read and logged line by line (logger_stdin, a long line continues as
//! further messages), `--prio-prefix` applies the RFC PRI rules (a valid
//! `<N>` with facility 0 inherits the default facility; the priority of the
//! last prefixed line sticks to the following unprefixed lines).
//!
//! Windows subset (documented deviations):
//! * the local destination is the Windows Event Log (source `WinuxCmd`) plus
//!   OutputDebugString; the event text is `TAG[PID]: MESSAGE` (the record
//!   carries its own time, host and severity), and a failed write fails the
//!   run only when socket errors are reported (logger.c:271-275);
//! * `-u/--socket` and `--journald` are refused: there is no AF_UNIX syslog
//!   daemon or systemd journal to write to;
//! * timeQuality queries Windows Time and falls back to unsynced;
//! * a CR immediately before LF in stdin/`-f` input belongs to the line
//!   terminator (CRLF text files);
//! * `-S 0` with stdin/`-f` input: upstream's read loop never consumes a byte
//!   when the size is 0 and spins forever emitting empty messages; here each
//!   input line yields one empty message.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{argopt, fsutil};
use winux_core::{i18n, tr, usage_error, win32_env_get, CmdResult, Ctx, Io};

const LOG_PRIMASK: i32 = 0x07;
const LOG_FACMASK: i32 = 0x03f8;
const LOG_KERN: i32 = 0;
const LOG_USER: i32 = 1 << 3;
/// `user.notice`, logger.c:1111.
const DEFAULT_PRIORITY: i32 = LOG_USER | 5;
/// logger.c:1121.
const DEFAULT_MAX_SIZE: u64 = 1024;
const NILVALUE: &str = "-";

/// glibc `<syslog.h>` facilitynames: the value is the already-shifted
/// facility code, so a numeric facility must be spelled shifted too
/// (`-p 8.err` is user.err, `-p 1.err` is "unknown facility name: 1").
const FACILITY_NAMES: &[(&str, i32)] = &[
    ("auth", 4 << 3),
    ("authpriv", 10 << 3),
    ("cron", 9 << 3),
    ("daemon", 3 << 3),
    ("ftp", 11 << 3),
    ("kern", 0),
    ("lpr", 6 << 3),
    ("mail", 2 << 3),
    ("mark", 24 << 3),
    ("news", 7 << 3),
    ("security", 4 << 3),
    ("syslog", 5 << 3),
    ("user", 1 << 3),
    ("uucp", 8 << 3),
    ("local0", 16 << 3),
    ("local1", 17 << 3),
    ("local2", 18 << 3),
    ("local3", 19 << 3),
    ("local4", 20 << 3),
    ("local5", 21 << 3),
    ("local6", 22 << 3),
    ("local7", 23 << 3),
];

/// glibc `<syslog.h>` prioritynames (`none` is INTERNAL_NOPRI, 0x10).
const PRIORITY_NAMES: &[(&str, i32)] = &[
    ("alert", 1),
    ("crit", 2),
    ("debug", 7),
    ("emerg", 0),
    ("err", 3),
    ("error", 3),
    ("info", 6),
    ("none", 0x10),
    ("notice", 5),
    ("panic", 0),
    ("warn", 4),
    ("warning", 4),
];

/// util-linux 2.39.3 usage() as printed by `logger --help` (logger.c:1055),
/// without the `--journald` line a build without libsystemd leaves out.
const LOGGER_HELP: &str = concat!(
    "\n",
    "Usage:\n",
    " logger [options] [<message>]\n",
    "\n",
    "Enter messages into the system log.\n",
    "\n",
    "Options:\n",
    " -i                       log the logger command's PID\n",
    "     --id[=<id>]          log the given <id>, or otherwise the PID\n",
    " -f, --file <file>        log the contents of this file\n",
    " -e, --skip-empty         do not log empty lines when processing files\n",
    "     --no-act             do everything except the write the log\n",
    " -p, --priority <prio>    mark given message with this priority\n",
    "     --octet-count        use rfc6587 octet counting\n",
    "     --prio-prefix        look for a prefix on every line read from stdin\n",
    " -s, --stderr             output message to standard error as well\n",
    " -S, --size <size>        maximum size for a single message\n",
    " -t, --tag <tag>          mark every line with this tag\n",
    " -n, --server <name>      write to this remote syslog server\n",
    " -P, --port <port>        use this port for UDP or TCP connection\n",
    " -T, --tcp                use TCP only\n",
    " -d, --udp                use UDP only\n",
    "     --rfc3164            use the obsolete BSD syslog protocol\n",
    "     --rfc5424[=<snip>]   use the syslog protocol (the default for remote);\n",
    "                            <snip> can be notime, or notq, and/or nohost\n",
    "     --sd-id <id>         rfc5424 structured data ID\n",
    "     --sd-param <data>    rfc5424 structured data name=value\n",
    "     --msgid <msgid>      set rfc5424 message id field\n",
    " -u, --socket <socket>    write to this Unix socket\n",
    "     --socket-errors[=<on|off|auto>]\n",
    "                          print connection errors when using Unix sockets\n",
    "\n",
    " -h, --help               display this help\n",
    " -V, --version            display version\n",
    "\n",
    "For more details see logger(1).\n",
);

const LOGGER_VERSION: &str = "logger from util-linux 2.39.3\n";

// ---------------------------------------------------------------------------
// getopt_long (glibc shape) over logger.c's option tables
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HasArg {
    No,
    Required,
    Optional,
}

/// The value getopt_long hands to logger.c's switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Short(u8),
    Id,
    NoAct,
    SocketErrors,
    OctetCount,
    PrioPrefix,
    Rfc3164,
    Rfc5424,
    Msgid,
    SdId,
    SdParam,
    Journald,
}

struct LongOpt {
    name: &'static str,
    has_arg: HasArg,
    key: Key,
}

const fn lo(name: &'static str, has_arg: HasArg, key: Key) -> LongOpt {
    LongOpt { name, has_arg, key }
}

/// logger.c:1171 optstring "ef:ip:S:st:u:dTn:P:Vh".
const SHORTOPTS: &[(u8, HasArg)] = &[
    (b'e', HasArg::No),
    (b'f', HasArg::Required),
    (b'i', HasArg::No),
    (b'p', HasArg::Required),
    (b'S', HasArg::Required),
    (b's', HasArg::No),
    (b't', HasArg::Required),
    (b'u', HasArg::Required),
    (b'd', HasArg::No),
    (b'T', HasArg::No),
    (b'n', HasArg::Required),
    (b'P', HasArg::Required),
    (b'V', HasArg::No),
    (b'h', HasArg::No),
];

/// logger.c:1133-1161 longopts, in table order (ambiguity lists keep it).
/// `--journald` is the libsystemd entry; it is kept so the request can be
/// refused by name.
const LONGOPTS: &[LongOpt] = &[
    lo("id", HasArg::Optional, Key::Id),
    lo("stderr", HasArg::No, Key::Short(b's')),
    lo("file", HasArg::Required, Key::Short(b'f')),
    lo("no-act", HasArg::No, Key::NoAct),
    lo("priority", HasArg::Required, Key::Short(b'p')),
    lo("tag", HasArg::Required, Key::Short(b't')),
    lo("socket", HasArg::Required, Key::Short(b'u')),
    lo("socket-errors", HasArg::Required, Key::SocketErrors),
    lo("udp", HasArg::No, Key::Short(b'd')),
    lo("tcp", HasArg::No, Key::Short(b'T')),
    lo("server", HasArg::Required, Key::Short(b'n')),
    lo("port", HasArg::Required, Key::Short(b'P')),
    lo("version", HasArg::No, Key::Short(b'V')),
    lo("help", HasArg::No, Key::Short(b'h')),
    lo("octet-count", HasArg::No, Key::OctetCount),
    lo("prio-prefix", HasArg::No, Key::PrioPrefix),
    lo("rfc3164", HasArg::No, Key::Rfc3164),
    lo("rfc5424", HasArg::Optional, Key::Rfc5424),
    lo("size", HasArg::Required, Key::Short(b'S')),
    lo("msgid", HasArg::Required, Key::Msgid),
    lo("skip-empty", HasArg::No, Key::Short(b'e')),
    lo("sd-id", HasArg::Required, Key::SdId),
    lo("sd-param", HasArg::Required, Key::SdParam),
    lo("journald", HasArg::Optional, Key::Journald),
];

#[derive(Debug)]
enum GetoptError {
    InvalidShort(char),
    ShortNeedsArg(char),
    Unrecognized(String),
    Ambiguous(String, Vec<&'static str>),
    NoArgAllowed(&'static str),
    NeedsArg(&'static str),
}

/// GNU getopt_long with argument permutation: options are returned in argv
/// order, operands collect in `operands`, `--` ends option processing and
/// POSIXLY_CORRECT stops at the first operand.
struct Getopt<'a> {
    args: &'a [String],
    next: usize,
    cluster: Option<(usize, usize)>,
    operands: Vec<String>,
    only_operands: bool,
    posixly_correct: bool,
}

type OptItem = Result<(Key, Option<String>), GetoptError>;

impl<'a> Getopt<'a> {
    fn new(args: &'a [String], posixly_correct: bool) -> Self {
        Getopt {
            args,
            next: 0,
            cluster: None,
            operands: Vec::new(),
            only_operands: false,
            posixly_correct,
        }
    }

    fn next_opt(&mut self) -> Option<OptItem> {
        if let Some((ai, off)) = self.cluster {
            return Some(self.short_at(ai, off));
        }
        let args = self.args;
        while self.next < args.len() {
            let i = self.next;
            let a = &args[i];
            self.next += 1;
            if self.only_operands {
                self.operands.push(a.clone());
                continue;
            }
            if a == "--" {
                self.only_operands = true;
                continue;
            }
            if let Some(body) = a.strip_prefix("--") {
                return Some(self.long(body));
            }
            if a.len() > 1 && a.starts_with('-') {
                return Some(self.short_at(i, 1));
            }
            self.operands.push(a.clone());
            if self.posixly_correct {
                self.only_operands = true;
            }
        }
        None
    }

    fn short_at(&mut self, ai: usize, off: usize) -> OptItem {
        let args = self.args;
        let a = &args[ai];
        let c = a[off..].chars().next().unwrap_or('-');
        let after = off + c.len_utf8();
        let rest = &a[after..];
        self.cluster = if rest.is_empty() {
            None
        } else {
            Some((ai, after))
        };
        let spec = SHORTOPTS
            .iter()
            .find(|(b, _)| c.is_ascii() && *b == c as u8)
            .copied();
        let Some((b, has_arg)) = spec else {
            self.cluster = None;
            return Err(GetoptError::InvalidShort(c));
        };
        match has_arg {
            HasArg::No => Ok((Key::Short(b), None)),
            HasArg::Required => {
                self.cluster = None;
                if !rest.is_empty() {
                    Ok((Key::Short(b), Some(rest.to_string())))
                } else if self.next < args.len() {
                    let v = args[self.next].clone();
                    self.next += 1;
                    Ok((Key::Short(b), Some(v)))
                } else {
                    Err(GetoptError::ShortNeedsArg(c))
                }
            }
            HasArg::Optional => {
                self.cluster = None;
                Ok((Key::Short(b), (!rest.is_empty()).then(|| rest.to_string())))
            }
        }
    }

    fn long(&mut self, body: &str) -> OptItem {
        let (name, inline) = match body.find('=') {
            Some(eq) => (&body[..eq], Some(body[eq + 1..].to_string())),
            None => (body, None),
        };
        let opt = match LONGOPTS.iter().find(|o| o.name == name) {
            Some(o) => o,
            None => {
                let cands: Vec<&LongOpt> = LONGOPTS
                    .iter()
                    .filter(|o| o.name.starts_with(name))
                    .collect();
                match cands.len() {
                    0 => return Err(GetoptError::Unrecognized(format!("--{body}"))),
                    1 => cands[0],
                    _ => {
                        return Err(GetoptError::Ambiguous(
                            format!("--{body}"),
                            cands.iter().map(|o| o.name).collect(),
                        ))
                    }
                }
            }
        };
        match opt.has_arg {
            HasArg::No => match inline {
                Some(_) => Err(GetoptError::NoArgAllowed(opt.name)),
                None => Ok((opt.key, None)),
            },
            HasArg::Required => match inline {
                Some(v) => Ok((opt.key, Some(v))),
                None => {
                    let args = self.args;
                    if self.next < args.len() {
                        let v = args[self.next].clone();
                        self.next += 1;
                        Ok((opt.key, Some(v)))
                    } else {
                        Err(GetoptError::NeedsArg(opt.name))
                    }
                }
            },
            HasArg::Optional => Ok((opt.key, inline)),
        }
    }
}

fn getopt_message(ctx: &Ctx, e: &GetoptError) -> String {
    match e {
        GetoptError::InvalidShort(c) => argopt::invalid_option(ctx, &c.to_string()),
        GetoptError::ShortNeedsArg(c) => {
            argopt::short_option_requires_argument(ctx, &c.to_string())
        }
        GetoptError::Unrecognized(tok) => argopt::unrecognized_option(ctx, tok),
        GetoptError::Ambiguous(tok, cands) => {
            let list: Vec<String> = cands.iter().map(|n| format!("'--{n}'")).collect();
            argopt::ambiguous_option(ctx, tok, &list.join(" "))
        }
        GetoptError::NoArgAllowed(name) => argopt::option_no_argument(ctx, &format!("--{name}")),
        GetoptError::NeedsArg(name) => argopt::option_requires_argument(ctx, &format!("--{name}")),
    }
}

// ---------------------------------------------------------------------------
// Value parsers (pencode, strtoul_or_err, strtosize_or_err, structured data)
// ---------------------------------------------------------------------------

/// logger.c decode(): a leading digit means strtol() of the whole word, and
/// the number must equal one of the table values; otherwise a
/// case-insensitive name lookup.
fn decode(name: &str, table: &[(&str, i32)]) -> Option<i32> {
    let first = *name.as_bytes().first()?;
    if first.is_ascii_digit() {
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // strtol() into a long, then narrowed to the C int `num`.
        let num = name.parse::<i64>().ok()? as i32;
        return table.iter().any(|&(_, v)| v == num).then_some(num);
    }
    table
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, v)| v)
}

/// logger.c pencode(): `[facility.]level`, split at the FIRST dot; a missing
/// facility is `user`, and `kern` is remapped to `user` (logger.c:237-238).
fn pencode(ctx: &Ctx, s: &str) -> Result<i32, String> {
    let (facility, level_name) = match s.find('.') {
        Some(dot) => {
            let fac = &s[..dot];
            let f = decode(fac, FACILITY_NAMES).ok_or_else(|| {
                tr!(
                    ctx,
                    "command.logger.error.unknown_facility",
                    "unknown facility name: {name}",
                    name = fac
                )
            })?;
            (f, &s[dot + 1..])
        }
        None => (LOG_USER, s),
    };
    let level = decode(level_name, PRIORITY_NAMES).ok_or_else(|| {
        tr!(
            ctx,
            "command.logger.error.unknown_priority",
            "unknown priority name: {name}",
            name = level_name
        )
    })?;
    let facility = if facility == LOG_KERN {
        LOG_USER
    } else {
        facility
    };
    Ok((level & LOG_PRIMASK) | (facility & LOG_FACMASK))
}

#[derive(Debug, PartialEq, Eq)]
enum NumErr {
    /// EINVAL: no number, or trailing garbage.
    Invalid,
    /// ERANGE: negative or too large.
    Range,
}

fn is_c_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

/// util-linux ul_strtou64(str, 10) as strtoul_or_err() uses it: strtoimax()
/// first (a negative value is ERANGE), then strtoumax(); no digits or a
/// trailing character is EINVAL.
fn parse_u64_dec(s: &str) -> Result<u64, NumErr> {
    let t = s.trim_start_matches(is_c_space);
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let n = digits.bytes().take_while(u8::is_ascii_digit).count();
    let mut value: u128 = 0;
    let mut overflow = false;
    for b in digits[..n].bytes() {
        value = value * 10 + u128::from(b - b'0');
        if value > u128::from(u64::MAX) {
            overflow = true;
            value = u128::from(u64::MAX);
        }
    }
    if neg && n > 0 && (value != 0 || overflow) {
        return Err(NumErr::Range);
    }
    if overflow {
        return Err(NumErr::Range);
    }
    if n == 0 || n != digits.len() {
        return Err(NumErr::Invalid);
    }
    Ok(value as u64)
}

/// strtoumax(str, &end, 0): optional whitespace and sign, `0x` hex, leading
/// `0` octal, else decimal. Returns (value, end index, overflow); end == 0
/// means no conversion.
fn strtoumax0(s: &str) -> (u64, usize, bool) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i] as char) {
        i += 1;
    }
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let (base, mut j) = if b.get(i) == Some(&b'0')
        && matches!(b.get(i + 1), Some(b'x' | b'X'))
        && b.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
    {
        (16u32, i + 2)
    } else if b.get(i) == Some(&b'0') {
        (8, i)
    } else {
        (10, i)
    };
    let start = j;
    let mut value: u64 = 0;
    let mut overflow = false;
    while j < b.len() {
        let Some(d) = (b[j] as char).to_digit(base) else {
            break;
        };
        match value
            .checked_mul(u64::from(base))
            .and_then(|v| v.checked_add(u64::from(d)))
        {
            Some(v) => value = v,
            None => {
                overflow = true;
                value = u64::MAX;
            }
        }
        j += 1;
    }
    if j == start {
        return (0, 0, false);
    }
    (value, j, overflow)
}

/// `*(p + k)` over a NUL-terminated view of `b`.
fn byte_at(b: &[u8], i: usize) -> u8 {
    b.get(i).copied().unwrap_or(0)
}

fn scale_by_power(x: u64, base: u64, power: u32) -> Option<u64> {
    let mut v = x;
    for _ in 0..power {
        v = v.checked_mul(base)?;
    }
    Some(v)
}

/// util-linux parse_size() behind strtosize_or_err(): a number with an
/// optional K/M/G/T/P/E/Z/Y suffix (powers of 1024, `KiB` the same, `KB`
/// powers of 1000) and an optional decimal fraction before the suffix.
fn parse_size(s: &str) -> Result<u64, NumErr> {
    if s.is_empty() {
        return Err(NumErr::Invalid);
    }
    if s.trim_start_matches(is_c_space).starts_with('-') {
        return Err(NumErr::Invalid);
    }
    let (mut x, end, overflow) = strtoumax0(s);
    if end == 0 {
        return Err(NumErr::Invalid);
    }
    if overflow {
        return Err(NumErr::Range);
    }
    let b = s.as_bytes();
    if end == b.len() {
        return Ok(x);
    }
    let mut p = end;
    let mut frac: u64 = 0;
    let mut frac_zeros = 0u32;
    let mut base = 1024u64;
    loop {
        if byte_at(b, p + 1) == b'i'
            && matches!(byte_at(b, p + 2), b'B' | b'b')
            && byte_at(b, p + 3) == 0
        {
            base = 1024;
        } else if matches!(byte_at(b, p + 1), b'B' | b'b') && byte_at(b, p + 2) == 0 {
            base = 1000;
        } else if byte_at(b, p + 1) != 0 {
            if frac == 0 && byte_at(b, p) == b'.' {
                let mut q = p + 1;
                while b.get(q) == Some(&b'0') {
                    frac_zeros += 1;
                    q += 1;
                }
                let fend;
                if b.get(q).is_some_and(u8::is_ascii_digit) {
                    let (f, e, ovf) = strtoumax0(&s[q..]);
                    if e == 0 || ovf {
                        return Err(if ovf { NumErr::Range } else { NumErr::Invalid });
                    }
                    frac = f;
                    fend = q + e;
                } else {
                    fend = q;
                }
                if frac != 0 && fend >= b.len() {
                    return Err(NumErr::Invalid);
                }
                p = fend;
                continue;
            }
            return Err(NumErr::Invalid);
        }
        break;
    }
    const SUF: &[u8] = b"KMGTPEZY";
    const SUF2: &[u8] = b"kmgtpezy";
    let c = b.get(p).copied().unwrap_or(0);
    let pwr = match SUF.iter().position(|&s| s == c) {
        Some(k) => k as u32 + 1,
        None => match SUF2.iter().position(|&s| s == c) {
            Some(k) => k as u32 + 1,
            None => return Err(NumErr::Invalid),
        },
    };
    x = scale_by_power(x, base, pwr).ok_or(NumErr::Range)?;
    if frac != 0 {
        let frac_base = scale_by_power(1, base, pwr).ok_or(NumErr::Range)?;
        let mut frac_div: u64 = 10;
        while frac_div < frac {
            frac_div = frac_div.saturating_mul(10);
        }
        for _ in 0..frac_zeros {
            frac_div = frac_div.saturating_mul(10);
        }
        let mut frac_poz: u64 = 1;
        loop {
            let seg = frac % 10;
            let seg_div = frac_div / frac_poz.max(1);
            frac /= 10;
            if seg != 0 && seg_div / seg != 0 {
                x = x.saturating_add(frac_base / (seg_div / seg));
            }
            frac_poz = frac_poz.saturating_mul(10);
            if frac == 0 {
                break;
            }
        }
    }
    Ok(x)
}

/// util-linux ul_strchr_escaped(): the first `c` not escaped by a backslash.
fn strchr_escaped(b: &[u8], from: usize, c: u8) -> Option<usize> {
    let mut esc = false;
    let mut i = from;
    while i < b.len() {
        let x = b[i];
        if !esc && x == b'\\' {
            esc = true;
            i += 1;
            continue;
        }
        if x == c && (!esc || c == b'\\') {
            return Some(i);
        }
        esc = false;
        i += 1;
    }
    None
}

fn find_byte(b: &[u8], from: usize, c: u8) -> Option<usize> {
    if from >= b.len() {
        return None;
    }
    b[from..].iter().position(|&x| x == c).map(|k| k + from)
}

/// logger.c valid_structured_data_param(): `name="value"` with `]` escaped
/// and `\` only in front of `[]"\`.
fn valid_sd_param(s: &str) -> bool {
    let b = s.as_bytes();
    let (Some(eq), Some(qm1)) = (find_byte(b, 0, b'='), find_byte(b, 0, b'"')) else {
        return false;
    };
    let Some(qm2) = strchr_escaped(b, qm1 + 1, b'"') else {
        return false;
    };
    let mut i = qm1 + 1;
    while i < b.len() {
        let Some(p) = find_byte(b, i, b']') else {
            break;
        };
        if p > qm2 || Some(p) == strchr_escaped(b, i, b']') {
            return false;
        }
        i = p + 1;
    }
    let mut i = qm1 + 1;
    while i < b.len() {
        let Some(p) = find_byte(b, i, b'\\') else {
            break;
        };
        // strchr("[]\"\\", c) also matches the terminating NUL.
        match b.get(p + 1) {
            None | Some(b'[' | b']' | b'"' | b'\\') => {}
            Some(_) => return false,
        }
        i = p + 1;
        if b.get(i) == Some(&b'\\') {
            i += 1;
        }
    }
    eq > 0 && eq < qm1 && eq + 1 == qm1 && qm1 < qm2 && qm2 + 1 == b.len()
}

/// logger.c valid_structured_data_id(): `name@<digits>[.<digits>...]`, or one
/// of the standardized `timeQuality`/`origin`/`meta`.
fn valid_sd_id(s: &str) -> bool {
    let b = s.as_bytes();
    let at = find_byte(b, 0, b'@');
    if at.is_none() && matches!(s, "timeQuality" | "origin" | "meta") {
        return true;
    }
    let Some(at) = at else {
        return false;
    };
    if at == 0 || at + 1 >= b.len() {
        return false;
    }
    let mut p = at + 1;
    while p < b.len() {
        let mut e = p;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > p && e == b.len() {
            break;
        }
        if e == p || b.get(e) != Some(&b'.') || e + 1 >= b.len() {
            return false;
        }
        p = e + 1;
    }
    for &c in &b[..at] {
        if matches!(c, b'[' | b'=' | b'"' | b'@') {
            return false;
        }
        if c == b' ' || c == b'\t' || c.is_ascii_control() {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Clock, host and identity (TEST_LOGGER hooks under cfg(test))
// ---------------------------------------------------------------------------

// w32tm /query /status places the leap indicator and stratum before
// precision, root delay and dispersion. The labels depend on the UI language.
// RFC 5905 root distance is dispersion + half of the round-trip delay.
#[cfg(any(windows, test))]
fn root_distance(status: &str) -> Option<u64> {
    let mut fields = status.lines().filter(|s| !s.trim().is_empty()).map(|s| {
        s.split_once(':')
            .and_then(|(_, v)| v.split_whitespace().next())
    });
    let leap = fields.next()??.parse::<u8>().ok()?;
    let stratum = fields.next()??.parse::<u8>().ok()?;
    if leap > 2 || !(1..=15).contains(&stratum) {
        return None;
    }
    fields.next()??;
    let seconds = |v: &str| {
        let n = v.strip_suffix('s')?.replace(',', ".").parse::<f64>().ok()?;
        (n.is_finite() && n >= 0.0).then_some(n)
    };
    let delay = seconds(fields.next()??)?;
    let dispersion = seconds(fields.next()??)?;
    let us = ((delay / 2.0 + dispersion) * 1_000_000.0).ceil();
    (us <= u32::MAX as f64).then_some(us as u64)
}

#[cfg(all(windows, not(test)))]
fn clock_accuracy() -> Option<u64> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    unsafe extern "system" {
        fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32;
    }
    let mut buf = [0; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let exe = std::path::PathBuf::from(String::from_utf16(&buf[..len]).ok()?).join("w32tm.exe");
    let mut child = Command::new(exe)
        .args(["/query", "/status"])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed().as_millis() < 500 => {
                std::thread::sleep(std::time::Duration::from_millis(5))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    root_distance(&String::from_utf8_lossy(&output.stdout))
}
#[cfg(any(not(windows), test))]
fn clock_accuracy() -> Option<u64> {
    None
}

fn time_quality(accuracy: Option<u64>) -> Vec<String> {
    let mut params = vec!["tzKnown=\"1\"".to_string()];
    if let Some(us) = accuracy {
        params.push("isSynced=\"1\"".to_string());
        params.push(format!("syncAccuracy=\"{us}\""));
    } else {
        params.push("isSynced=\"0\"".to_string());
    }
    params
}

struct Stamp {
    secs: i64,
    micros: u32,
    offset_min: i32,
}

#[cfg_attr(not(test), allow(unused_variables))]
fn now_stamp(ctx: &Ctx) -> Stamp {
    #[cfg(test)]
    {
        // logger.c TEST_LOGGER: LOGGER_TEST_TIMEOFDAY="sec.usec" (UTC).
        if let Some(v) = ctx.env.get("LOGGER_TEST_TIMEOFDAY") {
            let v = v.to_string_lossy().into_owned();
            if let Some((s, u)) = v.split_once('.') {
                if let (Ok(secs), Ok(micros)) = (s.parse::<i64>(), u.parse::<u32>()) {
                    return Stamp {
                        secs,
                        micros,
                        offset_min: 0,
                    };
                }
            }
        }
    }
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Stamp {
        secs: d.as_secs() as i64,
        micros: d.subsec_micros(),
        offset_min: win32::local_offset_minutes(),
    }
}

#[cfg_attr(not(test), allow(unused_variables))]
fn hostname(ctx: &Ctx) -> Option<String> {
    #[cfg(test)]
    {
        if let Some(v) = ctx.env.get("LOGGER_TEST_HOSTNAME") {
            return Some(v.to_string_lossy().into_owned());
        }
    }
    win32_env_get(ctx.env, "COMPUTERNAME")
        .or_else(|| win32_env_get(ctx.env, "HOSTNAME"))
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
}

#[cfg_attr(not(test), allow(unused_variables))]
fn getpid(ctx: &Ctx) -> i32 {
    #[cfg(test)]
    {
        if let Some(v) = ctx.env.get("LOGGER_TEST_GETPID") {
            if let Ok(pid) = v.to_string_lossy().parse::<u32>() {
                return pid as i32;
            }
        }
    }
    std::process::id() as i32
}

/// logger_open(): the tag defaults to the login name, then "<someone>".
fn login_name(ctx: &Ctx) -> String {
    win32_env_get(ctx.env, "USERNAME")
        .or_else(|| win32_env_get(ctx.env, "USER"))
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "<someone>".to_string())
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

/// Local calendar fields: (year, month, day, hour, minute, second).
fn local_fields(st: &Stamp) -> (i64, u32, u32, i64, i64, i64) {
    let local = st.secs + i64::from(st.offset_min) * 60;
    let days = local.div_euclid(86400);
    let rem = local.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// rfc3164_current_time(): "Mmm dd hh:mm:ss" with a space-padded day.
fn rfc3164_time(st: &Stamp) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (_, m, d, hh, mm, ss) = local_fields(st);
    let mon = MONTHS[(m.saturating_sub(1) as usize).min(11)];
    format!("{mon} {d:2} {hh:02}:{mm:02}:{ss:02}")
}

/// syslog_rfc5424_header() time: "%Y-%m-%dT%H:%M:%S.%06u" plus the %z
/// offset patched to RFC 3339's "+hh:mm".
fn rfc5424_time(st: &Stamp) -> String {
    let (y, m, d, hh, mm, ss) = local_fields(st);
    let sign = if st.offset_min < 0 { '-' } else { '+' };
    let off = st.offset_min.abs();
    format!(
        "{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.{:06}{sign}{:02}:{:02}",
        st.micros,
        off / 60,
        off % 60
    )
}

/// `%.Ns`: at most `n` bytes, never splitting a UTF-8 sequence.
fn truncate_bytes(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut end = n;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

// ---------------------------------------------------------------------------
// Destinations
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win32 {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    #[allow(dead_code)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct TimeZoneInfo {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTimeWin,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTimeWin,
        daylight_bias: i32,
    }

    // date.rs declares GetTimeZoneInformation over its own struct copy.
    #[allow(clashing_extern_declarations)]
    #[link(name = "kernel32")]
    extern "system" {
        fn OutputDebugStringW(lpOutputString: *const u16);
        fn GetTimeZoneInformation(lpTimeZoneInformation: *mut TimeZoneInfo) -> u32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegisterEventSourceW(lpUNCServerName: *const u16, lpSourceName: *const u16) -> isize;
        fn DeregisterEventSource(hEventLog: isize) -> i32;
        fn ReportEventW(
            hEventLog: isize,
            wType: u16,
            wCategory: u16,
            dwEventID: u32,
            lpUserSid: *const u8,
            wNumStrings: u16,
            dwDataSize: u32,
            lpStrings: *const *const u16,
            lpRawData: *const u8,
        ) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    pub fn write_local_log(rendered: &str, severity: i32) -> bool {
        let wtext = to_wide(rendered);
        unsafe { OutputDebugStringW(wtext.as_ptr()) };
        let wsrc = to_wide("WinuxCmd");
        let h = unsafe { RegisterEventSourceW(std::ptr::null(), wsrc.as_ptr()) };
        if h == 0 {
            return false;
        }
        let ev_type: u16 = if severity <= 3 {
            0x0001 // EVENTLOG_ERROR_TYPE
        } else if severity == 4 {
            0x0002 // EVENTLOG_WARNING_TYPE
        } else {
            0x0004 // EVENTLOG_INFORMATION_TYPE
        };
        let ptr = wtext.as_ptr();
        let ok = unsafe {
            ReportEventW(
                h,
                ev_type,
                0,
                0,
                std::ptr::null(),
                1,
                0,
                &ptr,
                std::ptr::null(),
            )
        };
        unsafe { DeregisterEventSource(h) };
        ok != 0
    }

    /// Minutes east of UTC in effect now (Bias plus the standard/daylight
    /// bias GetTimeZoneInformation reports as current).
    pub fn local_offset_minutes() -> i32 {
        let mut tzi = unsafe { std::mem::zeroed::<TimeZoneInfo>() };
        let id = unsafe { GetTimeZoneInformation(&mut tzi) };
        let bias = match id {
            1 => tzi.bias + tzi.standard_bias,
            2 => tzi.bias + tzi.daylight_bias,
            _ => tzi.bias,
        };
        -bias
    }
}

#[cfg(not(windows))]
mod win32 {
    pub fn write_local_log(_rendered: &str, _severity: i32) -> bool {
        true
    }

    pub fn local_offset_minutes() -> i32 {
        0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Proto {
    Local,
    Rfc3164,
    Rfc5424,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SockType {
    Any,
    Udp,
    Tcp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SocketErrors {
    Off,
    On,
    Auto,
}

struct SdElement {
    id: String,
    params: Vec<String>,
}

enum Conn {
    Udp(UdpSocket),
    Tcp(TcpStream),
}

struct Remote {
    server: String,
    port: Option<String>,
    sock_type: SockType,
    conn: Conn,
    tcp: bool,
}

impl Remote {
    fn send(&mut self, frame: &[u8]) -> std::io::Result<()> {
        match &mut self.conn {
            Conn::Udp(s) => s.send(frame).map(|_| ()),
            Conn::Tcp(s) => s.write_all(frame),
        }
    }

    /// logger_reopen(): a failed reconnect is fatal like the first open.
    fn reopen(&mut self, ctx: &Ctx) -> Result<(), String> {
        *self = inet_socket(ctx, &self.server, self.port.as_deref(), self.sock_type)?;
        Ok(())
    }
}

/// Map a numeric or well-known syslog service to its port (getaddrinfo's
/// service lookup: `syslog` is 514/udp, `syslog-conn` 601).
fn service_port(port: &str, tcp: bool) -> Option<u16> {
    if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
        return port.parse::<u16>().ok();
    }
    match (port, tcp) {
        ("syslog", false) => Some(514),
        ("syslog-conn", _) => Some(601),
        _ => None,
    }
}

fn resolve(ctx: &Ctx, server: &str, port: &str, tcp: bool) -> Result<SocketAddr, String> {
    let fail = |reason: &str| {
        tr!(
            ctx,
            "command.logger.error.resolve_failed",
            "failed to resolve name {server} port {port}: {reason}",
            server = server,
            port = port,
            reason = reason
        )
    };
    let Some(num) = service_port(port, tcp) else {
        return Err(fail("Servname not supported for ai_socktype"));
    };
    match (server, num).to_socket_addrs() {
        Ok(mut addrs) => addrs
            .next()
            .ok_or_else(|| fail("Name or service not known")),
        Err(_) => Err(fail("Name or service not known")),
    }
}

fn udp_connect(addr: SocketAddr) -> std::io::Result<UdpSocket> {
    let local: SocketAddr = if addr.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let sock = UdpSocket::bind(local)?;
    sock.connect(addr)?;
    Ok(sock)
}

/// logger.c inet_socket(): UDP first (default port `syslog`), then TCP
/// (default port `syslog-conn`), restricted by `-d`/`-T`; a name that does
/// not resolve is fatal at once, a socket that does not connect falls
/// through to the next type and finally "failed to connect".
fn inet_socket(
    ctx: &Ctx,
    server: &str,
    port: Option<&str>,
    sock_type: SockType,
) -> Result<Remote, String> {
    let mut label = String::new();
    for tcp in [false, true] {
        if matches!(
            (tcp, sock_type),
            (false, SockType::Tcp) | (true, SockType::Udp)
        ) {
            continue;
        }
        let p = port.unwrap_or(if tcp { "syslog-conn" } else { "syslog" });
        label = p.to_string();
        let addr = resolve(ctx, server, p, tcp)?;
        let conn = if tcp {
            TcpStream::connect(addr).map(Conn::Tcp)
        } else {
            udp_connect(addr).map(Conn::Udp)
        };
        if let Ok(conn) = conn {
            return Ok(Remote {
                server: server.to_string(),
                port: port.map(str::to_string),
                sock_type,
                conn,
                tcp,
            });
        }
    }
    Err(tr!(
        ctx,
        "command.logger.error.connect_failed",
        "failed to connect to {server} port {port}",
        server = server,
        port = label
    ))
}

fn net_reason(e: &std::io::Error) -> &'static str {
    match e.kind() {
        ErrorKind::ConnectionRefused => "Connection refused",
        ErrorKind::ConnectionReset => "Connection reset by peer",
        ErrorKind::ConnectionAborted => "Software caused connection abort",
        ErrorKind::BrokenPipe => "Broken pipe",
        ErrorKind::NotConnected => "Transport endpoint is not connected",
        ErrorKind::TimedOut => "Connection timed out",
        _ => "Input/output error",
    }
}

// ---------------------------------------------------------------------------
// The logger control block (struct logger_ctl)
// ---------------------------------------------------------------------------

enum LogErr {
    Fatal(String),
    Io(std::io::Error),
}

impl From<std::io::Error> for LogErr {
    fn from(e: std::io::Error) -> Self {
        LogErr::Io(e)
    }
}

struct Logger {
    pri: i32,
    pid: i32,
    tag: Option<String>,
    msgid: Option<String>,
    server: Option<String>,
    port: Option<String>,
    sock_type: SockType,
    max_size: u64,
    user_sd: Vec<SdElement>,
    reserved_sd: Vec<SdElement>,
    proto: Option<Proto>,
    unix_socket_errors: bool,
    noact: bool,
    prio_prefix: bool,
    stderr: bool,
    rfc5424_time: bool,
    rfc5424_tq: bool,
    rfc5424_host: bool,
    skip_empty: bool,
    octet_count: bool,
    remote: Option<Remote>,
    status: u32,
}

impl Logger {
    fn new() -> Self {
        Logger {
            pri: DEFAULT_PRIORITY,
            pid: 0,
            tag: None,
            msgid: None,
            server: None,
            port: None,
            sock_type: SockType::Any,
            max_size: DEFAULT_MAX_SIZE,
            user_sd: Vec::new(),
            reserved_sd: Vec::new(),
            proto: None,
            unix_socket_errors: false,
            noact: false,
            prio_prefix: false,
            stderr: false,
            rfc5424_time: true,
            rfc5424_tq: true,
            rfc5424_host: true,
            skip_empty: false,
            octet_count: false,
            remote: None,
            status: 0,
        }
    }

    /// logger.c parse_rfc5424_flags(): strtok on ',' (empty tokens skipped).
    fn parse_rfc5424_flags(
        &mut self,
        ctx: &Ctx,
        s: &str,
        err: &mut dyn Write,
    ) -> std::io::Result<()> {
        for tok in s.split(',').filter(|t| !t.is_empty()) {
            match tok {
                "notime" => {
                    self.rfc5424_time = false;
                    self.rfc5424_tq = false;
                }
                "notq" => self.rfc5424_tq = false,
                "nohost" => self.rfc5424_host = false,
                _ => writeln!(
                    err,
                    "logger: {}",
                    tr!(
                        ctx,
                        "command.logger.warning.unknown_rfc5424_flag",
                        "ignoring unknown option argument: {arg}",
                        arg = tok
                    )
                )?,
            }
        }
        Ok(())
    }

    /// generate_syslog_header() for the selected protocol.
    fn header(&mut self, ctx: &Ctx) -> Result<String, LogErr> {
        let tag = self.tag.clone().unwrap_or_default();
        let pid = if self.pid != 0 {
            format!("[{}]", self.pid)
        } else {
            String::new()
        };
        match self.proto.unwrap_or(Proto::Local) {
            Proto::Local => Ok(format!(
                "<{}>{} {}{}: ",
                self.pri,
                rfc3164_time(&now_stamp(ctx)),
                tag,
                pid
            )),
            Proto::Rfc3164 => {
                let host = match hostname(ctx) {
                    Some(h) => match h.find('.') {
                        Some(dot) => h[..dot].to_string(),
                        None => h,
                    },
                    None => NILVALUE.to_string(),
                };
                let time = rfc3164_time(&now_stamp(ctx));
                Ok(format!(
                    "<{}>{} {} {}{}: ",
                    self.pri,
                    truncate_bytes(&time, 15),
                    host,
                    truncate_bytes(&tag, 200),
                    pid
                ))
            }
            Proto::Rfc5424 => {
                let time = if self.rfc5424_time {
                    rfc5424_time(&now_stamp(ctx))
                } else {
                    NILVALUE.to_string()
                };
                let host = if self.rfc5424_host {
                    let h = hostname(ctx).unwrap_or_else(|| NILVALUE.to_string());
                    if h.len() > 255 {
                        return Err(LogErr::Fatal(tr!(
                            ctx,
                            "command.logger.error.hostname_too_long",
                            "hostname '{host}' is too long",
                            host = h
                        )));
                    }
                    h
                } else {
                    NILVALUE.to_string()
                };
                if tag.len() > 48 {
                    return Err(LogErr::Fatal(tr!(
                        ctx,
                        "command.logger.error.tag_too_long",
                        "tag '{tag}' is too long",
                        tag = tag
                    )));
                }
                let procid = if self.pid != 0 {
                    self.pid.to_string()
                } else {
                    NILVALUE.to_string()
                };
                if self.rfc5424_tq && !self.reserved_sd.iter().any(|e| e.id == "timeQuality") {
                    self.reserved_sd.push(SdElement {
                        id: "timeQuality".to_string(),
                        params: time_quality(clock_accuracy()),
                    });
                }
                let mut sd = String::new();
                for e in self.reserved_sd.iter().chain(self.user_sd.iter()) {
                    if e.params.is_empty() {
                        continue;
                    }
                    sd.push('[');
                    sd.push_str(&e.id);
                    sd.push(' ');
                    sd.push_str(&e.params.join(" "));
                    sd.push(']');
                }
                if sd.is_empty() {
                    sd.push_str(NILVALUE);
                }
                let msgid = self.msgid.as_deref().unwrap_or(NILVALUE);
                Ok(format!(
                    "<{}>1 {} {} {} {} {} {} ",
                    self.pri, time, host, tag, procid, msgid, sd
                ))
            }
        }
    }

    /// logger.c write_output(): `[octets ]header message` to the destination,
    /// and the same bytes newline-terminated to stderr with `-s`.
    fn write_output(
        &mut self,
        ctx: &Ctx,
        hdr: &str,
        msg: &[u8],
        err: &mut dyn Write,
    ) -> Result<(), LogErr> {
        let octet = self
            .octet_count
            .then(|| format!("{} ", hdr.len() + msg.len()));
        let mut tcp_newline = false;
        if !self.noact {
            if let Some(remote) = self.remote.as_mut() {
                let mut frame = Vec::with_capacity(hdr.len() + msg.len() + 16);
                if let Some(o) = &octet {
                    frame.extend_from_slice(o.as_bytes());
                }
                frame.extend_from_slice(hdr.as_bytes());
                frame.extend_from_slice(msg);
                if remote.tcp && !self.octet_count {
                    frame.push(b'\n');
                    tcp_newline = true;
                }
                if remote.send(&frame).is_err() {
                    remote.reopen(ctx).map_err(LogErr::Fatal)?;
                    if let Err(e) = remote.send(&frame) {
                        writeln!(
                            err,
                            "logger: {}: {}",
                            tr!(
                                ctx,
                                "command.logger.warning.send_failed",
                                "send message failed"
                            ),
                            net_reason(&e)
                        )?;
                    }
                }
            } else {
                let pid = if self.pid != 0 {
                    format!("[{}]", self.pid)
                } else {
                    String::new()
                };
                let text = format!(
                    "{}{}: {}",
                    self.tag.as_deref().unwrap_or(""),
                    pid,
                    String::from_utf8_lossy(msg)
                );
                if !win32::write_local_log(&text, self.pri & LOG_PRIMASK) && self.unix_socket_errors
                {
                    self.status = 1;
                }
            }
        }
        if self.stderr {
            if let Some(o) = &octet {
                err.write_all(o.as_bytes())?;
            }
            err.write_all(hdr.as_bytes())?;
            err.write_all(msg)?;
            // write_output() appends "\n" unless the last iovec already
            // starts with one (the TCP terminator, or a message that does).
            if tcp_newline || msg.first() != Some(&b'\n') {
                err.write_all(b"\n")?;
            }
            // A host may supply a buffered stderr. Publish the frame before
            // waiting for another input line, including in --no-act mode.
            err.flush()?;
        }
        Ok(())
    }

    /// logger.c logger_command_line(): words are packed into messages of at
    /// most `max_size` bytes under ONE header; a word longer than that is
    /// truncated and sent on its own.
    fn command_line(
        &mut self,
        ctx: &Ctx,
        words: &[String],
        err: &mut dyn Write,
    ) -> Result<(), LogErr> {
        let hdr = self.header(ctx)?;
        let max = i128::from(self.max_size);
        let mut buf: Vec<u8> = Vec::new();
        for word in words {
            let w = word.as_bytes();
            let len = w.len() as i128;
            if max - 1 < buf.len() as i128 + len && !buf.is_empty() {
                self.write_output(ctx, &hdr, &buf, err)?;
                buf.clear();
            }
            if max < len {
                let cut = &w[..self.max_size as usize];
                self.write_output(ctx, &hdr, cut, err)?;
                continue;
            }
            if !buf.is_empty() {
                buf.push(b' ');
            }
            buf.extend_from_slice(w);
        }
        if !buf.is_empty() {
            self.write_output(ctx, &hdr, &buf, err)?;
        }
        Ok(())
    }

    /// logger.c logger_stdin(): one message per line (a line longer than
    /// `max_size` continues as further messages), each with a fresh header,
    /// read and written incrementally.
    fn stdin_loop(
        &mut self,
        ctx: &Ctx,
        input: &mut dyn BufRead,
        err: &mut dyn Write,
    ) -> Result<(), LogErr> {
        let default_priority = self.pri;
        let max = self.max_size;
        let mut rd = ByteReader {
            inner: input,
            pending: None,
            done: false,
        };
        let mut c = rd.getc();
        while let Some(first) = c {
            let mut buf: Vec<u8> = Vec::new();
            let mut cur = Some(first);
            if self.prio_prefix && first == b'<' {
                let mut pri: u64 = 0;
                buf.push(b'<');
                loop {
                    cur = rd.getc();
                    match cur {
                        Some(d) if d.is_ascii_digit() && pri <= 191 => {
                            buf.push(d);
                            pri = pri * 10 + u64::from(d - b'0');
                        }
                        _ => break,
                    }
                }
                if let Some(x) = cur {
                    if x != b'\n' {
                        buf.push(x);
                    }
                }
                if cur == Some(b'>') && pri <= 191 {
                    // valid RFC PRI values (logger.c:1016-1021)
                    buf.clear();
                    let mut p = pri as i32;
                    if p & LOG_FACMASK == 0 {
                        p |= default_priority & LOG_FACMASK;
                    }
                    self.pri = p;
                } else {
                    self.pri = default_priority;
                }
                if matches!(cur, Some(x) if x != b'\n') {
                    cur = rd.getc();
                }
            }
            // An invalid PRI is ordinary message text. Emit full frames
            // already read by the prefix parser and keep the last chunk
            // for the normal loop, which may fill it from the same line.
            if max == 0 {
                buf.clear();
            } else if buf.len() as u64 > max {
                let size = max as usize;
                let end = (buf.len() - 1) / size * size;
                for frame in buf[..end].chunks_exact(size) {
                    let hdr = self.header(ctx)?;
                    self.write_output(ctx, &hdr, frame, err)?;
                }
                buf.drain(..end);
            }
            while let Some(x) = cur {
                if x == b'\n' || buf.len() as u64 >= max {
                    break;
                }
                buf.push(x);
                cur = rd.getc();
            }
            if !buf.is_empty() || !self.skip_empty {
                let hdr = self.header(ctx)?;
                self.write_output(ctx, &hdr, &buf, err)?;
            }
            if max == 0 {
                // Windows subset: upstream never advances here (see the
                // module notes); drain the line so input is consumed.
                while let Some(x) = cur {
                    if x == b'\n' {
                        break;
                    }
                    cur = rd.getc();
                }
            }
            if cur == Some(b'\n') {
                cur = rd.getc();
            }
            c = cur;
        }
        Ok(())
    }
}

/// getchar() over the injected reader, with a CR that ends a line folded
/// into the LF. A read error ends the input like EOF (logger.c checks no
/// ferror on stdin).
struct ByteReader<'r> {
    inner: &'r mut dyn BufRead,
    pending: Option<u8>,
    done: bool,
}

impl ByteReader<'_> {
    fn raw(&mut self) -> Option<u8> {
        if let Some(b) = self.pending.take() {
            return Some(b);
        }
        if self.done {
            return None;
        }
        loop {
            let next = match self.inner.fill_buf() {
                Ok(buf) => buf.first().copied(),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => None,
            };
            return match next {
                Some(b) => {
                    self.inner.consume(1);
                    Some(b)
                }
                None => {
                    self.done = true;
                    None
                }
            };
        }
    }

    fn getc(&mut self) -> Option<u8> {
        let b = self.raw();
        if b == Some(b'\r') {
            match self.raw() {
                Some(b'\n') => return Some(b'\n'),
                other => self.pending = other,
            }
        }
        b
    }
}

/// `-f FILE` (logger.c freopen()s stdin at option time). freopen() of a
/// directory succeeds on Linux and the read ends at once; Windows cannot
/// open a directory as a file, so a directory is an empty input.
fn open_input(ctx: &Ctx, path: &str) -> std::io::Result<Box<dyn Read>> {
    let resolved = fsutil::resolve(ctx, path);
    if std::fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
        return Ok(Box::new(std::io::empty()));
    }
    fsutil::open_read_operand(ctx, path)
}

fn fail(io: &mut Io, msg: &str) -> CmdResult {
    writeln!(io.stderr, "logger: {msg}")?;
    Ok(1)
}

pub fn logger_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    let mut lg = Logger::new();
    let mut socket_errors = SocketErrors::Auto;
    let mut file: Option<Box<dyn Read>> = None;
    let mut parser = Getopt::new(&argv, posixly_correct);

    while let Some(item) = parser.next_opt() {
        let (key, value) = match item {
            Ok(kv) => kv,
            Err(e) => {
                let msg = getopt_message(ctx, &e);
                usage_error(ctx, io, "logger", &msg)?;
                return Ok(1);
            }
        };
        match key {
            Key::Short(b'f') => {
                let path = value.unwrap_or_default();
                match open_input(ctx, &path) {
                    Ok(r) => file = Some(r),
                    Err(e) => {
                        let msg = tr!(
                            ctx,
                            "command.logger.error.open_file",
                            "file {file}: {reason}",
                            file = path,
                            reason = fsutil::reason(&e)
                        );
                        return fail(io, &msg);
                    }
                }
            }
            Key::Short(b'e') => lg.skip_empty = true,
            Key::Short(b'i') => lg.pid = getpid(ctx),
            Key::Id => match value {
                Some(v) => match parse_u64_dec(&v) {
                    // pid_t is a C int: the value narrows like logger.c's
                    // assignment (`--id=4294967295` logs "[-1]").
                    Ok(n) => lg.pid = n as i32,
                    Err(NumErr::Invalid) => {
                        let msg = tr!(
                            ctx,
                            "command.logger.error.parse_id",
                            "failed to parse id: '{value}'",
                            value = v
                        );
                        return fail(io, &msg);
                    }
                    Err(NumErr::Range) => {
                        let msg = tr!(
                            ctx,
                            "command.logger.error.parse_id_range",
                            "failed to parse id: '{value}': Numerical result out of range",
                            value = v
                        );
                        return fail(io, &msg);
                    }
                },
                None => lg.pid = getpid(ctx),
            },
            Key::Short(b'p') => match pencode(ctx, &value.unwrap_or_default()) {
                Ok(p) => lg.pri = p,
                Err(msg) => return fail(io, &msg),
            },
            Key::Short(b's') => lg.stderr = true,
            Key::Short(b't') => lg.tag = value,
            Key::Short(b'u') => {
                let msg = tr!(
                    ctx,
                    "command.logger.error.unix_socket_unsupported",
                    "unix sockets are not supported on Windows"
                );
                return fail(io, &msg);
            }
            Key::Short(b'S') => {
                let v = value.unwrap_or_default();
                match parse_size(&v) {
                    Ok(n) => lg.max_size = n,
                    Err(e) => {
                        let reason = if e == NumErr::Range {
                            "Numerical result out of range"
                        } else {
                            "Invalid argument"
                        };
                        let msg = tr!(
                            ctx,
                            "command.logger.error.parse_size",
                            "failed to parse message size: '{value}': {reason}",
                            value = v,
                            reason = reason
                        );
                        return fail(io, &msg);
                    }
                }
            }
            Key::Short(b'd') => lg.sock_type = SockType::Udp,
            Key::Short(b'T') => lg.sock_type = SockType::Tcp,
            Key::Short(b'n') => lg.server = value,
            Key::Short(b'P') => lg.port = value,
            Key::OctetCount => lg.octet_count = true,
            Key::PrioPrefix => lg.prio_prefix = true,
            Key::Rfc3164 => lg.proto = Some(Proto::Rfc3164),
            Key::Rfc5424 => {
                lg.proto = Some(Proto::Rfc5424);
                if let Some(v) = value {
                    lg.parse_rfc5424_flags(ctx, &v, io.stderr)?;
                }
            }
            Key::Msgid => {
                let v = value.unwrap_or_default();
                if v.contains(' ') {
                    let msg = tr!(
                        ctx,
                        "command.logger.error.msgid_space",
                        "--msgid cannot contain space"
                    );
                    return fail(io, &msg);
                }
                lg.msgid = Some(v);
            }
            Key::Journald => {
                let msg = tr!(
                    ctx,
                    "command.logger.error.journald_unsupported",
                    "--journald is not supported on Windows"
                );
                return fail(io, &msg);
            }
            Key::SocketErrors => {
                let v = value.unwrap_or_default();
                socket_errors = match v.as_str() {
                    "off" => SocketErrors::Off,
                    "on" => SocketErrors::On,
                    "auto" => SocketErrors::Auto,
                    _ => {
                        writeln!(
                            io.stderr,
                            "logger: {}",
                            tr!(
                                ctx,
                                "command.logger.warning.socket_errors_invalid",
                                "invalid argument: {value}: using automatic errors",
                                value = v
                            )
                        )?;
                        SocketErrors::Auto
                    }
                };
            }
            Key::NoAct => lg.noact = true,
            Key::SdId => {
                let v = value.unwrap_or_default();
                if !valid_sd_id(&v) {
                    let msg = tr!(
                        ctx,
                        "command.logger.error.invalid_sd_id",
                        "invalid structured data ID: '{id}'",
                        id = v
                    );
                    return fail(io, &msg);
                }
                if lg.user_sd.iter().any(|e| e.id == v) {
                    let msg = tr!(
                        ctx,
                        "command.logger.error.sd_id_not_unique",
                        "structured data ID '{id}' is not unique",
                        id = v
                    );
                    return fail(io, &msg);
                }
                lg.user_sd.push(SdElement {
                    id: v,
                    params: Vec::new(),
                });
            }
            Key::SdParam => {
                let v = value.unwrap_or_default();
                if !valid_sd_param(&v) {
                    let msg = tr!(
                        ctx,
                        "command.logger.error.invalid_sd_param",
                        "invalid structured data parameter: '{param}'",
                        param = v
                    );
                    return fail(io, &msg);
                }
                match lg.user_sd.last_mut() {
                    Some(e) => e.params.push(v),
                    None => {
                        let msg = tr!(
                            ctx,
                            "command.logger.error.sd_param_without_id",
                            "--sd-id was not specified for --sd-param {param}",
                            param = v
                        );
                        return fail(io, &msg);
                    }
                }
            }
            Key::Short(b'V') => {
                io.stdout.write_all(LOGGER_VERSION.as_bytes())?;
                return Ok(0);
            }
            Key::Short(b'h') => {
                let help = i18n::text(ctx, "command.logger.usage", LOGGER_HELP);
                io.stdout.write_all(help.as_bytes())?;
                return Ok(0);
            }
            Key::Short(_) => {}
        }
    }
    let operands = std::mem::take(&mut parser.operands);

    if file.is_some() && !operands.is_empty() {
        // logger.c:1280-1281 (the warning's wording notwithstanding, the
        // command-line message is what gets logged).
        writeln!(
            io.stderr,
            "logger: {}",
            tr!(
                ctx,
                "command.logger.warning.file_and_message",
                "--file <file> and <message> are mutually exclusive, message is ignored"
            )
        )?;
    }
    // user overwrites built-in SD-ELEMENT (logger.c:1294)
    if lg.user_sd.iter().any(|e| e.id == "timeQuality") {
        lg.rfc5424_tq = false;
    }
    lg.unix_socket_errors = match socket_errors {
        SocketErrors::Off => false,
        SocketErrors::On => true,
        SocketErrors::Auto => lg.noact || lg.stderr,
    };

    // logger_open(): connect (even with --no-act), pick the default
    // protocol and tag.
    if let Some(server) = lg.server.clone() {
        match inet_socket(ctx, &server, lg.port.as_deref(), lg.sock_type) {
            Ok(remote) => lg.remote = Some(remote),
            Err(msg) => return fail(io, &msg),
        }
    }
    if lg.proto.is_none() {
        lg.proto = Some(if lg.server.is_some() {
            Proto::Rfc5424
        } else {
            Proto::Local
        });
    }
    if lg.tag.is_none() {
        lg.tag = Some(login_name(ctx));
    }

    let result = if !operands.is_empty() {
        lg.command_line(ctx, &operands, io.stderr)
    } else if let Some(f) = file {
        let mut reader = BufReader::new(f);
        lg.stdin_loop(ctx, &mut reader, io.stderr)
    } else {
        let mut reader = BufReader::new(&mut *io.stdin);
        lg.stdin_loop(ctx, &mut reader, io.stderr)
    };
    match result {
        Ok(()) => Ok(lg.status),
        Err(LogErr::Fatal(msg)) => fail(io, &msg),
        Err(LogErr::Io(e)) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    /// Scratch context with the TEST_LOGGER clock/host/pid hooks set:
    /// 1700000000 is 2023-11-14T22:13:20Z.
    fn fixture(tag: &str) -> ScratchCtx {
        let mut sb = ScratchCtx::new(tag);
        sb.env.set("LOGGER_TEST_TIMEOFDAY", "1700000000.012345");
        sb.env.set("LOGGER_TEST_HOSTNAME", "myhost.example.com");
        sb.env.set("LOGGER_TEST_GETPID", "4242");
        sb.env.set("USERNAME", "tester");
        sb
    }

    fn run(sb: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let ctx = sb.ctx();
        let mut h = MemIo::new(stdin);
        let rc = {
            let mut io = h.split();
            logger_cmd(&os(args), &mut io, &ctx).unwrap()
        };
        (rc, h.out(), h.err())
    }

    const TS: &str = "Nov 14 22:13:20";

    #[test]
    fn stderr_echo_is_the_local_syslog_line() {
        let sb = fixture("logger-local");
        let (rc, out, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "hello", "world"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "");
        assert_eq!(err, format!("<13>{TS} tg: hello world\n"));

        // the default tag is the login name
        let (_, _, err) = run(&sb, &["--no-act", "-s", "msg"], "");
        assert_eq!(err, format!("<13>{TS} tester: msg\n"));
        // an explicitly empty tag stays empty (ctl.tag = optarg)
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "", "msg"], "");
        assert_eq!(err, format!("<13>{TS} : msg\n"));
    }

    #[test]
    fn pid_forms() {
        let sb = fixture("logger-pid");
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-i", "hi"], "");
        assert_eq!(err, format!("<13>{TS} tg[4242]: hi\n"));
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "--id=777", "hi"], "");
        assert_eq!(err, format!("<13>{TS} tg[777]: hi\n"));
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "--id=0", "hi"], "");
        assert_eq!(err, format!("<13>{TS} tg: hi\n"));
        // optional_argument: a detached word is a message word
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "--id", "55", "hi"], "");
        assert_eq!(err, format!("<13>{TS} tg[4242]: 55 hi\n"));
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "--id=4294967295", "hi"],
            "",
        );
        assert_eq!(err, format!("<13>{TS} tg[-1]: hi\n"));
        let (rc, _, err) = run(&sb, &["--no-act", "-s", "--id=abc", "hi"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "logger: failed to parse id: 'abc'\n");
        let (rc, _, err) = run(&sb, &["--no-act", "-s", "--id=-5", "hi"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "logger: failed to parse id: '-5': Numerical result out of range\n"
        );
    }

    #[test]
    fn pencode_matches_util_linux() {
        let sb = fixture("logger-pencode");
        let ctx = sb.ctx();
        let ok = |s: &str| pencode(&ctx, s).unwrap();
        assert_eq!(ok("3"), 11); // bare level: user facility
        assert_eq!(ok("7"), 15);
        assert_eq!(ok("0"), 8);
        assert_eq!(ok("16"), 8); // "none" (INTERNAL_NOPRI) masks to 0
        assert_eq!(ok("USER.ERR"), 11); // strcasecmp
        assert_eq!(ok("kern.err"), 11); // kern is remapped to user
        assert_eq!(ok("0.3"), 11);
        assert_eq!(ok("8.3"), 11); // numeric facilities are shifted codes
        assert_eq!(ok("none"), 8);
        assert_eq!(ok("mark.info"), 198);
        assert_eq!(ok("security.info"), 38);
        assert_eq!(ok("Local0.Debug"), 135);
        assert_eq!(ok("184.7"), 191);
        assert_eq!(ok("007"), 15);
        assert_eq!(ok("LOCAL7.panic"), 184);
        let bad = |s: &str| pencode(&ctx, s).unwrap_err();
        assert_eq!(bad("13"), "unknown priority name: 13");
        assert_eq!(bad("1.3"), "unknown facility name: 1");
        // strchr() splits at the FIRST dot
        assert_eq!(bad("user.err.foo"), "unknown priority name: err.foo");
        assert_eq!(bad("user."), "unknown priority name: ");
        assert_eq!(bad(".err"), "unknown facility name: ");
        assert_eq!(bad("3x"), "unknown priority name: 3x");
        assert_eq!(bad("+1"), "unknown priority name: +1");

        let (rc, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "-p", "local3.warn", "m"],
            "",
        );
        assert_eq!(rc, 0);
        assert_eq!(err, format!("<156>{TS} tg: m\n"));
        let (rc, _, err) = run(&sb, &["-p", "bogus.info", "m"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "logger: unknown facility name: bogus\n");
    }

    fn with(extra: &[&'static str]) -> Vec<&'static str> {
        let mut v = vec!["--no-act", "-s", "-t", "tg"];
        v.extend_from_slice(extra);
        v
    }

    #[test]
    fn windows_clock_quality() {
        let ok="Leap Indicator: 0 (ok)\nStratum: 3 (secondary)\nPrecision: -23\nRoot Delay: 0.0080000s\nRoot Dispersion: 0.0010000s";
        assert_eq!(
            time_quality(root_distance(ok)),
            [
                r#"tzKnown="1""#,
                r#"isSynced="1""#,
                r#"syncAccuracy="5000""#
            ]
        );
        assert_eq!(root_distance(&ok.replace(": 0 (", ": 3 (")), None);
        assert_eq!(root_distance(&ok.replace(": 3 (", ": 0 (")), None);
        assert_eq!(root_distance("service unavailable"), None);
    }

    #[test]
    fn rfc5424_header_and_snips() {
        let sb = fixture("logger-5424");
        let tq = "[timeQuality tzKnown=\"1\" isSynced=\"0\"]";
        let (_, _, err) = run(&sb, &with(&["--rfc5424", "msg"]), "");
        assert_eq!(
            err,
            format!("<13>1 2023-11-14T22:13:20.012345+00:00 myhost.example.com tg - - {tq} msg\n")
        );
        let (_, _, err) = run(&sb, &with(&["--rfc5424=notime", "msg"]), "");
        assert_eq!(err, "<13>1 - myhost.example.com tg - - - msg\n");
        let (_, _, err) = run(&sb, &with(&["--rfc5424=notq", "msg"]), "");
        assert_eq!(
            err,
            "<13>1 2023-11-14T22:13:20.012345+00:00 myhost.example.com tg - - - msg\n"
        );
        let (_, _, err) = run(&sb, &with(&["--rfc5424=notq,nohost,bogus", "msg"]), "");
        assert_eq!(
            err,
            "logger: ignoring unknown option argument: bogus\n\
             <13>1 2023-11-14T22:13:20.012345+00:00 - tg - - - msg\n"
        );
        let (_, _, err) = run(
            &sb,
            &with(&[
                "--rfc5424=notime",
                "-i",
                "--msgid",
                "ID47",
                "--sd-id",
                "x@1",
                "--sd-id",
                "exampleSDID@32473",
                "--sd-param",
                "iut=\"3\"",
                "--sd-param",
                "eventSource=\"App\"",
                "msg",
            ]),
            "",
        );
        assert_eq!(
            err,
            "<13>1 - myhost.example.com tg 4242 ID47 [exampleSDID@32473 iut=\"3\" eventSource=\"App\"] msg\n"
        );
        // a user timeQuality element replaces the automatic one
        let (_, _, err) = run(
            &sb,
            &with(&[
                "--rfc5424=nohost",
                "--sd-id",
                "timeQuality",
                "--sd-param",
                "tzKnown=\"0\"",
                "msg",
            ]),
            "",
        );
        assert_eq!(
            err,
            "<13>1 2023-11-14T22:13:20.012345+00:00 - tg - - [timeQuality tzKnown=\"0\"] msg\n"
        );
        // the RFC 5424 field limits
        let long_tag = "a".repeat(49);
        let (rc, _, err) = run(
            &sb,
            &["--no-act", "-s", "--rfc5424", "-t", long_tag.as_str(), "m"],
            "",
        );
        assert_eq!(rc, 1);
        assert_eq!(err, format!("logger: tag '{long_tag}' is too long\n"));
        let ok_tag = "a".repeat(48);
        let (rc, _, _) = run(
            &sb,
            &["--no-act", "-s", "--rfc5424", "-t", ok_tag.as_str(), "m"],
            "",
        );
        assert_eq!(rc, 0);
    }

    #[test]
    fn rfc3164_and_octet_count() {
        let sb = fixture("logger-3164");
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "--rfc3164", "-i", "msg"],
            "",
        );
        assert_eq!(err, format!("<13>{TS} myhost tg[4242]: msg\n"));
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "--octet-count", "msg"],
            "",
        );
        assert_eq!(err, format!("27 <13>{TS} tg: msg\n"));
        // abbreviation of the canonical name; the old invented spelling is gone
        let (rc, _, _) = run(&sb, &["--no-act", "-s", "-t", "tg", "--octet", "msg"], "");
        assert_eq!(rc, 0);
        let (rc, _, err) = run(&sb, &["--octet-counting", "msg"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "logger: unrecognized option '--octet-counting'\nTry 'logger --help' for more information.\n"
        );
    }

    #[test]
    fn option_values_are_validated_in_argv_order() {
        let sb = fixture("logger-validate");
        let cases: &[(&[&str], &str)] = &[
            (
                &["--msgid", "a b", "m"],
                "logger: --msgid cannot contain space\n",
            ),
            (
                &["--sd-id", "bad", "m"],
                "logger: invalid structured data ID: 'bad'\n",
            ),
            (
                &["--sd-id", "x@", "m"],
                "logger: invalid structured data ID: 'x@'\n",
            ),
            (
                &["--sd-id", "a@1.", "m"],
                "logger: invalid structured data ID: 'a@1.'\n",
            ),
            (
                &["--sd-id", "a@b", "m"],
                "logger: invalid structured data ID: 'a@b'\n",
            ),
            (
                &["--sd-id", "a b@1", "m"],
                "logger: invalid structured data ID: 'a b@1'\n",
            ),
            (
                &["--sd-id", "meta", "--sd-id", "meta", "m"],
                "logger: structured data ID 'meta' is not unique\n",
            ),
            (
                &["--sd-param", "a=\"b\"", "m"],
                "logger: --sd-id was not specified for --sd-param a=\"b\"\n",
            ),
            (
                &["--sd-id", "x@1", "--sd-param", "a=b", "m"],
                "logger: invalid structured data parameter: 'a=b'\n",
            ),
            (
                &["--sd-id", "x@1", "--sd-param", "a=\"b]\"", "m"],
                "logger: invalid structured data parameter: 'a=\"b]\"'\n",
            ),
            (
                &["--sd-id", "x@1", "--sd-param", "a=\"b\\x\"", "m"],
                "logger: invalid structured data parameter: 'a=\"b\\x\"'\n",
            ),
            (
                &["-S", "abc", "m"],
                "logger: failed to parse message size: 'abc': Invalid argument\n",
            ),
            (
                &["-S", "-1", "m"],
                "logger: failed to parse message size: '-1': Invalid argument\n",
            ),
            // first bad option in argv order wins
            (
                &["-p", "bogus", "--msgid", "a b"],
                "logger: unknown priority name: bogus\n",
            ),
        ];
        for (args, want) in cases {
            let (rc, _, err) = run(&sb, args, "");
            assert_eq!(rc, 1, "{args:?}");
            assert_eq!(&err, want, "{args:?}");
        }
        assert!(valid_sd_param("a=\"b\\]\""));
        assert!(valid_sd_param("a=\"b\\\"c\""));
        assert!(valid_sd_id("a@1.2"));
        assert!(valid_sd_id("origin"));
        assert_eq!(parse_size("1K"), Ok(1024));
        assert_eq!(parse_size("1KiB"), Ok(1024));
        assert_eq!(parse_size("1KB"), Ok(1000));
        assert_eq!(parse_size("0x10"), Ok(16));
        assert_eq!(parse_size("010"), Ok(8));
        assert_eq!(parse_size("1.5K"), Ok(1536));
        assert_eq!(parse_size("1.5"), Err(NumErr::Invalid));
        assert_eq!(parse_size("1X"), Err(NumErr::Invalid));
    }

    #[test]
    fn command_line_words_split_at_the_size_limit() {
        let sb = fixture("logger-split");
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "-S", "5", "ab", "cd", "ef"],
            "",
        );
        assert_eq!(err, format!("<13>{TS} tg: ab cd\n<13>{TS} tg: ef\n"));
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "-S", "6", "abcdefghij", "k"],
            "",
        );
        assert_eq!(err, format!("<13>{TS} tg: abcdef\n<13>{TS} tg: k\n"));
        // -S 0 truncates every word to an empty message
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "-S", "0", "hello", "world"],
            "",
        );
        assert_eq!(err, format!("<13>{TS} tg: \n<13>{TS} tg: \n"));
        // an empty first word contributes nothing
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", ""], "");
        assert_eq!(err, "");
    }

    #[test]
    fn stdin_is_logged_line_by_line() {
        let sb = fixture("logger-stdin");
        let args = ["--no-act", "-s", "-t", "tg"];
        let (_, _, err) = run(&sb, &args, "a\n\nb");
        assert_eq!(
            err,
            format!("<13>{TS} tg: a\n<13>{TS} tg: \n<13>{TS} tg: b\n")
        );
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-e"], "a\n\nb\n");
        assert_eq!(err, format!("<13>{TS} tg: a\n<13>{TS} tg: b\n"));
        let (_, _, err) = run(&sb, &args, "a\r\nb\r\n");
        assert_eq!(err, format!("<13>{TS} tg: a\n<13>{TS} tg: b\n"));
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "-S", "4"],
            "abcdefghij\nxy\n",
        );
        assert_eq!(
            err,
            format!("<13>{TS} tg: abcd\n<13>{TS} tg: efgh\n<13>{TS} tg: ij\n<13>{TS} tg: xy\n")
        );
        let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-S", "0"], "abc\nd\n");
        assert_eq!(err, format!("<13>{TS} tg: \n<13>{TS} tg: \n"));
    }

    #[test]
    fn flushes_each_frame_before_reading_the_next_line() {
        use std::cell::Cell;

        struct Lines<'a>(&'a Cell<usize>, usize);
        impl std::io::Read for Lines<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert_eq!(self.0.get(), self.1, "previous frame still buffered");
                if self.1 == 2 {
                    return Ok(0);
                }
                self.1 += 1;
                buf[..2].copy_from_slice(b"x\n");
                Ok(2)
            }
        }
        struct Frames<'a>(&'a Cell<usize>, Vec<u8>);
        impl Write for Frames<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.1.extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                assert!(self.1.ends_with(b" tg: x\n"));
                self.1.clear();
                self.0.set(self.0.get() + 1);
                Ok(())
            }
        }
        let sb = fixture("logger-flush");
        let count = Cell::new(0);
        let mut input = Lines(&count, 0);
        let mut frames = Frames(&count, Vec::new());
        let mut out = std::io::sink();
        let mut io = Io::new(&mut input, &mut out, &mut frames);
        let args = os(&["--no-act", "-s", "-t", "tg"]);
        assert_eq!(logger_cmd(&args, &mut io, &sb.ctx()).unwrap(), 0);
        assert_eq!(count.get(), 2);
    }

    #[test]
    fn invalid_prefix_is_split_without_losing_bytes() {
        let sb = fixture("logger-short-prefix");
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "--prio-prefix", "-S", "2"],
            "<192>abc\n",
        );
        assert_eq!(
            err,
            format!("<13>{TS} tg: <1\n<13>{TS} tg: 92\n<13>{TS} tg: >a\n<13>{TS} tg: bc\n")
        );
    }

    #[test]
    fn invalid_prefix_respects_zero_limit() {
        let sb = fixture("logger-zero-prefix");
        let (_, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "--prio-prefix", "-S", "0"],
            "<bad>test\n<3>next\n",
        );
        assert_eq!(err, format!("<13>{TS} tg: \n<11>{TS} tg: \n"));
    }

    #[test]
    fn prio_prefix_rules() {
        let sb = fixture("logger-prio");
        let input = "<3>kern-err-default\n<11>user-err\n<192>too-big\n<abc>x\n<5\n<>empty\nplain\n\n<1234>long\n<0>zero\n<191>max\n<00013>lead\n";
        let (_, _, err) = run(
            &sb,
            &[
                "--no-act",
                "-s",
                "-t",
                "tg",
                "-p",
                "local3.info",
                "--prio-prefix",
            ],
            input,
        );
        let want: Vec<String> = [
            (155, "kern-err-default"),
            (11, "user-err"),
            (158, "<192>too-big"),
            (158, "<abc>x"),
            (158, "<5"),
            (152, "empty"),
            (152, "plain"),
            (152, ""),
            (158, "<1234>long"),
            (152, "zero"),
            (191, "max"),
            (13, "lead"),
        ]
        .iter()
        .map(|(p, m)| format!("<{p}>{TS} tg: {m}\n"))
        .collect();
        assert_eq!(err, want.concat());
    }

    #[test]
    fn file_input_and_message_exclusivity() {
        let sb = fixture("logger-file");
        std::fs::write(sb.path("m.txt"), "alpha\nbeta\n").unwrap();
        let (rc, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-f", "m.txt"], "");
        assert_eq!(rc, 0);
        assert_eq!(err, format!("<13>{TS} tg: alpha\n<13>{TS} tg: beta\n"));
        let (rc, _, err) = run(
            &sb,
            &["--no-act", "-s", "-t", "tg", "-f", "m.txt", "extra"],
            "",
        );
        assert_eq!(rc, 0);
        assert_eq!(
            err,
            format!(
                "logger: --file <file> and <message> are mutually exclusive, message is ignored\n<13>{TS} tg: extra\n"
            )
        );
        let (rc, _, err) = run(&sb, &["-f", "nope.txt", "-p", "bogus"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "logger: file nope.txt: No such file or directory\n");
    }

    #[test]
    fn help_and_version_including_clusters() {
        let sb = fixture("logger-help");
        for args in [&["-h"][..], &["-sh"], &["--help"], &["--hel"]] {
            let (rc, out, err) = run(&sb, args, "");
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(out, LOGGER_HELP, "{args:?}");
            assert_eq!(err, "");
        }
        let (rc, out, _) = run(&sb, &["-V"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "logger from util-linux 2.39.3\n");
        // getopt order: an earlier bad option wins over a later -h
        let (rc, out, err) = run(&sb, &["-x", "-h"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "logger: invalid option -- 'x'\nTry 'logger --help' for more information.\n"
        );
        let (rc, _, err) = run(&sb, &["--rfc", "m"], "");
        assert_eq!(rc, 1);
        assert!(
            err.starts_with(
                "logger: option '--rfc' is ambiguous; possibilities: '--rfc3164' '--rfc5424'\n"
            ),
            "{err}"
        );
        let (rc, _, _) = run(&sb, &["--journald"], "");
        assert_eq!(rc, 1);
        let (rc, _, err) = run(&sb, &["-u", "/dev/log", "m"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "logger: unix sockets are not supported on Windows\n");
    }

    #[test]
    fn remote_udp_and_tcp_framing() {
        let sb = fixture("logger-remote");
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        udp.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let port = udp.local_addr().unwrap().port().to_string();
        let (rc, _, err) = run(
            &sb,
            &[
                "-n",
                "127.0.0.1",
                "-P",
                port.as_str(),
                "-t",
                "tg",
                "--rfc5424=notime",
                "--octet-count",
                "msg",
            ],
            "",
        );
        assert_eq!(rc, 0, "{err}");
        let mut buf = [0u8; 512];
        let n = udp.recv(&mut buf).unwrap();
        let body = "<13>1 - myhost.example.com tg - - - msg";
        assert_eq!(
            String::from_utf8_lossy(&buf[..n]),
            format!("{} {body}", body.len())
        );

        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = tcp.local_addr().unwrap().port().to_string();
        let (rc, _, err) = run(
            &sb,
            &[
                "-T",
                "-n",
                "127.0.0.1",
                "-P",
                port.as_str(),
                "-t",
                "tg",
                "--rfc5424=notime",
                "-s",
                "msg",
            ],
            "",
        );
        assert_eq!(rc, 0);
        assert_eq!(err, "<13>1 - myhost.example.com tg - - - msg\n");
        let (mut conn, _) = tcp.accept().unwrap();
        let mut got = Vec::new();
        conn.read_to_end(&mut got).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&got),
            "<13>1 - myhost.example.com tg - - - msg\n"
        );

        let (rc, _, err) = run(&sb, &["-n", "127.0.0.1", "-P", "bogusport", "m"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "logger: failed to resolve name 127.0.0.1 port bogusport: Servname not supported for ai_socktype\n"
        );
    }
}
