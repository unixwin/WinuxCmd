//! `xxd` — hexdump and reverse hexdump for WinuxCmd 2.0 (#1488, #1950).
//!
//! Face-complete port of vim xxd's dump engine. Oracle: the rust2 gate's
//! GNU leg, WSL Ubuntu 24.04 vim-common 9.1.0016, self-reporting
//! `xxd 2023-10-25 by Juergen Weigert et al.` — the build the gate and CI
//! measure against. Issue #1950 names a newer oracle, vim 9.2.1417's
//! single-file `src/xxd/xxd.c` build (`xxd 2026-06-16`); the two builds
//! were probed side by side and disagree on a defined set of faces
//! (`-e` ASCII-gutter spacing since vim #15899, the `-v` and `-h` text,
//! mixed type flags, `-t`, `-R always`, `-o` >= 2^63 with `-d`). Where
//! they disagree this body follows the gate oracle. Supports default,
//! `-b` bits, `-e` little-endian, `-p/--plain`, `-i/--include`,
//! `-r/--reverse` (the output-seek patch model below), `-a` autoskip,
//! `-d` decimal addresses, `-u/--upper-case` (data face only — the
//! address column stays lower case), `-C` include capitalization,
//! `-c/--cols`, `-l/--len`, `-s/--seek` (abs/+rel/-from-end, strtol base
//! 0, display address advances), `-o/--offset` (strtoul base 0 with
//! unsigned wrap), `-g/--group`, `-n/--name`, `-v` version (stderr, rc
//! 0), the infile/outfile operand pair for every dump type, and vim xxd's
//! exit faces (infile open 2, outfile open 3, seek 4, cannot seek
//! backwards 5, cannot revert this type 255).
//!
//! The option scan is vim xxd's own sequential run, not getopt: options
//! apply in argv order, a value option takes the NEXT token verbatim, and
//! the first operand ends the scan (tokens after it are the infile and
//! outfile operands even when they look like options). The `--long`
//! spellings below are WinuxCmd's own; vim xxd has no long options (it
//! reads `--foo` as `-foo`, so `--plain` is `-p` there by accident and
//! `--little-endian` is `-l 0`), and its `-h`/usage block is replaced by
//! the WinuxCmd-branded `--help` and the shared option diagnostics.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Seek, SeekFrom, Write};

use crate::argopt;
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

/// The gate oracle prints exactly this line on stderr for `-v`, rc 0.
/// Like hexdump's `VERSION` this pins the gate oracle's identity; the
/// 9.2.1417 build differs in the date only (`xxd 2026-06-16`).
const VERSION: &str = "xxd 2023-10-25 by Juergen Weigert et al.";

/// The gate oracle's `exit_with_usage()` block, byte for byte (stderr,
/// 1439 bytes): `--help`, any `--h...` token, an unknown option and a
/// malformed `--opt=value` all print this and exit 1. The 9.2.1417 build
/// adds the `-t` line and is 1502 bytes; the gate oracle is the one pinned.
const USAGE: &str = r#"Usage:
       xxd [options] [infile [outfile]]
    or
       xxd -r [-s [-]offset] [-c cols] [-ps] [infile [outfile]]
Options:
    -a          toggle autoskip: A single '*' replaces nul-lines. Default off.
    -b          binary digit dump (incompatible with -ps,-i). Default hex.
    -C          capitalize variable names in C include file style (-i).
    -c cols     format <cols> octets per line. Default 16 (-i: 12, -ps: 30).
    -E          show characters in EBCDIC. Default ASCII.
    -e          little-endian dump (incompatible with -ps,-i,-r).
    -g bytes    number of octets per group in normal output. Default 2 (-e: 4).
    -h          print this summary.
    -i          output in C include file style.
    -l len      stop after <len> octets.
    -n name     set the variable name used in C include output (-i).
    -o off      add <off> to the displayed file position.
    -ps         output in postscript plain hexdump style.
    -r          reverse operation: convert (or patch) hexdump into binary.
    -r -s off   revert with <off> added to file positions found in hexdump.
    -d          show offset in decimal instead of hex.
    -s [+][-]seek  start at <seek> bytes abs. (or +: rel.) infile offset.
    -u          use upper case hex letters.
    -R when     colorize the output; <when> can be 'always', 'auto' or 'never'. Default: 'auto'.
    -v          show version: "xxd 2023-10-25 by Juergen Weigert et al.".
"#;

/// `exit_with_usage()`: the usage block on stderr, rc 1.
fn usage_fail(io: &mut Io) -> CmdResult {
    let _ = io.stderr.write_all(USAGE.as_bytes());
    Ok(1)
}

/// `-v` (and the `--v...` tokens vim xxd reads as `-v`): version line on
/// stderr, rc 0.
fn version_answer(io: &mut Io) -> CmdResult {
    let _ = writeln!(io.stderr, "{VERSION}");
    let _ = io.stderr.flush();
    Ok(0)
}

/// Resolve a WinuxCmd long spelling for the driver face. Exact names cover
/// the ten base-table spellings, the five #1950 additions and `version`.
/// Prefixes follow what vim's own two-character reading accepts: the four
/// flag spellings (`--rev` is `-r`), the `--v...` version family (`--ver`,
/// `--v`) and the single-letter value forms (`--c 8`, `--g 2`, ...). The
/// longer value prefixes the 1.x table also accepted (`--co`, `--col`) are
/// expanded by the product dispatcher before the body runs, not here.
fn resolve_long(raw: &str) -> Option<&'static str> {
    const FLAGS: [&str; 4] = ["reverse", "plain", "upper-case", "include"];
    const VALUED: [&str; 6] = ["cols", "group", "len", "seek", "offset", "name"];
    const ADDED: [&str; 5] = ["autoskip", "bits", "little-endian", "decimal", "capitalize"];
    if raw == "version" {
        return Some("version");
    }
    if let Some(found) = FLAGS
        .iter()
        .chain(VALUED.iter())
        .chain(ADDED.iter())
        .find(|n| **n == raw)
    {
        return Some(found);
    }
    if raw.is_empty() {
        return None;
    }
    if raw.len() < "version".len() && "version".starts_with(raw) {
        return Some("version");
    }
    if raw.len() == 1 {
        if let Some(found) = VALUED.iter().find(|n| n.starts_with(raw)) {
            return Some(found);
        }
    }
    FLAGS
        .iter()
        .copied()
        .find(|n| n.len() > raw.len() && n.starts_with(raw))
}

/// vim xxd.c: `#define COLS 256`.
const COLS_MAX: i64 = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HexType {
    Normal,
    PostScript,
    CInclude,
    Bits,
    LittleEndian,
}

struct Config {
    hextype: HexType,
    autoskip: bool,
    upper_case: bool,
    capitalize: bool,
    decimal_offset: bool,
    reverse: bool,
    cols: i64,
    colsgiven: bool,
    octspergrp: Option<i64>,
    length: Option<i64>,
    seekoff: i64,
    relseek: bool,
    negseek: bool,
    displayoff: u64,
    name: Option<String>,
    input_file: String,
    output_file: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hextype: HexType::Normal,
            autoskip: false,
            upper_case: false,
            capitalize: false,
            decimal_offset: false,
            reverse: false,
            cols: 0,
            colsgiven: false,
            octspergrp: None,
            length: None,
            seekoff: 0,
            relseek: true,
            negseek: false,
            displayoff: 0,
            name: None,
            input_file: "-".to_string(),
            output_file: None,
        }
    }
}

fn take_val(inline: Option<String>, args: &[OsString], idx: &mut usize) -> Option<String> {
    if let Some(v) = inline {
        return Some(v);
    }
    if *idx + 1 < args.len() {
        *idx += 1;
        return Some(args[*idx].to_string_lossy().into_owned());
    }
    None
}

/// A long option that needs a value got none. The 1.x table's wording (the
/// same `option requires an argument` + Try line the body printed before
/// #1950's long-option follow-up): base and oracle agree on rc 1.
fn missing_long(ctx: &Ctx, io: &mut Io, option: &str) -> CmdResult {
    let _ = usage_error(
        ctx,
        io,
        "xxd",
        &argopt::option_requires_argument(ctx, option),
    );
    Ok(1)
}

/// The 1.x generic parser validated a WinuxCmd `--opt=value` inline value
/// with `std::from_chars(std::int64_t)`: an optional '-', decimal digits,
/// the whole token consumed. That is also what the GNU oracle does: vim's
/// two-character match reads `--cols=8x` as `-c ols=8x`, strtol returns 0
/// and the option re-defaults — one of the faces the dispatcher rejects so
/// the product keeps the 1.x behavior (`--cols=8x` rc 1).
fn inline_decimal(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    let (neg, digits) = match bytes.first() {
        Some(b'-') => (true, &bytes[1..]),
        _ => (false, bytes),
    };
    if digits.is_empty() {
        return None;
    }
    let mut acc: u64 = 0;
    for &c in digits {
        if !c.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add(u64::from(c - b'0'))?;
    }
    let max = i64::MAX as u64;
    if neg {
        if acc > max + 1 {
            None
        } else if acc == max + 1 {
            Some(i64::MIN)
        } else {
            Some(-(acc as i64))
        }
    } else if acc > max {
        None
    } else {
        Some(acc as i64)
    }
}

/// A long valued option's value, both spellings on the oracle's own terms.
/// `--opt=value` keeps the 1.x inline reading ([`inline_decimal`], plain
/// decimal, optional '-'); a separate token keeps vim's strtol base-0
/// reading (`--cols 0x10` is 16, `--cols 010` is 8, `--cols x` is 0 and
/// re-defaults). A value the 1.x inline parse rejects is rc 1 with the
/// oracle's usage block.
fn long_value(io: &mut Io, value: &str, has_inline: bool) -> Result<i64, u32> {
    if has_inline {
        return inline_decimal(value).ok_or_else(|| {
            let _ = io.stderr.write_all(USAGE.as_bytes());
            1
        });
    }
    Ok(strtol0_or_zero(value))
}

/// vim's `strtol(..., NULL, 0)`: leading blanks, optional sign, 0x hex,
/// leading-0 octal, else decimal; a token with no digits is 0 (glibc's
/// value, and vim re-defaults on it).
fn strtol0_or_zero(s: &str) -> i64 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let base: u32;
    if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] | 0x20) == b'x' {
        if i + 2 < b.len() && (b[i + 2] as char).is_ascii_hexdigit() {
            i += 2;
            base = 16;
        } else {
            return 0;
        }
    } else if i < b.len() && b[i] == b'0' {
        base = 8;
    } else {
        base = 10;
    }
    let mut acc: u64 = 0;
    while i < b.len() {
        let d = match (b[i] as char).to_digit(base) {
            Some(d) => d as u64,
            None => break,
        };
        acc = acc.saturating_mul(u64::from(base)).saturating_add(d);
        i += 1;
    }
    if neg {
        acc = acc.wrapping_neg();
    }
    acc as i64
}

