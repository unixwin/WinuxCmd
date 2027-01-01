//! `tail` — GNU coreutils tail.c (9.4) semantics, probed byte-for-byte
//! against WSL coreutils 9.4 (rust2/target/probe/p-tail.sh, o-tail.txt;
//! follow mode: rust2/gate/wire/tail-follow.sh, tail-follow.out).
//!
//! Count argument grammar (tail.c's parse): a leading `+` means start at
//! record K (1-based; `+0` prints everything, probed), a leading `-` is
//! stripped (`-n -K` == `-n K` — unlike head, probed: `-n -0` prints
//! NOTHING), bare K means the last K records. Suffixes match head
//! (b 512, kB 1000, K 1024, MB/M 1024^2, ...). `-n -0` / `-c -0` print
//! nothing; without --follow a zero last-count exits 0 before opening
//! anything (tail.c main). Records are lines, or NUL-delimited chunks
//! with -z. Regular files are read from the end (seek + backward scan,
//! so `tail -f big.log` never reads the whole log); stdin and devices are
//! read whole. The header is written before each input (first header has
//! no leading blank, later headers are preceded by a blank line; `-`
//! prints `standard input`). Headers appear when more than one input is
//! read or -v is given; -q never.
//!
//! Errors (rc 1, later files still processed): `cannot open 'X' for
//! reading: <reason>`; a directory operand gets its header and dies at
//! the read with `error reading 'X': Is a directory` (Linux opens a
//! directory and fails the read; recovered from a metadata probe).
//!
//! Follow mode (`-f`, `--follow[=descriptor|name]`, `-F`, `--retry`,
//! `-s`, `--pid`, `--max-unchanged-stats`) lives in `tail/follow.rs`;
//! its module doc lists the GNU rules and the Windows mechanics.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

use crate::argopt::{self, OptSpec};
use crate::fsutil::{gnu_open_reason, quotef, resolve};
use crate::gnuhelp;
use crate::head::{xdectoumax_count, xnum, CountVal, HeaderMode};
use winux_core::{CmdError, CmdResult, Ctx, Io, StdinKind, StdinMeta};

mod follow;
mod sys;

use follow::{Errnum, FollowMode, FollowOpts, Headers, Spec};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('c'),
        long: "bytes",
        takes_value: true,
    },
    // GNU's --follow takes an OPTIONAL argument ([=name|=descriptor]) and
    // -f none: scan_follow() strips the `=VALUE` spelling before argopt
    // sees it, so a plain flag keeps `-f -n 1` / `--follow f` parsing
    // correct (getopt optional args never steal the next argv word)
    OptSpec {
        short: Some('f'),
        long: "follow",
        takes_value: false,
    },
    // -F has no long form (tail.c optstring "c:n:fFqs:vz0123456789")
    OptSpec {
        short: Some('F'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "retry",
        takes_value: false,
    },
    OptSpec {
        short: Some('n'),
        long: "lines",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "pid",
        takes_value: true,
    },
    OptSpec {
        short: Some('q'),
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "silent",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "sleep-interval",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "max-unchanged-stats",
        takes_value: true,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: Some('z'),
        long: "zero-terminated",
        takes_value: false,
    },
];

/// tail.c's count grammar on top of the shared xstrtol parse: `+K`
/// starts at record K (from_start is STICKY once any count option sets
/// it), `-K` folds to `K`, bare K is the last K records.
#[derive(Debug, PartialEq)]
enum TailCount {
    Last(u128),
    FromStart(u128),
}

/// `argv[i][0] == '-' && argv[i][1] != '\0'` — GNU's "looks like an
/// option" test in parse_obsolete_option's argc==3 clause.
fn option_like(a: &OsString) -> bool {
    let b = a.to_string_lossy();
    let bytes = b.as_bytes();
    bytes.first() == Some(&b'-') && bytes.get(1).is_some()
}

/// The state tail.c's parse_obsolete_option (9.4, src/tail.c:2052)
/// installs when the obsolete `[-+][0-9]*[bcl]?[f]` form matches.
struct Obsolete {
    from_start: bool,
    count_lines: bool,
    forever: bool,
    n_units: u128,
}

/// Port of tail.c parse_obsolete_option. Eligibility is the exact argc
/// layout GNU checks (bare option; option + one non-option operand;
/// option + `--` [+ one operand]); on a match exactly argv[1] is
/// consumed. A malformed digit run writes `invalid number: 'ARG'` —
/// xstrtoumax with suffixes "b" and LONGINT_INVALID_SUFFIX_CHAR masked,
/// so errno (ERANGE) is appended only when the digits themselves
/// overflowed.
fn parse_obsolete_option(args: &[OsString], io: &mut Io) -> Result<Option<Obsolete>, u32> {
    let argc = args.len() + 1; // C argc includes argv[0]
    let eligible = argc == 2
        || (argc == 3 && !option_like(&args[1]))
        || (3 <= argc && argc <= 4 && args[1].to_string_lossy() == "--");
    if !eligible {
        return Ok(None);
    }
    let s = args[0].to_string_lossy();
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut from_start = false;
    let mut count_lines = true;
    let mut forever = false;
    match b.first() {
        // traditional_usage holds on Linux (POSIX2_VERSION 200809)
        Some(b'+') => {
            from_start = true;
            i = 1;
        }
        Some(b'-') => {
            // !obsolete_usage && !p[p[0]=='c']: for "-c..." the check
            // looks at the byte AFTER 'c' — "-c" alone and "-c" followed
            // by nothing bail to getopt, "-c5" proceeds and fails the
            // digit scan below.
            let idx = if b.get(1) == Some(&b'c') { 2 } else { 1 };
            if b.get(idx).is_none() {
                return Ok(None);
            }
            i = 1;
        }
        _ => return Ok(None),
    }
    let n_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let n_end = i;
    let mut default_count: u128 = 10; // DEFAULT_N_LINES
    if i < b.len() {
        match b[i] {
            b'b' => {
                default_count *= 512;
                count_lines = false;
                i += 1;
            }
            b'c' => {
                count_lines = false;
                i += 1;
            }
            b'l' => i += 1,
            _ => {}
        }
    }
    if i < b.len() && b[i] == b'f' {
        forever = true;
        i += 1;
    }
    if i < b.len() {
        return Ok(None);
    }
    let n_units = if n_start == n_end {
        default_count
    } else {
        // n_string runs to the end of argv[1], suffix bytes included:
        // "5c"/"5l"/"5f" leave an INVALID_SUFFIX_CHAR the caller masks.
        let x = xnum(&s[n_start..], "b");
        if x.invalid || x.mantissa_range || x.scale_overflow {
            let errno = if x.mantissa_range {
                ": Numerical result out of range"
            } else {
                ""
            };
            let _ = writeln!(io.stderr, "tail: invalid number: '{s}'{errno}");
            return Err(1);
        }
        x.value
    };
    Ok(Some(Obsolete {
        from_start,
        count_lines,
        forever,
        n_units,
    }))
}

/// Offset where the last `k` records of `data` start (tail.c file_lines
/// on one buffer): a trailing partial record counts as a record.
fn last_records_start(data: &[u8], k: u128, delim: u8) -> usize {
    let mut lines = k;
    if lines == 0 {
        return data.len();
    }
    if data.last().is_some_and(|&b| b != delim) {
        lines -= 1;
    }
    for i in (1..=data.len()).rev() {
        if data[i - 1] != delim {
            continue;
        }
        if lines == 0 {
            return i;
        }
        lines -= 1;
    }
    0
}

/// Emit the last `k` records (k == 0 prints nothing).
fn emit_last(
    input: &[u8],
    k: u128,
    delim: u8,
    bytes_mode: bool,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    if k == 0 {
        return Ok(());
    }
    let start = if bytes_mode {
        input.len() - (k.min(input.len() as u128) as usize)
    } else {
        last_records_start(input, k, delim)
    };
    out.write_all(&input[start..])
}

/// Emit records from the `k`'th (1-based) onward; k <= 1 prints everything.
fn emit_from(
    input: &[u8],
    k: u128,
    delim: u8,
    bytes_mode: bool,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    if k <= 1 {
        return out.write_all(input);
    }
    let bounds = crate::head::record_bounds(input, delim, bytes_mode);
    let count = bounds.len() as u128;
    if count < k - 1 {
        return Ok(()); // fewer records than the skip: nothing
    }
    let start = bounds[(k - 2) as usize];
    out.write_all(&input[start..])
}

/// A dump failure: reading the input or writing stdout.
enum DumpErr {
    Read(std::io::Error),
    Write(std::io::Error),
}

const CHUNK: usize = 64 * 1024;

/// Copy `f` from its current position to EOF; returns the bytes copied.
fn copy_to_eof(f: &mut File, out: &mut dyn Write) -> Result<u64, DumpErr> {
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    loop {
        let n = match f.read(&mut buf) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(DumpErr::Read(e)),
        };
        out.write_all(&buf[..n]).map_err(DumpErr::Write)?;
        total += n as u64;
    }
}

/// tail.c file_lines over a seekable file: scan backward in CHUNK
/// blocks for the start of the last `k` records.
fn file_last_lines_start(f: &mut File, len: u64, k: u128, delim: u8) -> std::io::Result<u64> {
    let mut lines = k;
    let mut pos = len;
    let mut buf = vec![0u8; CHUNK];
    let mut first = true;
    while pos > 0 {
        let start = pos.saturating_sub(CHUNK as u64);
        let n = (pos - start) as usize;
        f.seek(SeekFrom::Start(start))?;
        f.read_exact(&mut buf[..n])?;
        if first {
            first = false;
            if buf[n - 1] != delim {
                lines -= 1;
            }
        }
        for i in (1..=n).rev() {
            if buf[i - 1] != delim {
                continue;
            }
            if lines == 0 {
                return Ok(start + i as u64);
            }
            lines -= 1;
        }
        pos = start;
    }
    Ok(0)
}