/// glibc `strtoul(..., NULL, 0)`: leading whitespace skipped, optional
/// sign, 0x/0X hex, leading-0 octal, else decimal; saturates at u64::MAX;
/// a leading '-' negates with unsigned wraparound (so `-o -5` is
/// 0xffff...fb, exactly like the oracle's strtoul).
fn c_strtoul0(s: &str) -> u64 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let base: u64;
    if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] | 0x20) == b'x' {
        if i + 2 >= b.len() || !(b[i + 2] as char).is_ascii_hexdigit() {
            return 0; // strtol parses the bare leading 0
        }
        i += 2;
        base = 16;
    } else if i < b.len() && b[i] == b'0' {
        base = 8;
    } else {
        base = 10;
    }
    let mut acc: u64 = 0;
    while i < b.len() {
        let d = match (b[i] as char).to_digit(base as u32) {
            Some(d) => d as u64,
            None => break,
        };
        acc = acc.saturating_mul(base).saturating_add(d);
        i += 1;
    }
    if neg {
        acc.wrapping_neg()
    } else {
        acc
    }
}

/// glibc `strtol(..., NULL, 0)`: the magnitude of the same parse with the
/// sign applied — exact up to LONG_MAX, saturating at LONG_MAX / LONG_MIN.
/// (`c_strtoul0` already returns the two's complement for a negative
/// token, so the magnitude is taken from the digits alone.)
fn c_strtol0(s: &str) -> i64 {
    let t = s.trim_start();
    let neg = t.starts_with('-');
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    let mag = c_strtoul0(digits);
    match (neg, mag) {
        (false, m) => m.min(i64::MAX as u64) as i64,
        (true, m) if m <= i64::MAX as u64 => -(m as i64),
        (true, _) => i64::MIN,
    }
}

/// `(int)strtol(..., NULL, 0)` — vim xxd stores `-c` and `-g` in an `int`,
/// so the long is truncated to 32 bits first: `-c 4294967312` is
/// `(int)4294967312 == 16` columns in the oracle, not an error, and the
/// LONG_MIN of a negative overflow arrives as 0 (the type default).
fn c_int_strtol0(s: &str) -> i64 {
    c_strtol0(s) as i32 as i64
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn include_identifier(val: &str, capitalize: bool) -> String {
    let mut id: String = val
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                if capitalize {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            } else {
                '_'
            }
        })
        .collect();
    if id.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
        id.insert_str(0, "__");
    }
    id
}

/// vim xxd.c `xxdline`: print line `l`; `nz == 0` marks an all-zero line
/// under autoskip. Runs of zeros collapse: one zero line prints in full,
/// two print in full, three or more print the first line then a `*` —
/// except at end of input, where the flush (nz = -1) shows the tail
/// instead of the `*` (probed: 3 zero lines at EOF print all three).
fn xxdline(
    out: &mut Vec<u8>,
    zero_seen: &mut i32,
    z_line: &mut Option<Vec<u8>>,
    l: &[u8],
    nz: i32,
) {
    if nz == 0 && *zero_seen == 1 {
        *z_line = Some(l.to_vec());
    }
    let entered = nz != 0 || *zero_seen == 0;
    if nz == 0 {
        *zero_seen += 1;
    }
    if entered {
        if nz != 0 {
            if nz < 0 {
                *zero_seen -= 1;
            }
            if *zero_seen == 2 {
                out.extend_from_slice(z_line.as_deref().unwrap_or(&[]));
            }
            if *zero_seen > 2 {
                out.extend_from_slice(b"*\n");
            }
        }
        if nz >= 0 || *zero_seen > 0 {
            out.extend_from_slice(l);
        }
        if nz != 0 {
            *zero_seen = 0;
        }
    }
}

/// The HEX_NORMAL / HEX_BITS / HEX_LITTLEENDIAN line renderer: builds each
/// line in a space-padded buffer exactly like xxd.c's static `l` — hex
/// cells at `addrlen + 1 + (grplen * x) / octspergrp` (x xor-reversed per
/// group with -e), the data area pinned to its full-line width, and the
/// ASCII gutter at `width + addrlen + 3 + p`, the line truncated right
/// after the last gutter byte.
struct LineState {
    out: Vec<u8>,
    zero_seen: i32,
    z_line: Option<Vec<u8>>,
    last_completed: Option<Vec<u8>>,
}

fn render_dump(
    data: &[u8],
    hextype: HexType,
    cols: usize,
    g: usize,
    upper: bool,
    decimal: bool,
    autoskip: bool,
    seek_pos: u64,
    displayoff: u64,
) -> Vec<u8> {
    let le = hextype == HexType::LittleEndian;
    let bits = hextype == HexType::Bits;
    let grplen = if bits { 8 * g + 1 } else { 2 * g + 1 };
    let data_width = if le {
        grplen * ((cols + g - 1) / g)
    } else {
        (grplen * cols - 1) / g
    };
    let hexx: &[u8; 16] = if upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let mut st = LineState {
        out: Vec::new(),
        zero_seen: 0,
        z_line: None,
        last_completed: None,
    };
    let mut nonzero = 0usize;
    let mut p = 0usize;
    let mut n: u64 = 0;
    let mut line: Vec<u8> = Vec::new();
    let mut addrlen = 0usize;
    for (i, &e) in data.iter().enumerate() {
        let _ = i;
        if p == 0 {
            let addr = n.wrapping_add(seek_pos).wrapping_add(displayoff);
            let addr_s = if decimal {
                // xxd.c prints the unsigned long through "%08ld": past
                // LONG_MAX the address is a negative decimal (9.2.1417
                // switched to "%08lu" — an oracle-divergent face; the gate
                // oracle's signed rendering is the one kept here).
                format!("{:08}:", addr as i64)
            } else {
                format!("{addr:08x}:")
            };
            addrlen = addr_s.len();
            line = vec![b' '; addrlen + data_width + cols + 5];
            line[..addrlen].copy_from_slice(addr_s.as_bytes());
        }
        let x = if le { p ^ (g - 1) } else { p };
        let c = addrlen + 1 + (grplen * x) / g;
        if bits {
            for k in 0..8 {
                line[c + k] = if e & (1 << (7 - k)) != 0 { b'1' } else { b'0' };
            }
        } else {
            line[c] = hexx[(e >> 4) as usize];
            line[c + 1] = hexx[(e & 0xf) as usize];
        }
        if e != 0 {
            nonzero += 1;
        }
        let cg = data_width + addrlen + 3 + p;
        line[cg] = if e > 31 && e < 127 { e } else { b'.' };
        n = n.wrapping_add(1);
        p += 1;
        if p == cols {
            line.truncate(data_width + addrlen + 3 + cols);
            line.push(b'\n');
            let nz: i32 = if autoskip { nonzero as i32 } else { 1 };
            xxdline(&mut st.out, &mut st.zero_seen, &mut st.z_line, &line, nz);
            st.last_completed = Some(line.clone());
            nonzero = 0;
            p = 0;
        }
    }
    if p != 0 {
        line.truncate(data_width + addrlen + 3 + p);
        line.push(b'\n');
        xxdline(&mut st.out, &mut st.zero_seen, &mut st.z_line, &line, 1);
    } else if autoskip {
        // vim xxd.c: last chance to flush out suppressed lines — the flush
        // re-feeds the LAST COMPLETED line as `l`.
        let l = st.last_completed.clone().unwrap_or_default();
        xxdline(&mut st.out, &mut st.zero_seen, &mut st.z_line, &l, -1);
    }
    st.out
}

fn render_postscript(data: &[u8], cols: usize, upper: bool) -> Vec<u8> {
    let hexx: &[u8; 16] = if upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let mut out = Vec::new();
    let mut p = cols; // vim xxd.c: `p = cols` before the loop
    for &e in data {
        out.push(hexx[(e >> 4) as usize]);
        out.push(hexx[(e & 0xf) as usize]);
        if cols > 0 {
            p -= 1;
            if p == 0 {
                out.push(b'\n');
                p = cols;
            }
        }
    }
    if cols == 0 || p < cols {
        out.push(b'\n');
    }
    out
}

fn render_include(
    data: &[u8],
    cols: usize,
    upper: bool,
    capitalize: bool,
    varname: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::new();
    let ident = varname.map(|v| include_identifier(v, capitalize));
    if let Some(id) = &ident {
        let _ = writeln!(out, "unsigned char {id}[] = {{");
    }
    let mut p = 0usize;
    for &e in data {
        if p % cols != 0 {
            out.extend_from_slice(b", ");
        } else if p == 0 {
            out.extend_from_slice(b"  ");
        } else {
            out.extend_from_slice(b",\n  ");
        }
        if upper {
            let _ = write!(out, "0X{e:02X}");
        } else {
            let _ = write!(out, "0x{e:02x}");
        }
        p += 1;
    }
    if p > 0 {
        out.push(b'\n');
    }
    if let Some(id) = &ident {
        let _ = writeln!(out, "}};");
        let kw = if capitalize { "LEN" } else { "len" };
        let _ = writeln!(out, "unsigned int {id}_{kw} = {p};");
    }
    out
}

/// Consume input up to and including the next '\n'; returns the new cursor
/// and the char vim xxd.c's skip_to_eol returned ('\n', or EOF = None).
fn skip_to_eol(input: &[u8], mut it: usize) -> (usize, Option<u8>) {
    while it < input.len() {
        let c = input[it];
        it += 1;
        if c == b'\n' {
            return (it, Some(c));
        }
    }
    (it, None)
}

/// The reverse output. vim xxd writes the reverted bytes through a FILE*
/// and at every address gap first tries `fseek(fpo, gap, SEEK_CUR)`: on a
/// seekable output the gap is skipped rather than written (a new file
/// keeps holes, an existing outfile keeps the bytes already there), and a
/// backwards address simply rewinds and overwrites, rc 0. Only when the
/// seek fails — a terminal, a pipe — does the fallback NUL-pad the gap and
/// refuse to go backwards (rc 5). The host contract carries no stdout
/// class, so the body picks the sink from what it knows: the outfile
/// operand is a real file (seeked for real), a terminal stdout cannot
/// seek, and every other stdout is modelled as the fresh regular file a
/// `>` redirect gives the oracle (the gate's `.out` face). The one
/// residual difference is a pipe fed a backwards patch: the oracle stops
/// after the prefix with rc 5, this body delivers the patched image with
/// rc 0; a forward gap is byte-identical either way.
trait RevOut {
    /// `fseek(fpo, to - from, SEEK_CUR) >= 0`; on success the output
    /// position is `to`.
    fn seek(&mut self, from: i64, to: i64) -> io::Result<bool>;
    /// `putc_or_die(byte, fpo)` at the current output position.
    fn put(&mut self, byte: u8) -> io::Result<()>;
}

/// The outfile operand: the real file, opened like the oracle's
/// `OPEN(argv[2], O_WRONLY | O_CREAT)` (no truncation — a revert patches).
struct FileRevOut {
    w: io::BufWriter<std::fs::File>,
}

impl RevOut for FileRevOut {
    fn seek(&mut self, from: i64, to: i64) -> io::Result<bool> {
        // SEEK_CUR by (to - from). The oracle's fseek fails for a delta
        // that leaves the long range or lands before the start of the
        // file; BufWriter::seek flushes first, like the fflush before it.
        match to.checked_sub(from) {
            Some(delta) if to >= 0 => Ok(self.w.seek(SeekFrom::Current(delta)).is_ok()),
            _ => Ok(false),
        }
    }

    fn put(&mut self, byte: u8) -> io::Result<()> {
        self.w.write_all(&[byte])
    }
}

/// Stdout modelled as the fresh regular file of a `>` redirect: the
/// written runs are kept sparse, so a forward gap costs nothing and a
/// backwards address overwrites in place.
#[derive(Default)]
struct ImageRevOut {
    /// contiguous written runs keyed by their start offset
    runs: BTreeMap<u64, Vec<u8>>,
    /// one past the last byte ever written: the file's size, since a seek
    /// past the last write does not extend the file
    end: u64,
    pos: u64,
}

impl ImageRevOut {
    fn write_at(&mut self, pos: u64, byte: u8) {
        enum Place {
            Inside(u64, usize),
            Append(u64),
            New,
        }
        // The only run that can hold or touch `pos` is the last one that
        // starts at or before it.
        let mut place = Place::New;
        if let Some((&start, run)) = self.runs.range(..=pos).next_back() {
            let offset = (pos - start) as usize;
            if offset < run.len() {
                place = Place::Inside(start, offset);
            } else if offset == run.len() {
                place = Place::Append(start);
            }
        }
        match place {
            Place::Inside(start, offset) => self.runs.get_mut(&start).unwrap()[offset] = byte,
            Place::Append(start) => {
                let run = self.runs.get_mut(&start).unwrap();
                run.push(byte);
                let tail = start + run.len() as u64;
                if let Some(next) = self.runs.remove(&tail) {
                    self.runs.get_mut(&start).unwrap().extend_from_slice(&next);
                }
            }
            Place::New => {
                let mut run = Vec::with_capacity(64);
                run.push(byte);
                if let Some(next) = self.runs.remove(&(pos + 1)) {
                    run.extend_from_slice(&next);
                }
                self.runs.insert(pos, run);
            }
        }
        self.end = self.end.max(pos + 1);
    }

    /// The file's bytes: every run in order with NUL holes between them,
    /// up to the last byte ever written.
    fn write_image(&self, out: &mut dyn Write) -> io::Result<()> {
        const CHUNK: usize = 64 * 1024;
        let zeros = [0u8; CHUNK];
        let mut cursor = 0u64;
        for (&start, run) in &self.runs {
            while cursor < start {
                let n = (start - cursor).min(CHUNK as u64) as usize;
                out.write_all(&zeros[..n])?;
                cursor += n as u64;
            }
            out.write_all(run)?;
            cursor += run.len() as u64;
        }
        Ok(())
    }
}

impl RevOut for ImageRevOut {
    fn seek(&mut self, _from: i64, to: i64) -> io::Result<bool> {
        // A negative target is an fseek to before the start of the file.
        if to < 0 {
            return Ok(false);
        }
        self.pos = to as u64;
        Ok(true)
    }

    fn put(&mut self, byte: u8) -> io::Result<()> {
        self.write_at(self.pos, byte);
        self.pos += 1;
        Ok(())
    }
}

/// Stdout on a terminal: fseek fails, so a gap is NUL-padded and a
/// backwards address ends the revert with rc 5.
#[derive(Default)]
struct StreamRevOut {
    buf: Vec<u8>,
}

impl RevOut for StreamRevOut {
    fn seek(&mut self, _from: i64, _to: i64) -> io::Result<bool> {
        Ok(false)
    }

    fn put(&mut self, byte: u8) -> io::Result<()> {
        self.buf.push(byte);
        Ok(())
    }
}

/// Why [`huntype`] stopped early. Both faces stream what was decoded
/// before them, exactly like xxd.c's error_exit after its putc_or_die's.
enum RevError {
    /// "Sorry, cannot seek backwards." — exit 5
    Backwards,
    /// a putc or fflush failed — perror_exit(3)
    Write(io::Error),
}

/// vim xxd.c `huntype`: the reverse parser. The address is the leading hex
/// run of each line; once `cols` bytes of data are decoded the rest of the
/// line is skipped as garbage. `have_off` is the output position and
/// `want_off` the address of the next byte; an address gap first moves the
/// output through [`RevOut::seek`] and NUL-pads it only when that seek
/// fails (#1950 item 9 — a forward gap into a fresh output is NULs, into
/// an existing outfile it leaves the bytes already there).
fn huntype(
    input: &[u8],
    cols: usize,
    hextype: HexType,
    base_off: i64,
    out: &mut dyn RevOut,
) -> Result<(), RevError> {
    let ps = hextype == HexType::PostScript;
    let bits = hextype == HexType::Bits;
    let mut ign_garb = true;
    let mut n1: i32 = -1;
    let mut n2: i32 = -1;
    let mut n3: i32 = -1;
    let mut p = cols;
    let mut b: u32 = 0;
    let mut bcnt = 0usize;
    let mut have_off: i64 = 0;
    let mut want_off: i64 = 0;
    let mut it = 0usize;
    let mut c: u8;
    while it < input.len() {
        c = input[it];
        it += 1;
        if c == b'\r' {
            continue;
        }
        if ps && (c == b' ' || c == b'\n' || c == b'\t') {
            continue;
        }
        if !bits {
            n3 = n2;
            n2 = n1;
            n1 = hex_nibble(c).map_or(-1, |v| v as i32);
            if n1 < 0 && ign_garb {
                continue;
            }
        } else {
            n1 = hex_nibble(c).map_or(-1, |v| v as i32);
            if n1 < 0 && ign_garb {
                continue;
            }
            let bt = match c {
                b'0' => 0,
                b'1' => 1,
                _ => -1,
            };
            if bt != -1 {
                b = (b << 1) | bt as u32;
                bcnt += 1;
            }
        }
        ign_garb = false;

        if !ps && p >= cols {
            // address phase: the leading hex run of the line
            if n1 < 0 {
                p = 0;
                if bits {
                    bcnt = 0;
                }
                continue;
            }
            want_off = want_off.wrapping_shl(4).wrapping_add(n1 as i64);
            continue;
        }

        let target = base_off.wrapping_add(want_off);
        if target != have_off {
            // fflush(fpo); fseek(fpo, target - have_off, SEEK_CUR)
            if out.seek(have_off, target).map_err(RevError::Write)? {
                have_off = target;
            }
            if target < have_off {
                return Err(RevError::Backwards);
            }
            while have_off < target {
                out.put(0).map_err(RevError::Write)?;
                have_off += 1;
            }
        }

        let mut eol = false;
        if !bits {
            if n2 >= 0 && n1 >= 0 {
                out.put((((n2 << 4) | n1) & 0xff) as u8)
                    .map_err(RevError::Write)?;
                have_off += 1;
                want_off += 1;
                n1 = -1;
                if !ps {
                    p += 1;
                    if p >= cols {
                        // skip the rest of the line as garbage
                        let (ni, ch) = skip_to_eol(input, it);
                        it = ni;
                        eol = ch.is_some();
                    }
                }
            } else if n1 < 0 && n2 < 0 && n3 < 0 {
                // already stumbled into garbage, skip line, wait and see
                let (ni, ch) = skip_to_eol(input, it);
                it = ni;
                eol = ch.is_some();
            }
        } else if bcnt == 8 {
            out.put(b as u8).map_err(RevError::Write)?;
            have_off += 1;
            want_off += 1;
            b = 0;
            bcnt = 0;
            p += 1;
            if p >= cols {
                let (ni, ch) = skip_to_eol(input, it);
                it = ni;
                eol = ch.is_some();
            }
        }

        if eol || c == b'\n' {
            if !ps {
                want_off = 0;
            }
            p = cols;
            ign_garb = true;
        }
    }
    Ok(())
}