/// Initial dump of a regular file; returns GNU's `read_pos` (the offset
/// following starts from).
fn dump_regular(
    f: &mut File,
    count: &TailCount,
    delim: u8,
    bytes_mode: bool,
    out: &mut dyn Write,
) -> Result<u64, DumpErr> {
    let len = f.seek(SeekFrom::End(0)).map_err(DumpErr::Read)?;
    match *count {
        TailCount::Last(0) => Ok(len),
        TailCount::Last(k) => {
            let start = if bytes_mode {
                len - (k.min(len as u128) as u64)
            } else {
                file_last_lines_start(f, len, k, delim).map_err(DumpErr::Read)?
            };
            f.seek(SeekFrom::Start(start)).map_err(DumpErr::Read)?;
            Ok(start + copy_to_eof(f, out)?)
        }
        TailCount::FromStart(k) if bytes_mode => {
            // tail.c lseeks N-1 bytes in (even past EOF: read_pos then
            // exceeds the size and the first follow check reports a
            // truncation, like GNU)
            let skip = k.saturating_sub(1).min(i64::MAX as u128) as u64;
            f.seek(SeekFrom::Start(skip)).map_err(DumpErr::Read)?;
            Ok(skip + copy_to_eof(f, out)?)
        }
        TailCount::FromStart(k) => {
            f.seek(SeekFrom::Start(0)).map_err(DumpErr::Read)?;
            let mut skip = k.saturating_sub(1);
            let mut pos = 0u64;
            let mut buf = vec![0u8; CHUNK];
            while skip > 0 {
                let n = match f.read(&mut buf) {
                    Ok(0) => return Ok(pos),
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(DumpErr::Read(e)),
                };
                pos += n as u64;
                let mut rest = None;
                for (i, &b) in buf[..n].iter().enumerate() {
                    if b == delim {
                        skip -= 1;
                        if skip == 0 {
                            rest = Some(i + 1);
                            break;
                        }
                    }
                }
                if let Some(r) = rest {
                    out.write_all(&buf[r..n]).map_err(DumpErr::Write)?;
                }
            }
            Ok(pos + copy_to_eof(f, out)?)
        }
    }
}

/// Dump an in-memory input (stdin, character devices).
fn dump_bytes(
    bytes: &[u8],
    count: &TailCount,
    delim: u8,
    bytes_mode: bool,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    match *count {
        TailCount::Last(k) => emit_last(bytes, k, delim, bytes_mode, out),
        TailCount::FromStart(k) => emit_from(bytes, k, delim, bytes_mode, out),
    }
}

/// Broken-pipe class write errors (ERROR_NO_DATA / ERROR_BROKEN_PIPE are
/// what Windows pipes report; tee.rs epipe_like).
pub(crate) fn epipe_like(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::BrokenPipe || matches!(e.raw_os_error(), Some(232) | Some(109))
}

/// A stdout write failure ends the command: a broken pipe is returned as
/// the IO error (the host maps it to GNU's SIGPIPE status 141), anything
/// else is GNU's `tail: write error` with status 1.
fn write_failure(io: &mut Io, e: std::io::Error) -> CmdResult {
    if epipe_like(&e) {
        return Err(CmdError::Io(e));
    }
    let _ = writeln!(
        io.stderr,
        "tail: write error: {}",
        crate::fsutil::reason(&e)
    );
    Ok(1)
}

/// tail.c's long option names (for resolving abbreviations in the
/// follow pre-scan) and whether each takes a value.
const LONGS: &[(&str, bool)] = &[
    ("bytes", true),
    ("follow", false),
    ("lines", true),
    ("max-unchanged-stats", true),
    ("pid", true),
    ("quiet", false),
    ("retry", false),
    ("silent", false),
    ("sleep-interval", true),
    ("verbose", false),
    ("zero-terminated", false),
    ("help", false),
    ("version", false),
];

fn resolve_long(name: &str) -> Option<(&'static str, bool)> {
    if let Some(&(n, v)) = LONGS.iter().find(|(n, _)| *n == name) {
        return Some((n, v));
    }
    let mut cands = LONGS
        .iter()
        .filter(|(n, _)| !name.is_empty() && n.starts_with(name));
    match (cands.next(), cands.next()) {
        (Some(&(n, v)), None) => Some((n, v)),
        _ => None,
    }
}

/// The follow selection in argv order (tail.c parse_options): every
/// -f/--follow ASSIGNS the mode (bare = descriptor), -F is
/// `--follow=name` plus `--retry`.
#[derive(Debug, Default, PartialEq)]
struct FollowScan {
    forever: bool,
    by_name: bool,
    retry_from_f: bool,
}