pub fn xxd_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut cfg = Config::default();
    let mut positionals: Vec<String> = Vec::new();
    let mut idx = 0usize;
    let mut end_of_opts = false;

    while idx < args.len() {
        let arg = args[idx].to_string_lossy().into_owned();
        if end_of_opts {
            positionals.push(arg);
            idx += 1;
            continue;
        }
        if arg == "--" {
            end_of_opts = true;
            idx += 1;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            // WinuxCmd long spellings. The 1.x table documented ten
            // (`--reverse`, `--plain`, `--cols`, `--len`, `--seek`,
            // `--offset`, `--upper-case`, `--group`, `--include`, `--name`)
            // and the #1950 faces added five more (`--autoskip`, `--bits`,
            // `--little-endian`, `--decimal`, `--capitalize`); every proper
            // prefix of a documented name is accepted here too (`--rev`,
            // `--pl`, `--c 8`, ...). Vim itself has no long options: it
            // strips the second '-' and matches two characters, so any
            // `--h...` token is `-h` (usage, rc 1) and any `--v...` token is
            // `-v` (version line, rc 0) — the two families the oracle
            // answers without a WinuxCmd spelling. The product dispatcher
            // expands this table before the body runs (dispatcher.cppm), so
            // the body is the driver face's (and post-expansion product's)
            // contract.
            let (raw_name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };
            let has_inline = inline.is_some();
            if raw_name == "help" {
                if has_inline {
                    return usage_fail(io);
                }
                if args.len() == 1 {
                    // The sole --help slot belongs to the product's branded
                    // dispatcher answer; the driver keeps the status the
                    // `win` gate row xx52 compares (r_rc == c_rc == 0) and
                    // prints the usage block rather than nothing.
                    let _ = io.stderr.write_all(USAGE.as_bytes());
                    return Ok(0);
                }
                return usage_fail(io);
            }
            if raw_name == "version" {
                // GNU's two-character match reads `--version=x` as -v too
                // (version line, rc 0); the product dispatcher keeps the
                // 1.x "doesn't allow an argument" for the inline spelling.
                return version_answer(io);
            }
            let name: &str = match resolve_long(raw_name) {
                Some(canonical) => canonical,
                None => {
                    let _ = usage_error(ctx, io, "xxd", &argopt::unrecognized_option(ctx, &arg));
                    return Ok(1);
                }
            };
            match name {
                "reverse" => {
                    cfg.reverse = true;
                }
                "plain" => {
                    cfg.hextype = HexType::PostScript;
                }
                "upper-case" => {
                    cfg.upper_case = true;
                }
                "include" => {
                    cfg.hextype = HexType::CInclude;
                }
                "autoskip" | "bits" | "little-endian" | "decimal" | "capitalize" => {
                    // GNU reads `--bits=1` as -b (rc 0); the 1.x product
                    // table did not declare these at all and its rejection
                    // is restored by the dispatcher pre-scan.
                    match name {
                        "autoskip" => cfg.autoskip = !cfg.autoskip,
                        "bits" => cfg.hextype = HexType::Bits,
                        "little-endian" => cfg.hextype = HexType::LittleEndian,
                        "decimal" => cfg.decimal_offset = true,
                        _ => cfg.capitalize = true,
                    }
                }
                "name" => {
                    let Some(v) = take_val(inline, args, &mut idx) else {
                        return missing_long(ctx, io, "--name");
                    };
                    cfg.name = Some(v);
                }
                "len" => {
                    let Some(v) = take_val(inline, args, &mut idx) else {
                        return missing_long(ctx, io, "--len");
                    };
                    cfg.length = Some(match long_value(io, &v, has_inline) {
                        Ok(n) => n,
                        Err(rc) => return Ok(rc),
                    });
                }
                "seek" => {
                    let Some(v) = take_val(inline, args, &mut idx) else {
                        return missing_long(ctx, io, "--seek");
                    };
                    let n = match long_value(io, &v, has_inline) {
                        Ok(n) => n,
                        Err(rc) => return Ok(rc),
                    };
                    if has_inline {
                        // A 1.x inline int: an absolute seek; a negative
                        // value was ignored by the 1.x table (base product
                        // kept seek 0), not a from-end seek.
                        cfg.relseek = false;
                        cfg.negseek = false;
                        cfg.seekoff = n.max(0);
                    } else {
                        parse_seek(&v, &mut cfg);
                    }
                }
                "offset" => {
                    let Some(v) = take_val(inline, args, &mut idx) else {
                        return missing_long(ctx, io, "--offset");
                    };
                    let n = match long_value(io, &v, has_inline) {
                        Ok(n) => n,
                        Err(rc) => return Ok(rc),
                    };
                    cfg.displayoff = if has_inline {
                        // The 1.x table ignored a negative inline offset
                        // (base product showed address 0); a separate token
                        // keeps strtoul's unsigned wrap.
                        if n < 0 {
                            0
                        } else {
                            n as u64
                        }
                    } else {
                        c_strtoul0(v.strip_prefix('+').unwrap_or(&v))
                    };
                }
                "cols" => {
                    let Some(v) = take_val(inline, args, &mut idx) else {
                        return missing_long(ctx, io, "--cols");
                    };
                    let n = match long_value(io, &v, has_inline) {
                        Ok(n) => n,
                        Err(rc) => return Ok(rc),
                    };
                    if has_inline {
                        // 1.x inline int: a count below 1 keeps the base
                        // table's "invalid column count" diagnostic; a
                        // positive count then takes the oracle's (int)
                        // truncation (xxd.c keeps cols in an int; #1950
                        // item 6), and a count above COLS_MAX falls through
                        // to the shared max-columns check with the oracle's
                        // wording.
                        if n < 1 {
                            // GNU `--cols=0` / `--cols=-8` is the usage
                            // error (rc 1, empty stdout); the 1.x product
                            // wording is restored by the dispatcher.
                            return usage_fail(io);
                        }
                        cfg.colsgiven = true;
                        cfg.cols = n as i32 as i64;
                    } else {
                        cfg.colsgiven = true;
                        cfg.cols = c_int_strtol0(&v);
                    }
                }
                "group" => {
                    let Some(v) = take_val(inline, args, &mut idx) else {
                        return missing_long(ctx, io, "--group");
                    };
                    let n = match long_value(io, &v, has_inline) {
                        Ok(n) => n,
                        Err(rc) => return Ok(rc),
                    };
                    if has_inline {
                        // 1.x inline int: a value >= 1 is the group width
                        // (int-truncated like -g, #1950 item 7), below 1
                        // falls back to the default 2 (base product).
                        let g = n as i32 as i64;
                        cfg.octspergrp = Some(if n < 1 || g < 1 { 2 } else { g });
                    } else {
                        cfg.octspergrp = Some(c_int_strtol0(&v));
                    }
                }
                "version" => return version_answer(io),
                _ => {
                    let _ = usage_error(ctx, io, "xxd", &argopt::unrecognized_option(ctx, &arg));
                    return Ok(1);
                }
            }
            idx += 1;
            continue;
        }

        // vim xxd.c: the first operand ends the option scan; everything
        // after it is the infile/outfile operand pair, even when it looks
        // like an option.
        if arg == "-" || !arg.starts_with('-') {
            for a in &args[idx..] {
                positionals.push(a.to_string_lossy().into_owned());
            }
            break;
        }

        match arg.get(..2).unwrap_or(arg.as_str()) {
            "-a" => cfg.autoskip = !cfg.autoskip,
            "-b" => cfg.hextype = HexType::Bits,
            "-e" => cfg.hextype = HexType::LittleEndian,
            "-u" => cfg.upper_case = true,
            "-p" => cfg.hextype = HexType::PostScript,
            "-i" => cfg.hextype = HexType::CInclude,
            "-C" => cfg.capitalize = true,
            "-d" => cfg.decimal_offset = true,
            "-r" => cfg.reverse = true,
            "-v" => {
                let _ = writeln!(io.stderr, "{VERSION}");
                let _ = io.stderr.flush();
                return Ok(0);
            }
            "-c" => {
                let rest = &arg[2..];
                if !rest.is_empty() && rest.starts_with("apitalize") {
                    cfg.capitalize = true;
                } else if !rest.is_empty() && !rest.starts_with("ols") {
                    cfg.colsgiven = true;
                    cfg.cols = c_int_strtol0(rest);
                } else {
                    let Some(v) = args.get(idx + 1) else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "xxd",
                            &argopt::short_option_requires_argument(ctx, "c"),
                        );
                        return Ok(1);
                    };
                    let v = v.to_string_lossy().into_owned();
                    cfg.colsgiven = true;
                    cfg.cols = c_int_strtol0(&v);
                    idx += 1;
                }
            }
            "-g" => {
                let rest = &arg[2..];
                if !rest.is_empty() && !rest.starts_with("roup") {
                    cfg.octspergrp = Some(c_int_strtol0(rest));
                } else {
                    let Some(v) = args.get(idx + 1) else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "xxd",
                            &argopt::short_option_requires_argument(ctx, "g"),
                        );
                        return Ok(1);
                    };
                    let v = v.to_string_lossy().into_owned();
                    cfg.octspergrp = Some(c_int_strtol0(&v));
                    idx += 1;
                }
            }
            "-o" => {
                let rest = &arg[2..];
                if !rest.is_empty() && !rest.starts_with("ffset") {
                    cfg.displayoff = c_strtoul0(rest);
                } else {
                    let Some(v) = args.get(idx + 1) else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "xxd",
                            &argopt::short_option_requires_argument(ctx, "o"),
                        );
                        return Ok(1);
                    };
                    let v = v.to_string_lossy().into_owned();
                    let neg = v.starts_with('-');
                    let digits = v.strip_prefix(['+', '-']).unwrap_or(&v);
                    let mag = c_strtoul0(digits);
                    cfg.displayoff = if neg { mag.wrapping_neg() } else { mag };
                    idx += 1;
                }
            }
            "-s" => {
                let rest = &arg[2..];
                if !rest.is_empty() && !rest.starts_with("kip") && !rest.starts_with("eek") {
                    parse_seek(rest, &mut cfg);
                } else {
                    let Some(v) = args.get(idx + 1) else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "xxd",
                            &argopt::short_option_requires_argument(ctx, "s"),
                        );
                        return Ok(1);
                    };
                    let v = v.to_string_lossy().into_owned();
                    parse_seek(&v, &mut cfg);
                    idx += 1;
                }
            }
            "-l" => {
                let rest = &arg[2..];
                if !rest.is_empty() && !rest.starts_with("en") {
                    cfg.length = Some(c_strtol0(rest));
                } else {
                    let Some(v) = args.get(idx + 1) else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "xxd",
                            &argopt::short_option_requires_argument(ctx, "l"),
                        );
                        return Ok(1);
                    };
                    let v = v.to_string_lossy().into_owned();
                    cfg.length = Some(c_strtol0(&v));
                    idx += 1;
                }
            }
            "-n" => {
                let rest = &arg[2..];
                if !rest.is_empty() && !rest.starts_with("ame") {
                    cfg.name = Some(rest.to_string());
                } else {
                    let Some(v) = args.get(idx + 1) else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "xxd",
                            &argopt::short_option_requires_argument(ctx, "n"),
                        );
                        return Ok(1);
                    };
                    cfg.name = Some(v.to_string_lossy().into_owned());
                    idx += 1;
                }
            }
            _ => {
                let option: String = arg.chars().skip(1).take(1).collect();
                let _ = usage_error(ctx, io, "xxd", &argopt::invalid_option(ctx, &option));
                return Ok(1);
            }
        }
        idx += 1;
    }
    // vim xxd.c defaults: -c 0 (or a bare -c) re-defaults by type; -ps 30,
    // -i 12, -b 6, default/LE 16.
    if !cfg.colsgiven || (cfg.cols == 0 && cfg.hextype != HexType::PostScript) {
        cfg.cols = match cfg.hextype {
            HexType::PostScript => 30,
            HexType::CInclude => 12,
            HexType::Bits => 6,
            _ => 16,
        };
    }
    let mut octspergrp = cfg.octspergrp.unwrap_or(-1);
    if octspergrp < 0 {
        // vim xxd.c line 852: the -1 sentinel AND any negative -g value
        // both re-default by type (-g -3 behaves as if -g was never given).
        octspergrp = match cfg.hextype {
            HexType::Bits => 1,
            HexType::Normal => 2,
            HexType::LittleEndian => 4,
            _ => 0,
        };
    }
    if (cfg.hextype == HexType::PostScript && cfg.cols < 0)
        || (cfg.hextype != HexType::PostScript && cfg.cols < 1)
        || (matches!(
            cfg.hextype,
            HexType::Normal | HexType::Bits | HexType::LittleEndian
        ) && cfg.cols > COLS_MAX)
    {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.xxd.error.invalid_columns",
                "xxd: invalid number of columns (max. {max}).",
                max = COLS_MAX
            )
        );
        return Ok(1);
    }
    if octspergrp < 1 || octspergrp > cfg.cols {
        octspergrp = cfg.cols;
    }
    if cfg.hextype == HexType::LittleEndian && octspergrp & (octspergrp - 1) != 0 {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.xxd.error.group_power_of_two",
                "xxd: number of octets per group must be a power of 2 with -e."
            )
        );
        return Ok(1);
    }

    if positionals.len() > 2 {
        let extra = crate::messages::extra_operand(ctx, &positionals[2]);
        let _ = usage_error(ctx, io, "xxd", &extra);
        return Ok(1);
    }
    if let Some(first) = positionals.first() {
        if crate::glob::contains_wildcard(first) {
            if let Some(expanded) = crate::glob::glob_expand_in(ctx, first) {
                if !expanded.is_empty() {
                    cfg.input_file = expanded[0].clone();
                } else {
                    cfg.input_file = first.clone();
                }
            } else {
                cfg.input_file = first.clone();
            }
        } else {
            cfg.input_file = first.clone();
        }
    }
    cfg.output_file = positionals.get(1).cloned();

    // Read the whole input. vim xxd reads it streaming; the driver model
    // buffers, so the -s faces below replay the FILE side of the oracle
    // (fseek + ftell), which is what the gate's .stdin redirects exercise.
    let mut data = if cfg.input_file == "-" {
        let mut buf = Vec::new();
        if let Err(e) = io.stdin.read_to_end(&mut buf) {
            fail_reason(ctx, io, &e);
            return Ok(2);
        }
        buf
    } else {
        match crate::fsutil::read_operand_all(ctx, &cfg.input_file) {
            Ok(b) => b,
            Err(e) => {
                fail_open(ctx, io, &cfg.input_file, &e);
                return Ok(2);
            }
        }
    };

    // vim xxd.c: the revert switch runs after both files are open. -e/-i
    // have no reverse mode; -s only shifts the patch base, it never skips
    // reverse input.
    if cfg.reverse {
        if !matches!(
            cfg.hextype,
            HexType::Normal | HexType::PostScript | HexType::Bits
        ) {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.xxd.error.invalid_hex_dump",
                    "xxd: Sorry, cannot revert this type of hexdump"
                )
            );
            return Ok(255);
        }
        let base_off = if cfg.negseek {
            cfg.seekoff.wrapping_neg()
        } else {
            cfg.seekoff
        };
        let cols = cfg.cols.max(1) as usize;
        return match cfg.output_file.as_deref() {
            Some(path) if path != "-" => {
                revert_into_file(ctx, io, path, &data, cols, cfg.hextype, base_off)
            }
            _ => revert_to_stdout(ctx, io, &data, cols, cfg.hextype, base_off),
        };
    }

    // Dump-mode seek, FILE semantics: fseek(SET/CUR, N) lands at N even
    // past EOF (empty dump, rc 0); fseek(END, -N) fails when N exceeds the
    // input ("Sorry, cannot seek.", rc 4).
    let mut seek_pos: u64 = 0;
    if cfg.seekoff != 0 || cfg.negseek || !cfg.relseek {
        if cfg.relseek && cfg.negseek {
            // `-s +-N` is fseek(fp, -N, SEEK_CUR) on a freshly opened
            // input at position 0: N is never reached and the read
            // fallback meets EOF at once — "Sorry, cannot seek.", rc 4.
            if cfg.seekoff > 0 {
                cannot_seek(ctx, io);
                return Ok(4);
            }
        } else if cfg.negseek {
            let n = (cfg.seekoff.unsigned_abs()).min(u64::MAX);
            if n > data.len() as u64 {
                cannot_seek(ctx, io);
                return Ok(4);
            }
            seek_pos = (data.len() as u64) - n;
        } else {
            let n = cfg.seekoff.max(0) as u64;
            if n >= data.len() as u64 {
                data.clear();
            }
            seek_pos = n;
        }
        if seek_pos > 0 && !data.is_empty() {
            data.drain(..seek_pos as usize);
        }
    }

    let length: Option<usize> = cfg
        .length
        .filter(|&l| l >= 0)
        .map(|l| (l as usize).min(data.len()));
    let view: &[u8] = match length {
        Some(l) => &data[..l],
        None => &data,
    };

    let rendered = match cfg.hextype {
        HexType::CInclude => {
            // A user-set variable name overrides the stdin case; otherwise
            // vim xxd names the array after the infile operand as given.
            let varname = match cfg.name.as_deref() {
                Some(n) => Some(n.to_string()),
                None => {
                    if cfg.input_file != "-" {
                        Some(cfg.input_file.clone())
                    } else {
                        None
                    }
                }
            };
            render_include(
                view,
                cfg.cols.max(1) as usize,
                cfg.upper_case,
                cfg.capitalize,
                varname.as_deref(),
            )
        }
        HexType::PostScript => render_postscript(view, cfg.cols.max(0) as usize, cfg.upper_case),
        _ => render_dump(
            view,
            cfg.hextype,
            cfg.cols.max(1) as usize,
            octspergrp.max(1) as usize,
            cfg.upper_case,
            cfg.decimal_offset,
            cfg.autoskip,
            seek_pos,
            cfg.displayoff,
        ),
    };
    write_dump(io, ctx, &cfg, &rendered)
}

/// `perror_exit(N)` for a nameless failure: "xxd: <strerror>".
fn fail_reason(ctx: &Ctx, io: &mut Io, e: &io::Error) {
    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.xxd.error.reason",
            "xxd: {reason}",
            reason = crate::fsutil::reason(e)
        )
    );
}

/// `fprintf(stderr, "%s: ", pname); perror(name)`: the infile face. perror
/// omits the "name: " part for an empty name. The `tr!` macro takes a
/// literal key, so the infile and outfile faces spell their calls out.
fn fail_open(ctx: &Ctx, io: &mut Io, name: &str, e: &io::Error) {
    let reason = crate::fsutil::reason(e);
    let _ = if name.is_empty() {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.xxd.error.reason",
                "xxd: {reason}",
                reason = reason
            )
        )
    } else {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.xxd.error.cannot_open",
                "xxd: {name}: {reason}",
                name = name,
                reason = reason
            )
        )
    };
}

/// The outfile face of perror(name): exit 3 where the infile's is exit 2.
fn fail_create(ctx: &Ctx, io: &mut Io, name: &str, e: &io::Error) {
    let reason = crate::fsutil::reason(e);
    let _ = if name.is_empty() {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.xxd.error.reason",
                "xxd: {reason}",
                reason = reason
            )
        )
    } else {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.xxd.error.cannot_create",
                "xxd: {name}: {reason}",
                name = name,
                reason = reason
            )
        )
    };
}

/// `error_exit(4, "Sorry, cannot seek.")`.
fn cannot_seek(ctx: &Ctx, io: &mut Io) {
    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.xxd.error.cannot_seek",
            "xxd: Sorry, cannot seek."
        )
    );
}

/// Write the dump through the outfile operand when one was given (opened
/// create+truncate, like the oracle's `O_TRUNC | O_WRONLY`); "-" and no
/// operand mean stdout. Exit faces: an outfile that cannot be opened is
/// rc 3 (the infile is rc 2), and so is a write that fails.
fn write_dump(io: &mut Io, ctx: &Ctx, cfg: &Config, bytes: &[u8]) -> CmdResult {
    if let Some(path) = &cfg.output_file {
        if path != "-" {
            let mut f = match crate::fsutil::open_write_operand(ctx, path, false) {
                Ok(f) => f,
                Err(e) => {
                    fail_create(ctx, io, path, &e);
                    return Ok(3);
                }
            };
            if let Err(e) = f.write_all(bytes).and_then(|()| f.flush()) {
                fail_reason(ctx, io, &e);
                return Ok(3);
            }
            return Ok(0);
        }
    }
    match io.stdout.write_all(bytes).and_then(|()| io.stdout.flush()) {
        Ok(()) => Ok(0),
        Err(e) => {
            fail_reason(ctx, io, &e);
            Ok(3)
        }
    }
}

/// `xxd -r ... OUTFILE`: the outfile is a real file, so the revert seeks
/// it for real. It is opened like the oracle's `OPEN(argv[2], O_WRONLY |
/// O_CREAT)` — no truncation, a revert patches — and an open failure is
/// exit 3.
fn revert_into_file(
    ctx: &Ctx,
    io: &mut Io,
    path: &str,
    data: &[u8],
    cols: usize,
    hextype: HexType,
    base_off: i64,
) -> CmdResult {
    let file = match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(crate::fsutil::resolve(ctx, path))
    {
        Ok(f) => f,
        Err(e) => {
            fail_create(ctx, io, path, &e);
            return Ok(3);
        }
    };
    let mut sink = FileRevOut {
        w: io::BufWriter::new(file),
    };
    // fclose_or_die: a flush that fails at the end is exit 3 as well.
    let r = huntype(data, cols, hextype, base_off, &mut sink)
        .and_then(|()| sink.w.flush().map_err(RevError::Write));
    revert_status(ctx, io, r)
}

/// `xxd -r ...` on stdout. A terminal cannot seek (the stream sink); any
/// other stdout is modelled as the fresh regular file of a `>` redirect.
fn revert_to_stdout(
    ctx: &Ctx,
    io: &mut Io,
    data: &[u8],
    cols: usize,
    hextype: HexType,
    base_off: i64,
) -> CmdResult {
    let r = if ctx.host.stdio().is_tty(1) {
        let mut sink = StreamRevOut::default();
        let r = huntype(data, cols, hextype, base_off, &mut sink);
        // exit() flushes the stdio buffer: the decoded prefix reaches the
        // terminal before the status.
        let written = io
            .stdout
            .write_all(&sink.buf)
            .and_then(|()| io.stdout.flush())
            .map_err(RevError::Write);
        after_stop(written, r)
    } else {
        let mut sink = ImageRevOut::default();
        let r = huntype(data, cols, hextype, base_off, &mut sink);
        let written = sink
            .write_image(io.stdout)
            .and_then(|()| io.stdout.flush())
            .map_err(RevError::Write);
        after_stop(written, r)
    };
    revert_status(ctx, io, r)
}

/// error_exit's exit() flushes the buffer without looking at it: after a
/// backwards stop only the status matters and the prefix is best effort.
fn after_stop(written: Result<(), RevError>, r: Result<(), RevError>) -> Result<(), RevError> {
    match r {
        stopped @ Err(RevError::Backwards) => {
            let _ = written;
            stopped
        }
        _ => written.and_then(|()| r),
    }
}

/// xxd.c's error_exit: the bytes decoded before the stop are already out.
fn revert_status(ctx: &Ctx, io: &mut Io, r: Result<(), RevError>) -> CmdResult {
    match r {
        Ok(()) => Ok(0),
        Err(RevError::Backwards) => {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.xxd.error.cannot_seek_backwards",
                    "xxd: Sorry, cannot seek backwards."
                )
            );
            Ok(5)
        }
        Err(RevError::Write(e)) => {
            fail_reason(ctx, io, &e);
            Ok(3)
        }
    }
}