/// argmatch over {descriptor, name}: exact or unique-prefix match.
fn follow_argmatch(v: &str) -> Result<bool, String> {
    let d = "descriptor".starts_with(v);
    let n = "name".starts_with(v);
    match (v.is_empty(), d, n) {
        (false, true, false) => Ok(false),
        (false, false, true) => Ok(true),
        _ => Err(format!(
            // ASCII quotes: the differential oracle pins LC_ALL=C (runner.sh
            // ORACLE_LOCALE), where GNU quote() renders ASCII — the same
            // shape the 1.x C++ tail emits. regressions/110 pins this byte
            // for byte.
            "tail: {} argument '{v}' for '--follow'\nValid arguments are:\n  - 'descriptor'\n  - 'name'\nTry 'tail --help' for more information.",
            if d && n { "ambiguous" } else { "invalid" }
        )),
    }
}

/// Walk argv like getopt to record the follow selection, rewriting
/// `--follow=VALUE` (any abbreviation) to a bare `--follow` for argopt.
fn scan_follow(args: &[OsString]) -> Result<(FollowScan, Vec<OsString>), String> {
    let mut scan = FollowScan::default();
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let s = args[i].to_string_lossy().into_owned();
        if s == "--" {
            out.extend(args[i..].iter().cloned());
            break;
        }
        if let Some(rest) = s.strip_prefix("--") {
            let (name, val) = match rest.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (rest, None),
            };
            match resolve_long(name) {
                Some(("follow", _)) => {
                    scan.forever = true;
                    scan.by_name = match val {
                        Some(v) => follow_argmatch(v)?,
                        None => false,
                    };
                    out.push(OsString::from("--follow"));
                    i += 1;
                    continue;
                }
                Some((_, true)) if val.is_none() => {
                    out.push(args[i].clone());
                    if let Some(v) = args.get(i + 1) {
                        out.push(v.clone());
                    }
                    i += 2;
                    continue;
                }
                _ => {}
            }
        } else if s.len() > 1 && s.starts_with('-') {
            let chars: Vec<char> = s.chars().skip(1).collect();
            let mut takes_next = false;
            for (ci, c) in chars.iter().enumerate() {
                match c {
                    'f' => {
                        scan.forever = true;
                        scan.by_name = false;
                    }
                    'F' => {
                        scan.forever = true;
                        scan.by_name = true;
                        scan.retry_from_f = true;
                    }
                    'c' | 'n' | 's' => {
                        takes_next = ci + 1 == chars.len();
                        break;
                    }
                    _ => {}
                }
            }
            out.push(args[i].clone());
            if takes_next {
                if let Some(v) = args.get(i + 1) {
                    out.push(v.clone());
                }
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    Ok((scan, out))
}

/// xdectoumax over [0, max] with no suffixes (--pid,
/// --max-unchanged-stats): optional leading blanks and '+', digits to
/// the end; a value beyond `max` is EOVERFLOW.
fn parse_dec_max(text: &str, max: u128) -> Result<u128, bool> {
    let t = text.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let t = t.strip_prefix('+').unwrap_or(t);
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(false);
    }
    let mut v: u128 = 0;
    for b in t.bytes() {
        v = match v
            .checked_mul(10)
            .and_then(|v| v.checked_add((b - b'0') as u128))
        {
            Some(v) if v <= u64::MAX as u128 => v,
            _ => return Err(true),
        };
    }
    if v > max {
        return Err(true);
    }
    Ok(v)
}