/// vim xxd.c `-s` value: relseek when the token starts with '+', negseek on
/// the '-' that follows, magnitude via strtol base 0.
fn parse_seek(v: &str, cfg: &mut Config) {
    cfg.relseek = false;
    cfg.negseek = false;
    let mut rest = v;
    if let Some(r) = rest.strip_prefix('+') {
        cfg.relseek = true;
        rest = r;
    }
    if let Some(r) = rest.strip_prefix('-') {
        cfg.negseek = true;
        rest = r;
    }
    cfg.seekoff = c_strtol0(rest);
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn default_plain_include_and_reverse() {
        let sc = ScratchCtx::new("xxd");
        let ctx = sc.ctx();

        let mut io = MemIo::new("hello");
        assert_eq!(xxd_cmd(&[], &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(
            io.out(),
            "00000000: 6865 6c6c 6f                             hello\n"
        );

        let mut io2 = MemIo::new("68656c6c6f");
        let args2 = vec![OsString::from("-r"), OsString::from("-p")];
        assert_eq!(xxd_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert_eq!(io2.out(), "hello");

        let mut io3 = MemIo::new("hi");
        let args3 = vec![OsString::from("-i")];
        assert_eq!(xxd_cmd(&args3, &mut io3.split(), &ctx).unwrap(), 0);
        assert_eq!(io3.out(), "  0x68, 0x69\n");
    }

    // ---- pinned against the gate oracle: vim-common 9.1.0016, "xxd
    // 2023-10-25 by Juergen Weigert et al." (WSL Ubuntu 24.04) ------------
    //
    // Every expected string below is a byte-for-byte capture of the oracle
    // for the same argv, and each capture was repeated on the 9.2.1417
    // build #1950 names: the two agree on every face pinned here. The gate
    // table (gate/cases/xxd.tsv) carries the same claims three ways. Keep
    // them in step: a change here that the gate still passes means the
    // table lost a row.

    fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
        let sc = ScratchCtx::new("xxd-unit");
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = xxd_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn invalid_short_option_reports_one_complete_character() {
        for (arg, option) in [("-x", "x"), ("-é", "é"), ("-中abc", "中"), ("-🌐", "🌐")] {
            let (rc, out, err) = run(&[arg], "");
            assert_eq!(rc, 1, "{arg}");
            assert!(out.is_empty(), "{arg}");
            assert!(err.contains(&format!("invalid option -- '{option}'")), "{err}");
        }
    }

    /// `run` for stdout that is not UTF-8 (a reverted byte stream).
    fn run_bytes(args: &[&str], stdin: &str) -> (u32, Vec<u8>, String) {
        let sc = ScratchCtx::new("xxd-unit-bytes");
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = xxd_cmd(&owned, &mut io.split(), &ctx).unwrap();
        let err = io.err();
        (r, io.output, err)
    }

    #[test]
    fn default_dump_is_sixteen_bytes_per_line() {
        // xxd f  (f = "hello world 0123456789abcdef")
        let (r, out, err) = run(&[], "hello world 0123456789abcdef");
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert_eq!(
            out,
            "00000000: 6865 6c6c 6f20 776f 726c 6420 3031 3233  hello world 0123\n\
             00000010: 3435 3637 3839 6162 6364 6566            456789abcdef\n"
        );
    }

    #[test]
    fn plain_wraps_at_thirty_bytes() {
        // xxd -p: 60 hex characters per line, and -c still overrides it.
        let (r, out, _) = run(&["-p"], "hello world 0123456789abcdef");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "68656c6c6f20776f726c642030313233343536373839616263646566\n"
        );

        let (r, out, _) = run(&["-p", "-c", "8"], "hello world 0123456789abcdef");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "68656c6c6f20776f\n726c642030313233\n3435363738396162\n63646566\n"
        );
    }

    #[test]
    fn include_emits_array_and_length_symbol() {
        // xxd -i f names the array after the file and appends _len.
        let sc = ScratchCtx::new("xxd-include");
        std::fs::write(sc.path("f"), b"hi").unwrap();
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = vec![OsString::from("-i"), OsString::from("f")];
        assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(
            io.out(),
            "unsigned char f[] = {\n  0x68, 0x69\n};\nunsigned int f_len = 2;\n"
        );

        // -n replaces the derived identifier.
        let mut io2 = MemIo::new("hi");
        let args2 = vec![
            OsString::from("-i"),
            OsString::from("-n"),
            OsString::from("myname"),
        ];
        assert_eq!(xxd_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert_eq!(
            io2.out(),
            "unsigned char myname[] = {\n  0x68, 0x69\n};\n\
                               unsigned int myname_len = 2;\n"
        );
    }

    #[test]
    fn reverse_round_trips_a_dump() {
        // xxd b.bin > h.txt; xxd -r h.txt  must give b.bin back. The fixture
        // keeps the ASCII gutter non-hex: the huntype port ends the data
        // column at cols bytes and skips the rest of the line, so an
        // all-hex gutter is skipped as data-line garbage now (xx35 face),
        // not re-parsed; this fixture still pins the decode itself.
        let sc = ScratchCtx::new("xxd-roundtrip");
        let body: Vec<u8> = vec![
            0x00, 0x01, 0x02, 0x1f, 0x20, 0x7e, 0x7f, 0xc8, 0xff, b'A', b'B', b'C',
        ];
        std::fs::write(sc.path("b.bin"), &body).unwrap();
        let ctx = sc.ctx();

        let mut dump = MemIo::new("");
        let one = vec![OsString::from("b.bin")];
        assert_eq!(xxd_cmd(&one, &mut dump.split(), &ctx).unwrap(), 0);
        std::fs::write(sc.path("h.txt"), dump.output.as_slice()).unwrap();

        let mut decoded = MemIo::new("");
        let rev = vec![OsString::from("-r"), OsString::from("h.txt")];
        assert_eq!(xxd_cmd(&rev, &mut decoded.split(), &ctx).unwrap(), 0);
        assert_eq!(decoded.output, body);
    }

    #[test]
    fn seek_moves_the_displayed_address() {
        // xxd -s 5 f: the address column starts at the seek position
        // (#1950 item 5; the oracle labels the first line 00000005).
        // Captures are the oracle's FILE face: the gate feeds stdin as a
        // .stdin redirect, and fseek(ftell) is what sets the address base.
        let (r, out, _) = run(&["-s", "5"], "hello world 0123456789abcdef");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000005: 2077 6f72 6c64 2030 3132 3334 3536 3738   world 012345678\n\
             00000015: 3961 6263 6465 66                        9abcdef\n"
        );

        // Relative and hex spellings share the strtol base-0 parse.
        let (r, out, _) = run(&["-s", "+5", "-l", "4"], "hello world");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000005: 2077 6f72                                 wor\n"
        );

        let (r, out, _) = run(&["-s", "0x10", "-l", "4"], "hello world 0123456789abcdef");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000010: 3435 3637                                4567\n"
        );

        // -s -N reads the tail and starts the address at len-N (FILE face).
        let (r, out, _) = run(&["-s", "-5"], "hello world");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000006: 776f 726c 64                             world\n"
        );

        // A seek past the end is an empty dump, status 0 (FILE semantics).
        assert_eq!(
            run(&["-s", "999"], "hello"),
            (0, String::new(), String::new())
        );

        // -s -N past the start cannot seek: rc 4.
        let (r, out, err) = run(&["-s", "-999"], "hello");
        assert_eq!(r, 4);
        assert!(out.is_empty());
        assert_eq!(err, "xxd: Sorry, cannot seek.\n");
    }

    #[test]
    fn missing_operand_diagnostic_and_status() {
        // vim xxd: "xxd: nosuch: No such file or directory" with status 2
        // (#1950 item 10; the reason string is this platform's strerror).
        let (r, out, err) = run(&["nosuch"], "");
        assert_eq!(r, 2);
        assert!(out.is_empty());
        assert!(err.starts_with("xxd: nosuch: "));
    }

    #[test]
    fn bits_mode_dumps_binary_digits() {
        // xxd -b -c 4 (#1950 item 1).
        let (r, out, _) = run(&["-b", "-c", "4"], "hello");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 01101000 01100101 01101100 01101100  hell\n\
             00000004: 01101111                             o\n"
        );

        // -b defaults to six bytes per line (colsgiven is false).
        let (r, out, _) = run(&["-b"], "abcdefghij");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 01100001 01100010 01100011 01100100 01100101 01100110  abcdef\n\
             00000006: 01100111 01101000 01101001 01101010                    ghij\n"
        );
    }

    #[test]
    fn little_endian_reverses_byte_order_per_group() {
        // xxd -e -c 8 (#1950 item 2): four-byte groups, byte-reversed; a
        // partial trailing group sits at its xor-computed cell.
        let (r, out, _) = run(&["-e", "-c", "8"], "abcdef");
        assert_eq!(r, 0);
        assert_eq!(out, "00000000: 64636261     6665   abcdef\n");

        let (r, out, _) = run(&["-e"], "0123456789abcdef");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 33323130 37363534 62613938 66656463   0123456789abcdef\n"
        );
    }

    #[test]
    fn autoskip_collapses_zero_lines() {
        // xxd -a (#1950 item 3). Oracle captures: runs of two zero lines
        // print in full; three or more mid-stream collapse to the first
        // line plus '*'; at end of input the flush shows the tail line
        // instead of the star — except the three-line run, which the
        // xxdline flush prints in full (probed quirk).
        let z = "\0".repeat(16);
        let zeros32 = format!("{z}{z}");
        let zeros48 = format!("{zeros32}{z}");
        let zeros64 = format!("{zeros32}{zeros32}");
        let l0 = "00000000: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
        let l1 = "00000010: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
        let l2 = "00000020: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
        let l3 = "00000030: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
        let ab2 = "00000020: 4142                                     AB\n";
        let ab3 = "00000030: 4142                                     AB\n";

        // run of 2 mid-stream: no star
        let (r, out, _) = run(&["-a"], &format!("{zeros32}AB"));
        assert_eq!(r, 0);
        assert_eq!(out, format!("{l0}{l1}{ab2}"));

        // run of 3 mid-stream: first line + '*'
        let (r, out, _) = run(&["-a"], &format!("{zeros48}AB"));
        assert_eq!(r, 0);
        assert_eq!(out, format!("{l0}*\n{ab3}"));

        // 2 zero lines at EOF: both print
        let (r, out, _) = run(&["-a"], &zeros32);
        assert_eq!(r, 0);
        assert_eq!(out, format!("{l0}{l1}"));

        // 3 zero lines at EOF: the flush prints all three (quirk)
        let (r, out, _) = run(&["-a"], &zeros48);
        assert_eq!(r, 0);
        assert_eq!(out, format!("{l0}{l1}{l2}"));

        // 4 zero lines at EOF: first line, '*', last line
        let (r, out, _) = run(&["-a"], &zeros64);
        assert_eq!(r, 0);
        assert_eq!(out, format!("{l0}*\n{l3}"));
    }

    #[test]
    fn version_flag_answers_on_stderr_with_rc_zero() {
        // xxd -v (#1950 item 4): the version line goes to stderr, rc 0.
        let (r, out, err) = run(&["-v"], "");
        assert_eq!(r, 0);
        assert!(out.is_empty());
        assert_eq!(err, "xxd 2023-10-25 by Juergen Weigert et al.\n");
    }

    #[test]
    fn cols_and_group_edge_faces() {
        // -c 0 and non-numeric -c re-default to the type default, rc 0
        // (#1950 item 6).
        let (r, out, _) = run(&["-c", "0"], "hello");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 6865 6c6c 6f                             hello\n"
        );
        let (r, out, _) = run(&["-c", "x"], "hello");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 6865 6c6c 6f                             hello\n"
        );

        // Over the COLS limit is a usage error, rc 1.
        let (r, _, err) = run(&["-c", "257"], "hello");
        assert_eq!(r, 1);
        assert_eq!(err, "xxd: invalid number of columns (max. 256).\n");

        // -g 0 clamps to the line width (no visible grouping); -g 1
        // separates every byte (#1950 item 7).
        let (r, out, _) = run(&["-g", "0"], "hello world");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 68656c6c6f20776f726c64            hello world\n"
        );
        let (r, out, _) = run(&["-g", "1"], "hello");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 68 65 6c 6c 6f                                   hello\n"
        );

        // -e -g 3 is not a power of two: rc 1.
        let (r, _, err) = run(&["-e", "-g", "3"], "hello");
        assert_eq!(r, 1);
        assert_eq!(
            err,
            "xxd: number of octets per group must be a power of 2 with -e.\n"
        );
    }

    #[test]
    fn upper_case_keeps_the_address_lower() {
        // -u upper-cases the data face only (#1950 item 8); the address
        // column and the include prefix follow the oracle (-i -u prints
        // 0X68 with the prefix upper-cased, the address never).
        let (r, out, _) = run(&["-u", "-o", "170"], "hi");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "000000aa: 6869                                     hi\n"
        );

        let sc = ScratchCtx::new("xxd-upper");
        std::fs::write(sc.path("f"), b"hi").unwrap();
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = vec![
            OsString::from("-i"),
            OsString::from("-u"),
            OsString::from("f"),
        ];
        assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(
            io.out(),
            "unsigned char f[] = {\n  0X68, 0X69\n};\nunsigned int f_len = 2;\n"
        );
    }

    #[test]
    fn decimal_offsets_render_decimal_addresses() {
        // -d renders the address in decimal (xx39 face).
        let (r, out, _) = run(&["-d"], "hi");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000000: 6869                                     hi\n"
        );
        let (r, out, _) = run(&["-d", "-o", "170"], "hi");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000170: 6869                                     hi\n"
        );

        // Past LONG_MAX the decimal address is the signed long the gate
        // oracle's "%08ld" prints (9.2.1417 prints it unsigned).
        for offset in ["18446744073709551615", "18446744073709551616"] {
            let (r, out, _) = run(&["-d", "-o", offset], "hi");
            assert_eq!(
                (r, out.as_str()),
                (0, "-0000001: 6869                                     hi\n"),
                "{offset}"
            );
        }
        let (r, out, _) = run(&["-d", "-o", "9223372036854775808"], "hi");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "-9223372036854775808: 6869                                     hi\n"
            )
        );
    }

    #[test]
    fn reverse_fills_address_gaps_with_zeroes() {
        // xxd -r (#1950 item 9): a jump between line positions zero-fills.
        let (r, out, _) = run(&["-r"], "00000000: 4142\n00000004: 43\n");
        assert_eq!(r, 0);
        assert_eq!(out, "AB\0\0C");

        // -r -s N shifts the base: the leading gap is zero-filled too.
        let (r, out, _) = run(&["-r", "-s", "4"], "00000000: 4142\n");
        assert_eq!(r, 0);
        assert_eq!(out, "\0\0\0\0AB");

        // A backwards address is a rewind, not a refusal: on the fresh
        // regular file a `>` redirect gives (the gate's .out face too), the
        // oracle fseeks its output back and overwrites in place, rc 0.
        let (r, out, err) = run(&["-r"], "00000004: 41\n00000000: 42\n");
        assert_eq!(r, 0);
        assert_eq!(out, "B\0\0\0A");
        assert_eq!(err, "");

        // The same rewind after a garbage line that spelled a hex address:
        // "garbage" parses as address 0xa, "here" leaves 0xba there, and
        // the real first line then rewinds to 0.
        let (r, bytes, _) = run_bytes(
            &["-r"],
            "garbage here\n00000000: 4142 43  hello\n   \n00000002: xxxx\n",
        );
        assert_eq!(
            (r, bytes.as_slice()),
            (0, b"ABC\0\0\0\0\0\0\0\xba".as_slice())
        );

        // A seek past the last write never extends the output.
        let (r, out, _) = run(&["-r"], "00000064: zz\n");
        assert_eq!((r, out.as_str()), (0, ""));

        // An address above LONG_MAX is a negative offset: the fseek fails
        // and the fallback cannot go before the start — rc 5, nothing out.
        let (r, out, err) = run(&["-r"], "fffffffffffffff0: 41\n");
        assert_eq!(r, 5);
        assert_eq!(out, "");
        assert_eq!(err, "xxd: Sorry, cannot seek backwards.\n");

        // An all-hex ASCII gutter is line garbage, not data (xx35 face).
        let (r, out, _) = run(
            &["-r"],
            "00000000: 4142 4344  4142 4344 4546 4748  ABCDEFGH\n",
        );
        assert_eq!(r, 0);
        assert_eq!(out, "ABCD");

        // -e cannot revert, rc 255.
        let (r, _, err) = run(&["-e", "-r"], "00000000: 4142\n");
        assert_eq!(r, 255);
        assert_eq!(err, "xxd: Sorry, cannot revert this type of hexdump\n");
    }

    #[test]
    fn output_operand_receives_the_dump() {
        // xxd f out writes the dump into out for every dump type, not just
        // -r (#1950 item 11).
        let sc = ScratchCtx::new("xxd-outfile");
        std::fs::write(sc.path("f"), b"hi").unwrap();
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = vec![OsString::from("f"), OsString::from("o.txt")];
        assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert!(io.out().is_empty());
        assert_eq!(
            std::fs::read_to_string(sc.path("o.txt")).unwrap(),
            "00000000: 6869                                     hi\n"
        );
    }

    #[test]
    fn operand_stops_the_option_scan() {
        // vim xxd stops the scan at the first operand, so a later
        // option-looking token is the outfile operand.
        let sc = ScratchCtx::new("xxd-scan");
        std::fs::write(sc.path("f"), b"hi").unwrap();
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = vec![OsString::from("f"), OsString::from("-u")];
        assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        // The dump went to the file literally named "-u", unmodified face.
        assert_eq!(
            std::fs::read_to_string(sc.path("-u")).unwrap(),
            "00000000: 6869                                     hi\n"
        );
    }

    #[test]
    fn offset_hex_and_wrap_faces() {
        // -o parses strtoul base 0 (xx24 face).
        let (r, out, _) = run(&["-o", "0x10", "-l", "4"], "hello world");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "00000010: 6865 6c6c                                hell\n"
        );

        // -o -5 wraps like strtoul's unsigned negation.
        let (r, out, _) = run(&["-o", "-5"], "hi");
        assert_eq!(r, 0);
        assert_eq!(
            out,
            "fffffffffffffffb: 6869                                     hi\n"
        );
    }

    #[test]
    fn c7_spacing_matches_the_fixed_width_cell_model() {
        // Odd column counts keep the fixed-width data area (xx44 face).
        let (r, out, _) = run(&["-c", "7"], "hello");
        assert_eq!(r, 0);
        assert_eq!(out, "00000000: 6865 6c6c 6f       hello\n");
    }

    #[test]
    fn reverse_patches_the_outfile_in_place() {
        // xxd -r HEX OUTFILE is the patch form: the outfile is a real
        // file, so an address gap seeks over the bytes already there and a
        // backwards address rewinds and overwrites. Captures with a new
        // outfile and with one holding eight bytes beforehand.
        let sc = ScratchCtx::new("xxd-rev-outfile");
        let ctx = sc.ctx();
        let revert = |hex: &str, args: &[&str]| -> (u32, Vec<u8>, String) {
            std::fs::write(sc.path("hex"), hex).unwrap();
            let mut io = MemIo::new("");
            let owned: Vec<OsString> = args.iter().map(Into::into).collect();
            let r = xxd_cmd(&owned, &mut io.split(), &ctx).unwrap();
            let err = io.err();
            (r, io.output, err)
        };
        let outfile = || std::fs::read(sc.path("f.bin")).unwrap();

        // A forward gap is NUL holes in a new file, and leaves the bytes of
        // an existing one alone.
        let _ = std::fs::remove_file(sc.path("f.bin"));
        assert_eq!(revert("00000004: 4142\n", &["-r", "hex", "f.bin"]).0, 0);
        assert_eq!(outfile(), b"\0\0\0\0AB");
        std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
        assert_eq!(revert("00000004: 4142\n", &["-r", "hex", "f.bin"]).0, 0);
        assert_eq!(outfile(), b"xxxxABxx");
        std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
        assert_eq!(
            revert("00000000: 4142\n00000004: 4344\n", &["-r", "hex", "f.bin"]).0,
            0
        );
        assert_eq!(outfile(), b"ABxxCDxx");

        // A backwards address rewinds and overwrites, rc 0.
        let _ = std::fs::remove_file(sc.path("f.bin"));
        assert_eq!(
            revert("00000004: 41\n00000000: 42\n", &["-r", "hex", "f.bin"]).0,
            0
        );
        assert_eq!(outfile(), b"B\0\0\0A");
        std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
        assert_eq!(
            revert("00000004: 41\n00000000: 42\n", &["-r", "hex", "f.bin"]).0,
            0
        );
        assert_eq!(outfile(), b"BxxxAxxx");

        // Past the old size the file grows, with a hole before the write.
        std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
        revert(
            "garbage here\n00000000: 4142 43  hello\n   \n00000002: xxxx\n",
            &["-r", "hex", "f.bin"],
        );
        assert_eq!(outfile(), b"ABCxxxxx\0\0\xba");

        // Nothing decoded leaves the outfile exactly as it was.
        assert_eq!(revert("", &["-r", "hex", "f.bin"]).0, 0);
        assert_eq!(revert("00000064: zz\n", &["-r", "hex", "f.bin"]).0, 0);
        assert_eq!(outfile(), b"ABCxxxxx\0\0\xba");

        // A byte in the middle of a longer file is replaced and nothing else.
        std::fs::write(sc.path("f.bin"), b"ABCDEF").unwrap();
        assert_eq!(revert("00000001: 7a7a\n", &["-r", "hex", "f.bin"]).0, 0);
        assert_eq!(outfile(), b"AzzDEF");

        // Past the old size the outfile grows to the last byte written.
        assert_eq!(revert("00000005: 4142\n", &["-r", "hex", "f.bin"]).0, 0);
        assert_eq!(outfile(), b"AzzDEAB");

        // -s -N shifts the patch base below zero: the fseek to -4 fails
        // and the fallback cannot go backwards — rc 5, the outfile as it was.
        std::fs::write(sc.path("f.bin"), b"ABCDEF").unwrap();
        let (r, _, err) = revert("00000000: 4142\n", &["-r", "-s", "-4", "hex", "f.bin"]);
        assert_eq!(
            (r, err.as_str()),
            (5, "xxd: Sorry, cannot seek backwards.\n")
        );
        assert_eq!(outfile(), b"ABCDEF");

        // An outfile that cannot be opened is exit 3.
        let (r, _, err) = revert("00000000: 4142\n", &["-r", "hex", "nosuchdir/out"]);
        assert_eq!(r, 3);
        assert!(err.starts_with("xxd: nosuchdir/out: "), "{err}");
    }

    #[test]
    fn reverse_on_a_terminal_streams_and_cannot_rewind() {
        // stdout isatty: fseek fails, so a forward gap is NUL-padded and a
        // backwards address ends the revert after the decoded prefix, rc 5
        // — the oracle's non-seekable (pipe) face.
        let sc = ScratchCtx::new("xxd-rev-tty");
        let host = winux_core::host::MapHost {
            stdio: winux_core::StdioMeta::with_tty([false, true, false]),
            ..winux_core::host::MapHost::default()
        };
        let ctx = Ctx::with_host(sc.dir.clone(), &sc.env, &host);
        let args = vec![OsString::from("-r")];

        let mut io = MemIo::new("00000004: 41\n00000000: 42\n");
        assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 5);
        assert_eq!(io.output, b"\0\0\0\0A");
        assert_eq!(io.err(), "xxd: Sorry, cannot seek backwards.\n");

        let mut io = MemIo::new("00000000: 4142\n00000004: 43\n");
        assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.output, b"AB\0\0C");

        let mut io = MemIo::new("00000000: 4142\n");
        let rev = vec![
            OsString::from("-r"),
            OsString::from("-s"),
            OsString::from("4"),
        ];
        assert_eq!(xxd_cmd(&rev, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.output, b"\0\0\0\0AB");
    }

    #[test]
    fn seek_relative_backwards_cannot_reach() {
        // -s +-N is fseek(fp, -N, SEEK_CUR) on an input still at position
        // 0: N > 0 is never reached and the read fallback meets EOF at
        // once — "Sorry, cannot seek.", rc 4. The sign spellings around it
        // are the oracle's own: +-0 and +-x stay, ++5 is +5 from the start
        // and -+5 is five bytes before the end.
        assert_eq!(
            run(&["-s", "+-5"], "hello world"),
            (4, String::new(), "xxd: Sorry, cannot seek.\n".to_string())
        );
        assert_eq!(run(&["-s+-5"], "hello world").0, 4);
        assert_eq!(
            run(&["-s", "+-0"], "hello").1,
            "00000000: 6865 6c6c 6f                             hello\n"
        );
        assert_eq!(
            run(&["-s", "+-x"], "hello").1,
            "00000000: 6865 6c6c 6f                             hello\n"
        );
        assert_eq!(
            run(&["-s", "++5"], "hello world").1,
            "00000005: 2077 6f72 6c64                            world\n"
        );
        assert_eq!(
            run(&["-s", "-+5"], "hello world").1,
            "00000006: 776f 726c 64                             world\n"
        );
    }

    #[test]
    fn cols_and_group_are_int_typed() {
        // xxd.c keeps -c and -g in an int: the long strtol result is cut to
        // 32 bits. 2^32 + 16 is sixteen columns, 2^32 + 8 is eight, 2^32
        // alone (and the LONG_MIN of a negative overflow) arrive as 0 and
        // re-default, LONG_MAX arrives as -1 and 2^31 as INT_MIN: both are
        // the column error, and so is any negative count.
        let input = "hello world 0123456789abcdef";
        let sixteen = "00000000: 6865 6c6c 6f20 776f 726c 6420 3031 3233  hello world 0123\n\
                       00000010: 3435 3637 3839 6162 6364 6566            456789abcdef\n";
        for cols in [
            "4294967312",
            "-4294967280",
            "4294967296",
            "-4294967296",
            "-99999999999999999999",
        ] {
            let (r, out, _) = run(&["-c", cols], input);
            assert_eq!((r, out.as_str()), (0, sixteen), "-c {cols}");
        }
        assert_eq!(
            run(&["-c", "8589934600"], input).1,
            "00000000: 6865 6c6c 6f20 776f  hello wo\n\
             00000008: 726c 6420 3031 3233  rld 0123\n\
             00000010: 3435 3637 3839 6162  456789ab\n\
             00000018: 6364 6566            cdef\n"
        );
        let column_error = (
            1,
            String::new(),
            "xxd: invalid number of columns (max. 256).\n".to_string(),
        );
        for cols in [
            "2147483648",
            "2147483664",
            "-2147483649",
            "99999999999999999999",
            "-3",
        ] {
            assert_eq!(run(&["-c", cols], input), column_error, "-c {cols}");
        }

        // The same cut applies to -g: 2^32 + N groups N bytes, a negative
        // result re-defaults like the -1 sentinel, and a huge positive one
        // clamps to the line width.
        let two = sixteen;
        for group in ["4294967298", "-4294967294"] {
            assert_eq!(run(&["-g", group], input).1, two, "-g {group}");
        }
        assert_eq!(
            run(&["-g", "4294967300"], input).1,
            "00000000: 68656c6c 6f20776f 726c6420 30313233  hello world 0123\n\
             00000010: 34353637 38396162 63646566           456789abcdef\n"
        );
        let whole_line = "00000000: 68656c6c6f20776f726c642030313233  hello world 0123\n\
                          00000010: 343536373839616263646566          456789abcdef\n";
        for group in ["4294967312", "-2147483649"] {
            assert_eq!(run(&["-g", group], input).1, whole_line, "-g {group}");
        }
        for group in ["2147483648", "99999999999999999999"] {
            assert_eq!(run(&["-g", group], input).1, two, "-g {group}");
        }
    }

    // ---- #2204 review follow-up: driver-face pins for the 1.x spellings and
    // the GNU answers the ababa4fc body got wrong. Every expected value is
    // a byte capture of the gate oracle for the same argv.

    #[test]
    fn long_abbreviations_match_vims_two_char_reading() {
        // `--rev`/`--pl`/`--up`/`--in` are -r/-p/-u/-i in vim's scan; the
        // single-letter value forms are -c/-g/-l/-s/-o/-n.
        let (r, out, _) = run(&["--rev"], "00000000: 4142\n");
        assert_eq!((r, out.as_str()), (0, "AB"));

        let (r, out, _) = run(&["--pl"], "hello");
        assert_eq!((r, out.as_str()), (0, "68656c6c6f\n"));

        let (r, out, _) = run(&["--up"], "hello");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "00000000: 6865 6C6C 6F                             hello\n"
            )
        );

        let (r, out, _) = run(&["--in"], "hi");
        assert_eq!((r, out.as_str()), (0, "  0x68, 0x69\n"));

        let (r, out, _) = run(&["--c", "8"], "hello world 0123456789abcdef");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "00000000: 6865 6c6c 6f20 776f  hello wo\n\
                 00000008: 726c 6420 3031 3233  rld 0123\n\
                 00000010: 3435 3637 3839 6162  456789ab\n\
                 00000018: 6364 6566            cdef\n"
            )
        );

        let (r, out, _) = run(&["--g", "4"], "hello world 0123456789abcdef");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "00000000: 68656c6c 6f20776f 726c6420 30313233  hello world 0123\n\
                 00000010: 34353637 38396162 63646566           456789abcdef\n"
            )
        );

        let (r, out, _) = run(&["--l", "4"], "hello world 0123456789abcdef");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "00000000: 6865 6c6c                                hell\n"
            )
        );

        let (r, out, _) = run(&["--s", "4"], "hello world 0123456789abcdef");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "00000004: 6f20 776f 726c 6420 3031 3233 3435 3637  o world 01234567\n\
                 00000014: 3839 6162 6364 6566                      89abcdef\n"
            )
        );

        let (r, out, _) = run(&["--o", "4"], "hi");
        assert_eq!(
            (r, out.as_str()),
            (0, "00000004: 6869                                     hi\n")
        );

        let (r, out, _) = run(&["-i", "--n", "x"], "hi");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "unsigned char x[] = {\n  0x68, 0x69\n};\nunsigned int x_len = 2;\n"
            )
        );

        // Multi-character prefixes of the valued spellings are NOT vim
        // readings (`--co 8` is `-c o 8`, not cols); the product dispatcher
        // expands them for the 1.x face only.
        let (r, _, err) = run(&["--co", "8"], "hello");
        assert_eq!(r, 1);
        assert!(err.starts_with("xxd: unrecognized option '--co'"), "{err}");
    }

    #[test]
    fn version_family_answers_with_the_oracle_line() {
        // --ver, --v and the inline `--version=x` all read as -v in vim.
        // (`--verbose` is NOT one of them on any WinuxCmd face: the 1.x
        // table rejected it as unrecognized and that base answer stands.)
        for args in [
            &["--ver"][..],
            &["--v"][..],
            &["--version=x"][..],
            &["--version"][..],
        ] {
            let (r, out, err) = run(args, "hello");
            assert_eq!(r, 0, "{args:?}");
            assert!(out.is_empty(), "{args:?}");
            assert_eq!(
                err, "xxd 2023-10-25 by Juergen Weigert et al.\n",
                "{args:?}"
            );
        }
    }

    #[test]
    fn non_sole_help_and_help_equals_are_usage_errors() {
        // `--help f`, `--help --version`: vim's -h usage block, rc 1.
        for args in [
            &["--help", "f"][..],
            &["--help", "--version"][..],
            &["--help=x"][..],
            &["--help="][..],
        ] {
            let (r, out, err) = run(args, "hello");
            assert_eq!(r, 1, "{args:?}");
            assert!(out.is_empty(), "{args:?}");
            assert!(
                err.starts_with("Usage:\n       xxd [options] [infile [outfile]]\n"),
                "{args:?}"
            );
            assert_eq!(err.len(), 1439, "{args:?}");
        }
        // The sole --help keeps status 0 for the gate's win row xx52.
        let (r, out, err) = run(&["--help"], "");
        assert_eq!(r, 0);
        assert!(out.is_empty());
        assert_eq!(err.len(), 1439);
    }

    #[test]
    fn malformed_inline_long_values_are_usage_errors() {
        // GNU reads `--opt=value` as a two-char match with strtol: a value
        // whose digits do not parse leaves 0, which fails the range checks
        // (--cols=x, --cols=8x, --cols=0, --cols=, --cols=+8, --cols=0x8,
        // --group=x, --offset=x, --seek=x, --len=x, --len=4x). All answer
        // the oracle's usage block, rc 1, empty stdout.
        for args in [
            &["--cols=x"][..],
            &["--cols=8x"][..],
            &["--cols=0"][..],
            &["--cols="][..],
            &["--cols=+8"][..],
            &["--cols=0x8"][..],
            &["--cols=0x10"][..],
            &["--group=x"][..],
            &["--group=0x2"][..],
            &["--offset=x"][..],
            &["--offset=+5"][..],
            &["--seek=x"][..],
            &["--seek=+5"][..],
            &["--len=x"][..],
            &["--len=4x"][..],
            &["--len="][..],
        ] {
            let (r, out, err) = run(args, "hello world");
            assert_eq!(r, 1, "{args:?}");
            assert!(out.is_empty(), "{args:?}");
            assert_eq!(err.len(), 1439, "{args:?}: {err:.40}");
            assert!(err.starts_with("Usage:\n"), "{args:?}");
        }
        // A valid inline decimal keeps the 1.x reading: --cols=010 is ten
        // columns (not strtol octal 8), and --cols=999 is the oracle's
        // max-columns error with its wording.
        let (r, out, _) = run(&["--cols=010"], "hello world 0123456789abcdef");
        assert_eq!(r, 0);
        assert!(
            out.starts_with("00000000: 6865 6c6c 6f20 776f 726c  hello worl\n"),
            "{out}"
        );
        // Ten columns: the 49-char line wraps after ten bytes, three lines.
        assert_eq!(out.lines().count(), 3);
        let (r, _, err) = run(&["--cols=999"], "hello");
        assert_eq!(r, 1);
        assert_eq!(err, "xxd: invalid number of columns (max. 256).\n");
    }
}