/// xstrtod with cl_strtod (C locale strtod, whole string): leading
/// blanks, sign, decimal or hex mantissa, exponent, inf/infinity, nan.
fn parse_seconds(text: &str) -> Option<f64> {
    let t = text.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let lower = body.to_ascii_lowercase();
    let v = if lower == "inf" || lower == "infinity" {
        f64::INFINITY
    } else if lower == "nan" || (lower.starts_with("nan(") && lower.ends_with(')')) {
        f64::NAN
    } else if let Some(hex) = lower.strip_prefix("0x") {
        parse_hex_float(hex)?
    } else {
        let ok = !body.is_empty()
            && body
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
            && body
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_digit() || b == b'.');
        if !ok {
            return None;
        }
        body.parse::<f64>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn parse_hex_float(h: &str) -> Option<f64> {
    let (mant, exp) = match h.split_once('p') {
        Some((m, e)) => (m, Some(e)),
        None => (h, None),
    };
    let (ip, fp) = match mant.split_once('.') {
        Some((a, b)) => (a, b),
        None => (mant, ""),
    };
    if ip.is_empty() && fp.is_empty() {
        return None;
    }
    let mut v = 0f64;
    for c in ip.chars() {
        v = v * 16.0 + c.to_digit(16)? as f64;
    }
    let mut scale = 1.0 / 16.0;
    for c in fp.chars() {
        v += c.to_digit(16)? as f64 * scale;
        scale /= 16.0;
    }
    if let Some(e) = exp {
        let e: i32 = e.parse().ok()?;
        v *= 2f64.powi(e);
    }
    Some(v)
}

// `--help` body verbatim from `env tail --help` under WSL coreutils 9.4,
// minus the shared gnuhelp::footer tail.
const TAIL_HELP_BODY: &str = r#"Usage: tail [OPTION]... [FILE]...
Print the last 10 lines of each FILE to standard output.
With more than one FILE, precede each with a header giving the file name.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -c, --bytes=[+]NUM       output the last NUM bytes; or use -c +NUM to
                             output starting with byte NUM of each file
  -f, --follow[={name|descriptor}]
                           output appended data as the file grows;
                             an absent option argument means 'descriptor'
  -F                       same as --follow=name --retry
  -n, --lines=[+]NUM       output the last NUM lines, instead of the last 10;
                             or use -n +NUM to skip NUM-1 lines at the start
      --max-unchanged-stats=N
                           with --follow=name, reopen a FILE which has not
                             changed size after N (default 5) iterations
                             to see if it has been unlinked or renamed
                             (this is the usual case of rotated log files);
                             with inotify, this option is rarely useful
      --pid=PID            with -f, terminate after process ID, PID dies
  -q, --quiet, --silent    never output headers giving file names
      --retry              keep trying to open a file if it is inaccessible
  -s, --sleep-interval=N   with -f, sleep for approximately N seconds
                             (default 1.0) between iterations;
                             with inotify and --pid=P, check process P at
                             least once every N seconds
  -v, --verbose            always output headers giving file names
  -z, --zero-terminated    line delimiter is NUL, not newline
      --help        display this help and exit
      --version     output version information and exit

NUM may have a multiplier suffix:
b 512, kB 1000, K 1024, MB 1000*1000, M 1024*1024,
GB 1000*1000*1000, G 1024*1024*1024, and so on for T, P, E, Z, Y, R, Q.
Binary prefixes can be used, too: KiB=K, MiB=M, and so on.

With --follow (-f), tail defaults to following the file descriptor, which
means that even if a tail'ed file is renamed, tail will continue to track
its end.  This default behavior is not desirable when you really want to
track the actual name of the file, not the file descriptor (e.g., log
rotation).  Use --follow=name in that case.  That causes tail to track the
named file in a way that accommodates renaming, removal and creation.

"#;

/// `tail` — the stdin class GNU reads from `fstat(0)` comes from the host
/// that injected `io.stdin` ([`winux_core::host::HostServices::stdin_meta`];
/// the library never asks the process). The C shell's host keeps the
/// pipe-stream default; the CLI driver answers from its process handle.
pub fn tail_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    tail_with_meta(args, io, ctx, &ctx.host.stdin_meta())
}

/// `tail_cmd` with the stdin classification explicit (unit tests pin the
/// class here without building a host).
fn tail_with_meta(args: &[OsString], io: &mut Io, ctx: &Ctx, stdin: &StdinMeta) -> CmdResult {
    // tail.c main order: parse_obsolete_option FIRST (it can consume
    // argv[1] and install count_lines/from_start/forever/n_units), then
    // getopt_long's parse_options assigns each -c/-n occurrence's
    // count_lines, from_start (sticky '+') and n_units in argv order —
    // the last count option decides unit AND value.
    let (rest, mut n_units, mut count_lines, mut from_start, obs_forever) =
        match parse_obsolete_option(args, io) {
            Ok(Some(o)) => (
                &args[1..],
                o.n_units,
                o.count_lines,
                o.from_start,
                o.forever,
            ),
            Ok(None) => (&args[..], 10u128, true, false, false),
            Err(rc) => return Ok(rc),
        };
    let (scan, norm) = match scan_follow(rest) {
        Ok(v) => v,
        Err(msg) => {
            let _ = writeln!(io.stderr, "{msg}");
            return Ok(1);
        }
    };
    // getopt's optstring carries '0'..'9': a bare digit option dies with
    // "option used in invalid context -- N" (error(), no usage tail).
    let digit_hook = |c: char, io: &mut Io, _ctx: &Ctx, prog: &str| -> Option<u32> {
        if c.is_ascii_digit() {
            let _ = writeln!(io.stderr, "{prog}: option used in invalid context -- {c}");
            Some(1)
        } else {
            None
        }
    };
    // parse_options validates each optarg as getopt returns it — the
    // ValueHook is that point, so an invalid value exits BEFORE any
    // later token's parse-level diagnostic (unknown option, digit,
    // --help). The events pass below assigns state in the same order.
    let value_hook = |key: &str, v: &str, io: &mut Io, _ctx: &Ctx, _prog: &str| -> Option<u32> {
        let q = crate::fsutil::quoteaf;
        let errno_tail = |overflow: bool| {
            if overflow {
                ": Value too large for defined data type"
            } else {
                ""
            }
        };
        match key {
            "bytes" | "lines" => {
                let post = if v.starts_with('+') {
                    v
                } else if let Some(p) = v.strip_prefix('-') {
                    p
                } else {
                    v
                };
                match xdectoumax_count(post) {
                    Ok(_) => None,
                    Err(e) => {
                        let word = if key == "lines" { "lines" } else { "bytes" };
                        let errno = match e {
                            CountVal::Overflow => ": Value too large for defined data type",
                            CountVal::Invalid => "",
                        };
                        let _ = writeln!(
                            io.stderr,
                            "tail: invalid number of {word}: {}{errno}",
                            q(post)
                        );
                        Some(1)
                    }
                }
            }
            "pid" => match parse_dec_max(v, i32::MAX as u128) {
                Ok(_) => None,
                Err(overflow) => {
                    let _ = writeln!(
                        io.stderr,
                        "tail: invalid PID: {}{}",
                        q(v),
                        errno_tail(overflow)
                    );
                    Some(1)
                }
            },
            "max-unchanged-stats" => match parse_dec_max(v, u64::MAX as u128) {
                Ok(_) => None,
                Err(overflow) => {
                    let _ = writeln!(
                        io.stderr,
                        "tail: invalid maximum number of unchanged stats between opens: {}{}",
                        q(v),
                        errno_tail(overflow)
                    );
                    Some(1)
                }
            },
            "sleep-interval" => match parse_seconds(v) {
                Some(s) if s >= 0.0 => None,
                _ => {
                    let _ = writeln!(io.stderr, "tail: invalid number of seconds: {}", q(v));
                    Some(1)
                }
            },
            _ => None,
        }
    };
    let p = match argopt::parse_ex(
        "tail",
        &norm,
        OPTS,
        io,
        ctx,
        1,
        Some(&digit_hook),
        Some(&value_hook),
    ) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    // parse_options validates each value option as getopt returns it —
    // the FIRST bad one exits before later options (incl. --help) are
    // seen — and every -c/-n occurrence ASSIGNS count_lines, from_start
    // ('+' is sticky once set) and n_units, so the last count option
    // decides both unit and value. q/v assign header_mode likewise.
    let mut pid: u128 = 0;
    let mut sleep_secs = 1.0f64;
    let mut max_unchanged: u128 = 5;
    let mut header_mode = HeaderMode::Multiple;
    // ASCII quotes, like the 1.x C++ tail and the LC_ALL=C differential
    // oracle (GNU quote() renders curly only under a UTF-8 locale).
    let q = crate::fsutil::quoteaf;
    for ev in &p.events {
        match ev.key.as_str() {
            argopt::HELP | argopt::VERSION => break,
            "bytes" | "lines" => {
                count_lines = ev.key == "lines";
                let v = ev.value.as_deref().unwrap_or("");
                // '+' keeps from_start (sticky) and stays in the parsed
                // string; '-' is stripped before xdectoumax — the
                // diagnostic quotes the post-strip text.
                let post = if v.starts_with('+') {
                    from_start = true;
                    v
                } else if let Some(p) = v.strip_prefix('-') {
                    p
                } else {
                    v
                };
                match xdectoumax_count(post) {
                    Ok(n) => n_units = n,
                    Err(e) => {
                        let word = if count_lines { "lines" } else { "bytes" };
                        let errno = match e {
                            CountVal::Overflow => ": Value too large for defined data type",
                            CountVal::Invalid => "",
                        };
                        let _ = writeln!(
                            io.stderr,
                            "tail: invalid number of {word}: {}{errno}",
                            q(post)
                        );
                        return Ok(1);
                    }
                }
            }
            "pid" => match parse_dec_max(ev.value.as_deref().unwrap_or(""), i32::MAX as u128) {
                Ok(n) => pid = n,
                Err(overflow) => {
                    let tail = if overflow {
                        ": Value too large for defined data type"
                    } else {
                        ""
                    };
                    let _ = writeln!(
                        io.stderr,
                        "tail: invalid PID: {}{tail}",
                        q(ev.value.as_deref().unwrap_or(""))
                    );
                    return Ok(1);
                }
            },
            "max-unchanged-stats" => {
                match parse_dec_max(ev.value.as_deref().unwrap_or(""), u64::MAX as u128) {
                    Ok(n) => max_unchanged = n,
                    Err(overflow) => {
                        let tail = if overflow {
                            ": Value too large for defined data type"
                        } else {
                            ""
                        };
                        let _ = writeln!(
                            io.stderr,
                            "tail: invalid maximum number of unchanged stats between opens: {}{tail}",
                            q(ev.value.as_deref().unwrap_or(""))
                        );
                        return Ok(1);
                    }
                }
            }
            "sleep-interval" => match parse_seconds(ev.value.as_deref().unwrap_or("")) {
                Some(s) if s >= 0.0 => sleep_secs = s,
                _ => {
                    let _ = writeln!(
                        io.stderr,
                        "tail: invalid number of seconds: {}",
                        q(ev.value.as_deref().unwrap_or(""))
                    );
                    return Ok(1);
                }
            },
            "quiet" | "silent" => header_mode = HeaderMode::Never,
            "verbose" => header_mode = HeaderMode::Always,
            _ => {}
        }
    }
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
                    TAIL_HELP_BODY,
                    gnuhelp::footer("tail", "tail invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version(
                        "tail",
                        "Paul Rubin, David MacKenzie, Ian Lance Taylor,\nand Jim Meyering"
                    )
                )?;
                0
            }
        });
    }

    let bytes_mode = !count_lines;
    let count = if from_start {
        TailCount::FromStart(n_units)
    } else {
        TailCount::Last(n_units)
    };
    let forever = scan.forever || obs_forever;
    let mode = if scan.by_name {
        FollowMode::Name
    } else {
        FollowMode::Descriptor
    };
    let mut retry = p.has("retry") || scan.retry_from_f;
    let delim: u8 = if p.has("zero-terminated") { 0 } else { b'\n' };

    // parse_options' closing warnings
    if retry {
        if !forever {
            retry = false;
            let _ = writeln!(
                io.stderr,
                "tail: warning: --retry ignored; --retry is useful only when following"
            );
        } else if mode == FollowMode::Descriptor {
            let _ = writeln!(
                io.stderr,
                "tail: warning: --retry only effective for the initial open"
            );
        }
    }
    if pid != 0 && !forever {
        let _ = writeln!(
            io.stderr,
            "tail: warning: PID ignored; --pid=PID is useful only when following"
        );
    }

    let files: Vec<String> = if p.positionals.is_empty() {
        vec!["-".to_string()]
    } else {
        // 1.x expanded operands via utils/wildcard.cppm; GNU tail never
        // globs — the surrounding shell does — so expansion happens only
        // under the direct-invocation contract WINUX_SHELL_GLOB=native
        // (the mv/ls/sort shape); unmatched patterns and literal existing
        // paths stay literal through crate::glob.
        let native_glob = winux_core::win32_env_get(ctx.env, "WINUX_SHELL_GLOB")
            .map(|v| v.to_string_lossy() == "native")
            .unwrap_or(false);
        let mut files = Vec::new();
        for a in &p.positionals {
            let arg = a.to_string_lossy().into_owned();
            if native_glob && crate::glob::contains_wildcard(&arg) {
                if let Some(matches) = crate::glob::glob_expand_in(ctx, &arg) {
                    files.extend(matches);
                    continue;
                }
            }
            files.push(arg);
        }
        files
    };
    let found_hyphen = files.iter().any(|f| f == "-");
    // when following by name there must be a name
    if found_hyphen && forever && mode == FollowMode::Name {
        let _ = writeln!(io.stderr, "tail: cannot follow '-' by name");
        return Ok(1);
    }
    let stdin_kind = if found_hyphen {
        stdin.kind
    } else {
        StdinKind::Unknown
    };
    if forever && found_hyphen {
        let blocking_stdin = pid == 0
            && mode == FollowMode::Descriptor
            && files.len() == 1
            && stdin_kind != StdinKind::Disk;
        if !blocking_stdin && stdin_kind == StdinKind::Console {
            let _ = writeln!(
                io.stderr,
                "tail: warning: following standard input indefinitely is ineffective"
            );
        }
    }
    // don't read anything if nothing will ever be output
    if count == TailCount::Last(0) && !forever {
        return Ok(0);
    }
    let print_headers = match header_mode {
        HeaderMode::Always => true,
        HeaderMode::Never => false,
        HeaderMode::Multiple => files.len() > 1,
    };
    let mut headers = Headers::new(print_headers, files.len());

    let mut ok = true;
    let mut specs: Vec<Spec> = Vec::new();
    for file in &files {
        let mut spec = Spec::new(file);
        // "-" and the /dev/stdin family all drain the real fd 0. Opening
        // the latter through resolve() folds the operand onto CONIN$ and
        // tail blocks on the console instead of reading the piped stdin
        // (probed: `tail -n 2 /dev/stdin < f` timed out, rc 124 vs GNU 0).
        // The C++ 1.x tail routes them the same way; the header keeps the
        // operand spelling only for the non-'-' forms, matching GNU.
        if file == "-" || winux_core::path::pseudo_device_std_fd(file) == Some(0) {
            headers
                .write_initial(io.stdout, if file == "-" { "standard input" } else { file })
                .map_err(CmdError::Io)?;
            let mut buf = Vec::new();
            if io.stdin.read_to_end(&mut buf).is_err() {
                let _ = writeln!(
                    io.stderr,
                    "tail: error reading 'standard input': Is a directory"
                );
                ok = false;
                spec.ignore = !retry;
                spec.errnum = Errnum::Err("Is a directory".into());
                specs.push(spec);
                continue;
            }
            if let Err(e) = dump_bytes(&buf, &count, delim, bytes_mode, io.stdout) {
                return write_failure(io, e);
            }
            spec.stdin = Some(stdin_kind);
            if forever && stdin_kind == StdinKind::Disk {
                // GNU holds fd 0 open for the whole run; when the host
                // cannot name the file the injected run keeps GNU's
                // duration semantics — live until --pid death, nothing to
                // read — via the "logically open" parked state.
                let mut held = false;
                if let Some(target) = stdin.follow_path.as_ref() {
                    if let Ok(mut f) = File::open(target) {
                        // The follow resumes at what the injected reads
                        // consumed, in dump_regular's read_pos terms:
                        // bytes FromStart(k) is reached by lseek(k-1) on
                        // GNU's fd, so a skip past EOF leaves the offset
                        // ABOVE the size and the first follow check
                        // reports the truncation (probed, WSL 9.4:
                        // `tail -f -c +99 < tiny` prints
                        // `'standard input': file truncated` and re-dumps
                        // from 0; every other shape consumes the whole
                        // input, probed p1/p2).
                        spec.size = match &count {
                            TailCount::FromStart(k) if bytes_mode => {
                                // dump_regular's skip clamp: k-1, seekable
                                let skip = k.saturating_sub(1).min(i64::MAX as u128) as u64;
                                skip.max(buf.len() as u64)
                            }
                            _ => buf.len() as u64,
                        };
                        if let Ok(st) = sys::handle_stat(&f) {
                            spec.id = st.id;
                            spec.regular = st.regular;
                        }
                        spec.watch_dir = target.parent().map(|d| d.to_path_buf());
                        spec.fd = Some(f);
                        held = true;
                    }
                }
                if !held {
                    spec.parked = true;
                }
            }
            specs.push(spec);
            continue;
        }
        let path = resolve(ctx, file);
        spec.path = Some(path.clone());
        spec.symlink = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let is_dir = || {
            std::fs::metadata(&path)
                .map(|m| m.is_dir())
                .unwrap_or(false)
        };
        match File::open(&path) {
            Ok(mut f) => {
                let st = sys::handle_stat(&f).ok();
                if st.is_some_and(|s| s.is_dir) {
                    // a directory: Linux opens it, prints the header and
                    // fails the read
                    headers
                        .write_initial(io.stdout, file)
                        .map_err(CmdError::Io)?;
                    dir_failure(io, &mut spec, file, forever, retry, mode);
                    ok = false;
                    specs.push(spec);
                    continue;
                }
                headers
                    .write_initial(io.stdout, file)
                    .map_err(CmdError::Io)?;
                let regular = st.is_some_and(|s| s.regular);
                let dumped = if regular {
                    dump_regular(&mut f, &count, delim, bytes_mode, io.stdout)
                } else {
                    let mut buf = Vec::new();
                    match f.read_to_end(&mut buf) {
                        Ok(_) => dump_bytes(&buf, &count, delim, bytes_mode, io.stdout)
                            .map(|()| buf.len() as u64)
                            .map_err(DumpErr::Write),
                        Err(e) => Err(DumpErr::Read(e)),
                    }
                };
                match dumped {
                    Ok(pos) => {
                        if forever {
                            spec.size = pos;
                            if let Some(st) = st {
                                spec.id = st.id;
                                spec.regular = st.regular;
                            }
                            spec.watch_dir = path.parent().map(|d| d.to_path_buf());
                            spec.fd = Some(f);
                        }
                    }
                    Err(DumpErr::Write(e)) => return write_failure(io, e),
                    Err(DumpErr::Read(e)) => {
                        let _ = writeln!(
                            io.stderr,
                            "tail: error reading '{file}': {}",
                            crate::fsutil::reason(&e)
                        );
                        ok = false;
                        spec.ignore = !retry;
                        spec.errnum = Errnum::Err(crate::fsutil::reason(&e).to_string());
                    }
                }
            }
            Err(e) => {
                if is_dir() {
                    headers
                        .write_initial(io.stdout, file)
                        .map_err(CmdError::Io)?;
                    dir_failure(io, &mut spec, file, forever, retry, mode);
                    ok = false;
                    specs.push(spec);
                    continue;
                }
                let reason = gnu_open_reason(ctx, file, &e, false);
                let _ = writeln!(
                    io.stderr,
                    "tail: cannot open '{file}' for reading: {reason}"
                );
                ok = false;
                spec.tailable = !retry;
                spec.ignore = !retry;
                spec.errnum = Errnum::Err(reason);
                spec.watch_dir = path.parent().map(|d| d.to_path_buf());
            }
        }
        specs.push(spec);
    }

    if forever && follow::viable(&mut specs) > 0 {
        if let Err(e) = io.stdout.flush() {
            return write_failure(io, e);
        }
        let opts = FollowOpts {
            mode,
            retry,
            sleep_secs,
            pid: if pid == 0 { None } else { Some(pid as u32) },
            max_unchanged: max_unchanged as u64,
        };
        return follow::follow(&mut specs, &opts, &mut headers, ok, io, ctx);
    }
    Ok(if ok { 0 } else { 1 })
}

/// tail_file's directory leg: the read error, then (following) the
/// untailable-type diagnostic and the give-up decision.
fn dir_failure(
    io: &mut Io,
    spec: &mut Spec,
    file: &str,
    forever: bool,
    retry: bool,
    mode: FollowMode,
) {
    let _ = writeln!(io.stderr, "tail: error reading '{file}': Is a directory");
    if forever {
        let give_up = !(retry && mode == FollowMode::Name);
        let _ = writeln!(
            io.stderr,
            "tail: {}: cannot follow end of this type of file{}",
            quotef(file),
            if give_up {
                "; giving up on this name"
            } else {
                ""
            }
        );
        spec.tailable = false;
        spec.errnum = Errnum::Untailable;
    }
    // tail_file: a failed input is given up unless --retry
    spec.ignore = !retry;
}

#[cfg(test)]
mod tests;
