// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
//! `dd` — GNU coreutils 9.4 `src/dd.c`, ported to the library shape (#1488).
//!
//! Every rule below was probed against `dd (coreutils) 9.4` under WSL
//! (`LC_ALL=C.UTF-8`) and the quoted shape is in the comment that states it.
//!
//! Unlike the GNU tools, `dd` has NO getopt options: every argument is an
//! `NAME=VALUE` operand (`if=`, `of=`, `bs=`, `cbs=`, `count=`, `ibs=`,
//! `obs=`, `skip=`, `seek=`, `conv=`, `iflag=`, `oflag=`, `status=`), with
//! `--help`/`--version` the only exceptions. So the operand scan is its own
//! loop in [`scan_args`], not the shared `argopt` parser.
//!
//! The three observable outputs:
//!
//! * **The copied bytes go to stdout** (or to `of=FILE`).
//! * **The summary goes to stderr**, and the gate compares stdout+status
//!   only, so a data row is byte-comparable. Probed shapes:
//!
//         0+1 records in / 0+1 records out
//         11 bytes copied, 5.78e-05 s, 190 kB/s
//!
//!   The `N+M records` lines and the `N truncated records` line are
//!   deterministic and unit-tested; the rate tail is wall-clock and is not.
//! * **The human-readable size** in the summary follows gnulib
//!   `human_readable` exactly (`human_autoscale | human_round_to_nearest |
//!   human_space_before_unit | human_SI | human_B`). Probed:
//!
//         999 bytes, 1000 bytes (1.0 kB), 1024 bytes (1.0 kB, 1.0 KiB),
//         9999 bytes (10 kB, 9.8 KiB), 1000000 bytes (1.0 MB, 977 KiB)
//!
//!   The SI part appears once the value autoscales past 1000; the IEC part
//!   appears only when it is a distinct rendering (so 1000 elides `1.0 KiB`).

use std::ffi::OsString;
use std::io::{self, Read, Write};

use crate::gnuhelp;
use winux_core::{tr, CmdResult, Ctx, Io};

/// `dd.c` `DEFAULT_BLOCKSIZE`.
const DEFAULT_BLOCKSIZE: u64 = 512;

// ---------------------------------------------------------------------------
// Conversions, flags and status levels (dd.c's symbol tables)
// ---------------------------------------------------------------------------

/// One parsed `conv=` bitmask value, following dd.c's `conversions[]` table.
#[derive(Clone, Copy, Default)]
struct Conv {
    ascii: bool,
    ebcdic: bool,
    ibm: bool,
    block: bool,
    unblock: bool,
    lcase: bool,
    ucase: bool,
    swab: bool,
    noerror: bool,
    nocreat: bool,
    excl: bool,
    notrunc: bool,
    sync: bool,
    fdatasync: bool,
    fsync: bool,
    sparse: bool,
    /// `C_TWOBUFS` — set by any data conversion and by the `bs=`-less
    /// default; gates the partial-read warning and the buffered write path.
    twobufs: bool,
}

impl Conv {
    /// Apply one `conv=` symbol the way dd.c's `conversions[]` does: several
    /// symbols imply `C_TWOBUFS`, and ascii/ebcdic/ibm also imply
    /// block/unblock. Returns false for an unknown symbol (caller diagnoses).
    fn apply(&mut self, symbol: &str) -> bool {
        match symbol {
            "ascii" => {
                self.ascii = true;
                self.unblock = true;
                self.twobufs = true;
            }
            "ebcdic" => {
                self.ebcdic = true;
                self.block = true;
                self.twobufs = true;
            }
            "ibm" => {
                self.ibm = true;
                self.block = true;
                self.twobufs = true;
            }
            "block" => {
                self.block = true;
                self.twobufs = true;
            }
            "unblock" => {
                self.unblock = true;
                self.twobufs = true;
            }
            "lcase" => {
                self.lcase = true;
                self.twobufs = true;
            }
            "ucase" => {
                self.ucase = true;
                self.twobufs = true;
            }
            "swab" => {
                self.swab = true;
                self.twobufs = true;
            }
            "sparse" => self.sparse = true,
            "noerror" => self.noerror = true,
            "nocreat" => self.nocreat = true,
            "excl" => self.excl = true,
            "notrunc" => self.notrunc = true,
            "sync" => self.sync = true,
            "fdatasync" => self.fdatasync = true,
            "fsync" => self.fsync = true,
            _ => return false,
        }
        true
    }
}

/// `iflag=`/`oflag=` bits we model. The OS-specific ones (direct, nocache,
/// noctty, noatime, nolinks, cio, directory) parse but are inert on Windows;
/// `fullblock` and the byte-count flags change observable behaviour.
#[derive(Clone, Copy, Default)]
struct IoFlags {
    append: bool,
    fullblock: bool,
    count_bytes: bool,
    skip_bytes: bool,
    seek_bytes: bool,
    nonblock: bool,
}

impl IoFlags {
    /// Apply one flag symbol. Unknown-but-known-to-GNU flags (direct, etc.)
    /// are accepted and recorded as no-ops so `iflag=direct` does not fail;
    /// genuinely unknown symbols return false.
    fn apply(&mut self, symbol: &str) -> Option<()> {
        match symbol {
            "append" => self.append = true,
            "fullblock" => self.fullblock = true,
            "count_bytes" => self.count_bytes = true,
            "skip_bytes" => self.skip_bytes = true,
            "seek_bytes" => self.seek_bytes = true,
            "nonblock" => self.nonblock = true,
            // accepted, inert on this platform (dd.c records O_flags we lack)
            "binary" | "text" | "direct" | "directory" | "dsync" | "sync" | "noatime"
            | "nocache" | "noctty" | "nofollow" | "nolinks" | "cio" => {}
            _ => return None,
        }
        Some(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusLevel {
    None,
    Noxfer,
    Default,
    Progress,
}

// ---------------------------------------------------------------------------
// Number parsing (dd.c's parse_integer + xstrtoumax suffix set)
// ---------------------------------------------------------------------------

/// Result of parsing one numeric operand: the value or a classified error.
enum Num {
    Ok(u64),
    /// `N x 0`: dd warns "N is a zero multiplier; use 0N if intended" and
    /// counts zero (probe: `dd bs=1x0` prints the warning, rc 0).
    ZeroMultiplier,
    Invalid,
    Overflow,
}

fn is_digit_byte(b: u8) -> bool {
    b.is_ascii_digit()
}

/// Multiplier for a power-of-ten/hundred symbols, exact per probe:
/// `k` and `K` are 1024, `kB`/`KB` are 1000, `KiB` is 1024, `M` is 2^20,
/// `MB` is 10^6, `MiB` is 2^20, and so on up the ladder. Probed against
/// `dd (coreutils) 9.4`:
///   bs=1k -> 1024, bs=1K -> 1024, bs=1kB -> 1000, bs=1KiB -> 1024,
///   bs=1M -> 1048576, bs=1MB -> 1000000, bs=1G -> 1073741824.
fn power_multiplier(letter: char, base: u64, exponent: u32) -> Option<u64> {
    let mut m: u64 = 1;
    for _ in 0..exponent {
        m = m.checked_mul(base)?;
    }
    let _ = letter;
    Some(m)
}

/// dd.c `parse_integer`: `N`, `N<multiplier>`, or `N<multiplier>B` (bytes).
/// The value string may also be `NxM` (a product), which dd.c handles by
/// recursing; both factors may carry their own units.
fn parse_integer(text: &str) -> Num {
    // The `xM` product form: dd.c multiplies two factors, and a zero factor
    // makes the whole thing zero (with a "zero multiplier" warning) even when
    // the other factor overflows. `0x1` is `0 * 1` = 0, not hex: dd parses in
    // base 10, so a leading `0x` is a zero multiplier too.
    if let Some((lhs, rhs)) = split_product(text) {
        let a = parse_simple(lhs);
        let b = parse_simple(rhs);
        let a_zero = matches!(a, Num::Ok(0));
        let b_zero = matches!(b, Num::Ok(0));
        if a_zero || b_zero {
            return Num::ZeroMultiplier;
        }
        let a = match a {
            Num::Ok(v) => v,
            other => return other,
        };
        let b = match b {
            Num::Ok(v) => v,
            other => return other,
        };
        return match a.checked_mul(b) {
            Some(v) => Num::Ok(v),
            None => Num::Overflow,
        };
    }
    parse_simple(text)
}

/// Split `NxM` into its two factors; `None` when there is no product form.
/// dd.c parses base-10, so the split is the first `x` at index > 0 (a leading
/// `x` has no left factor and is not a product).
fn split_product(text: &str) -> Option<(&str, &str)> {
    let idx = text.find('x')?;
    if idx == 0 {
        return None;
    }
    Some((&text[..idx], &text[idx + 1..]))
}

/// Parse one factor: digits, optional multiplier, optional trailing `B`.
fn parse_simple(text: &str) -> Num {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && is_digit_byte(bytes[i]) {
        i += 1;
    }
    if i == 0 {
        return Num::Invalid;
    }
    let value: u64 = match text[..i].parse::<u64>() {
        Ok(v) => v,
        Err(_) => return Num::Overflow,
    };
    let rest = &text[i..];
    if rest.is_empty() {
        return Num::Ok(value);
    }
    // A lone trailing 'B' means "count bytes, not blocks": the number is the
    // raw byte count (probe: count=4B bs=4 copies 4 bytes, not 16).
    if rest == "B" {
        return Num::Ok(value);
    }
    // A trailing 'B' means "bytes not blocks"; strip it, then the rest is the
    // unit. `kB`/`MB` are base-1000 units; `K`/`M` are base-1024.
    let unit = rest.strip_suffix('B').unwrap_or(rest);
    let mult = match unit {
        "c" => 1,
        "w" => 2,
        "b" => 512,
        "k" | "K" => 1024,
        // base-1000 spellings only exist WITH the B; after stripping it they
        // are "k"/"K" etc. but the original carried B, so we must consult the
        // original `rest`, not `unit`, for the base. Recompute below.
        _ => 0,
    };
    if mult != 0 && rest == unit {
        // No trailing B: pure base-1024 unit (c/w/b/k/K).
        return match value.checked_mul(mult) {
            Some(v) => Num::Ok(v),
            None => Num::Overflow,
        };
    }
    // Unit with a B suffix (kB, MB, KiB, MiB, KB) or a bare uppercase letter.
    let (base, exponent) = match rest {
        "kB" | "KB" => (1000, 1u32),
        "MB" => (1000, 2),
        "GB" => (1000, 3),
        "TB" => (1000, 4),
        "PB" => (1000, 5),
        "EB" => (1000, 6),
        "ZB" => (1000, 7),
        "YB" => (1000, 8),
        "RB" => (1000, 9),
        "QB" => (1000, 10),
        "KiB" => (1024, 1),
        "MiB" => (1024, 2),
        "GiB" => (1024, 3),
        "TiB" => (1024, 4),
        "PiB" => (1024, 5),
        "EiB" => (1024, 6),
        "ZiB" => (1024, 7),
        "YiB" => (1024, 8),
        "RiB" => (1024, 9),
        "QiB" => (1024, 10),
        "K" => (1024, 1),
        "M" => (1024, 2),
        "G" => (1024, 3),
        "T" => (1024, 4),
        "P" => (1024, 5),
        "E" => (1024, 6),
        "Z" => (1024, 7),
        "Y" => (1024, 8),
        "R" => (1024, 9),
        "Q" => (1024, 10),
        _ => return Num::Invalid,
    };
    match power_multiplier(' ', base, exponent) {
        Some(m) => match value.checked_mul(m) {
            Some(v) => Num::Ok(v),
            None => Num::Overflow,
        },
        None => Num::Overflow,
    }
}

// ---------------------------------------------------------------------------
// gnulib human_readable, restricted to dd's option set
// ---------------------------------------------------------------------------

/// Render `n` exactly the way dd.c's `print_xfer_stats` calls gnulib
/// `human_readable` with `human_autoscale | human_round_to_nearest |
/// human_space_before_unit | human_SI | human_B`.
///
/// The integer-arithmetic path of `human.c` for an integer input:
/// pick the largest exponent `e` (1..=10) with `base^e <= n`; if none, the
/// value is a bare integer. Otherwise `amt` and `tenths` are `n / base^e` and
/// the rounded first decimal. gnulib prints `amt.tenths` while `amt < 10`
/// and the plain integer once `amt >= 10`, and the `B` flag renders
/// `kB`/`MB` (base 1000) or `KiB`/`MiB` (base 1024), with a space before the
/// unit. Probed: 999->"999", 1000->"1.0 kB", 9999->"10 kB", 1000000->
/// "1.0 MB", 1024(IEC)->"1.0 KiB", 999999(IEC)->"977 KiB".
fn human_base(n: u64, base: u64) -> String {
    const LETTERS: [char; 11] = [' ', 'K', 'M', 'G', 'T', 'P', 'E', 'Z', 'Y', 'R', 'Q'];

    // Largest exponent whose power fits in n (capped at 10).
    let mut exponent: u32 = 0;
    let mut scale: u64 = 1;
    while exponent < 10 {
        match scale.checked_mul(base) {
            Some(next) if next <= n => {
                scale = next;
                exponent += 1;
            }
            _ => break,
        }
    }

    if exponent == 0 {
        return n.to_string();
    }

    let whole = n / scale;
    let rem = n % scale;
    // Round rem/scale to one decimal. gnulib's `human_round_to_nearest` on
    // the integer path produces tenths in 0..=9 with a carry, but the
    // PRINTED integer drops the fraction — so 976.56 must print 977, not
    // 976. Compute tenths first, then if we drop the fraction, round amt by
    // whether the tenths >= 5.
    let num = rem * 10;
    let mut tenths = num / scale;
    let rest = num % scale;
    let half = scale / 2;
    if rest > half || (rest == half && tenths % 2 == 1) {
        tenths += 1;
    }
    let mut amt = whole;
    let mut carry_tenths = tenths;
    if carry_tenths >= 10 {
        amt += 1;
        carry_tenths = 0;
    }

    let label = if base == 1000 {
        if exponent == 1 {
            "kB".to_string()
        } else {
            format!("{}B", LETTERS[exponent as usize])
        }
    } else if exponent == 1 {
        "KiB".to_string()
    } else {
        format!("{}iB", LETTERS[exponent as usize])
    };

    // gnulib keeps the ".tenths" fraction while the integer part is a single
    // digit; from 10 up it prints only the integer, ROUNDED by the dropped
    // tenths (976.56 -> 977, matching the probe `999999 -> 977 KiB`).
    if amt < 10 {
        format!("{amt}.{carry_tenths} {label}")
    } else {
        if carry_tenths >= 5 {
            amt += 1;
        }
        format!("{amt} {label}")
    }
}

// ---------------------------------------------------------------------------
// Parsed configuration
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Config {
    input: Option<String>,
    output: Option<String>,
    ibs: u64,
    obs: u64,
    cbs: u64,
    count: Option<u64>,
    count_is_bytes: bool,
    skip: u64,
    skip_is_bytes: bool,
    seek: u64,
    seek_is_bytes: bool,
    conv: Conv,
    iflag: IoFlags,
    oflag: IoFlags,
    status: Option<StatusLevel>,
}

#[derive(Clone, Copy, Default)]
struct Stats {
    r_full: u64,
    r_partial: u64,
    w_full: u64,
    w_partial: u64,
    w_bytes: u64,
    r_truncate: u64,
}

// ---------------------------------------------------------------------------
// `--help` / `--version`
// ---------------------------------------------------------------------------

// `--help` body verbatim from `env dd --help` under WSL coreutils 9.4,
// minus the shared gnuhelp::footer tail.
const DD_HELP_BODY: &str = r#"Usage: dd [OPERAND]...
  or:  dd OPTION
Copy a file, converting and formatting according to the operands.

  bs=BYTES        read and write up to BYTES bytes at a time (default: 512);
                  overrides ibs and obs
  cbs=BYTES       convert BYTES bytes at a time
  conv=CONVS      convert the file as per the comma separated symbol list
  count=N         copy only N input blocks
  ibs=BYTES       read up to BYTES bytes at a time (default: 512)
  if=FILE         read from FILE instead of stdin
  iflag=FLAGS     read as per the comma separated symbol list
  obs=BYTES       write BYTES bytes at a time (default: 512)
  of=FILE         write to FILE instead of stdout
  oflag=FLAGS     write as per the comma separated symbol list
  seek=N          (or oseek=N) skip N obs-sized output blocks
  skip=N          (or iseek=N) skip N ibs-sized input blocks
  status=LEVEL    The LEVEL of information to print to stderr;
                  'none' suppresses everything but error messages,
                  'noxfer' suppresses the final transfer statistics,
                  'progress' shows periodic transfer statistics

N and BYTES may be followed by the following multiplicative suffixes:
c=1, w=2, b=512, kB=1000, K=1024, MB=1000*1000, M=1024*1024, xM=M,
GB=1000*1000*1000, G=1024*1024*1024, and so on for T, P, E, Z, Y, R, Q.
Binary prefixes can be used, too: KiB=K, MiB=M, and so on.
If N ends in 'B', it counts bytes not blocks.

Each CONV symbol may be:

  ascii     from EBCDIC to ASCII
  ebcdic    from ASCII to EBCDIC
  ibm       from ASCII to alternate EBCDIC
  block     pad newline-terminated records with spaces to cbs-size
  unblock   replace trailing spaces in cbs-size records with newline
  lcase     change upper case to lower case
  ucase     change lower case to upper case
  sparse    try to seek rather than write all-NUL output blocks
  swab      swap every pair of input bytes
  sync      pad every input block with NULs to ibs-size; when used
            with block or unblock, pad with spaces rather than NULs
  excl      fail if the output file already exists
  nocreat   do not create the output file
  notrunc   do not truncate the output file
  noerror   continue after read errors
  fdatasync  physically write output file data before finishing
  fsync     likewise, but also write metadata

Each FLAG symbol may be:

  append    append mode (makes sense only for output; conv=notrunc suggested)
  direct    use direct I/O for data
  directory  fail unless a directory
  dsync     use synchronized I/O for data
  sync      likewise, but also for metadata
  fullblock  accumulate full blocks of input (iflag only)
  nonblock  use non-blocking I/O
  noatime   do not update access time
  nocache   Request to drop cache.  See also oflag=sync
  noctty    do not assign controlling terminal from file
  nofollow  do not follow symlinks

Sending a USR1 signal to a running 'dd' process makes it
print I/O statistics to standard error and then resume copying.

Options are:

      --help        display this help and exit
      --version     output version information and exit

"#;

// ---------------------------------------------------------------------------
// Operand scanning (dd has no getopt options: everything is NAME=VALUE)
// ---------------------------------------------------------------------------

/// Parse `conv=`/`iflag=`/`oflag=`/`status=` symbol lists the way dd.c's
/// `parse_symbols` does: comma-separated, each matched by exact name.
fn parse_conv_list(value: &str, conv: &mut Conv) -> Result<(), String> {
    for sym in value.split(',') {
        if sym.is_empty() || !conv.apply(sym) {
            return Err(sym.to_string());
        }
    }
    Ok(())
}

fn parse_flag_list(value: &str, flags: &mut IoFlags, is_input: bool) -> Result<(), String> {
    for sym in value.split(',') {
        if sym.is_empty() || flags.apply(sym).is_none() {
            return Err(sym.to_string());
        }
        // oflag=fullblock is an error in dd.c; we flag it here.
        if !is_input && sym == "fullblock" {
            return Err(sym.to_string());
        }
    }
    Ok(())
}

fn parse_status(value: &str) -> Result<StatusLevel, String> {
    match value {
        "none" => Ok(StatusLevel::None),
        "noxfer" => Ok(StatusLevel::Noxfer),
        "progress" => Ok(StatusLevel::Progress),
        // "default" exists only in the statuses[] table's absence; GNU has no
        // `status=default`. An unknown value is the invalid-status error.
        _ => Err(value.to_string()),
    }
}

/// Where a `NAME=VALUE` operand goes. Returns Err(exit) after diagnosing.
fn apply_operand(
    cfg: &mut Config,
    name: &str,
    value: &str,
    whole: &str,
    io: &mut Io,
    ctx: &Ctx,
) -> Result<(), u32> {
    let invalid_number = |val: &str, overflow: bool, io: &mut Io, ctx: &Ctx| {
        let base = tr!(
            ctx,
            "command.dd.error.invalid_number",
            "invalid number: '{val}'",
            val = val
        );
        let msg = if overflow {
            // dd.c appends the errno text for an overflow (probe: the exact
            // `dd: invalid number: '99…': Value too large for defined data
            // type` line, no Try-help tail).
            tr!(
                ctx,
                "command.dd.error.invalid_number_overflow",
                "{base}: Value too large for defined data type",
                base = base
            )
        } else {
            base
        };
        let _ = writeln!(io.stderr, "dd: {msg}");
    };
    // Resolve a parsed number to a value, warning once for a zero multiplier
    // (which yields 0), or diagnosing and returning Err on a bad number.
    let resolve = |parsed: Num, io: &mut Io, ctx: &Ctx| -> Result<u64, u32> {
        match parsed {
            Num::Ok(v) => Ok(v),
            Num::ZeroMultiplier => {
                let _ = writeln!(
                    io.stderr,
                    "dd: {}",
                    tr!(
                        ctx,
                        "command.dd.warning.zero_multiplier",
                        "warning: '0x' is a zero multiplier; use '00x' if that is intended"
                    )
                );
                Ok(0)
            }
            Num::Invalid => {
                invalid_number(value, false, io, ctx);
                Err(1)
            }
            Num::Overflow => {
                invalid_number(value, true, io, ctx);
                Err(1)
            }
        }
    };

    match name {
        "if" => {
            // [native-glob] #1374: in WINUX_SHELL_GLOB=native mode `dd if=*`
            // reaches us unexpanded; expand the if= value like a plain file
            // operand (first match wins). of= names a file to create and is
            // never expanded.
            let native_glob = ctx
                .env
                .get("WINUX_SHELL_GLOB")
                .is_some_and(|v| v == "native");
            if native_glob && crate::glob::contains_wildcard(value) {
                if let Some(mut matches) = crate::glob::glob_expand_in(ctx, value) {
                    if !matches.is_empty() {
                        cfg.input = Some(matches.remove(0));
                        return Ok(());
                    }
                }
            }
            cfg.input = Some(value.to_string());
        }
        "of" => cfg.output = Some(value.to_string()),
        "bs" => {
            let v = resolve(parse_integer(value), io, ctx)?;
            if v < 1 {
                invalid_number(value, false, io, ctx);
                return Err(1);
            }
            cfg.ibs = v;
            cfg.obs = v;
        }
        "ibs" => {
            let v = resolve(parse_integer(value), io, ctx)?;
            if v < 1 {
                invalid_number(value, false, io, ctx);
                return Err(1);
            }
            cfg.ibs = v;
        }
        "obs" => {
            let v = resolve(parse_integer(value), io, ctx)?;
            if v < 1 {
                invalid_number(value, false, io, ctx);
                return Err(1);
            }
            cfg.obs = v;
        }
        "cbs" => {
            let v = resolve(parse_integer(value), io, ctx)?;
            if v < 1 {
                invalid_number(value, false, io, ctx);
                return Err(1);
            }
            cfg.cbs = v;
        }
        "count" => {
            let v = resolve(parse_integer(value), io, ctx)?;
            cfg.count = Some(v);
            cfg.count_is_bytes |= value.ends_with('B');
        }
        "skip" | "iseek" => {
            let v = resolve(parse_integer(value), io, ctx)?;
            cfg.skip = v;
            cfg.skip_is_bytes |= value.ends_with('B');
        }
        "seek" | "oseek" => {
            let v = resolve(parse_integer(value), io, ctx)?;
            cfg.seek = v;
            cfg.seek_is_bytes |= value.ends_with('B');
        }
        "conv" => {
            if let Err(sym) = parse_conv_list(value, &mut cfg.conv) {
                let _ = writeln!(
                    io.stderr,
                    "dd: {}: '{sym}'",
                    tr!(
                        ctx,
                        "command.dd.error.invalid_conversion",
                        "invalid conversion"
                    )
                );
                let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "dd"));
                return Err(1);
            }
        }
        "iflag" => {
            if let Err(sym) = parse_flag_list(value, &mut cfg.iflag, true) {
                let _ = writeln!(
                    io.stderr,
                    "dd: {}: '{sym}'",
                    tr!(ctx, "command.dd.error.invalid_iflag", "invalid input flag")
                );
                let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "dd"));
                return Err(1);
            }
        }
        "oflag" => {
            if let Err(sym) = parse_flag_list(value, &mut cfg.oflag, false) {
                let _ = writeln!(
                    io.stderr,
                    "dd: {}: '{sym}'",
                    tr!(ctx, "command.dd.error.invalid_oflag", "invalid output flag")
                );
                let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "dd"));
                return Err(1);
            }
        }
        "status" => match parse_status(value) {
            Ok(level) => cfg.status = Some(level),
            Err(sym) => {
                let _ = writeln!(
                    io.stderr,
                    "dd: {}: '{sym}'",
                    tr!(
                        ctx,
                        "command.dd.error.invalid_status",
                        "invalid status level"
                    )
                );
                let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "dd"));
                return Err(1);
            }
        },
        _ => {
            let _ = writeln!(
                io.stderr,
                "dd: {}",
                tr!(
                    ctx,
                    "command.dd.error.unrecognized_operand",
                    "unrecognized operand '{operand}'",
                    operand = whole
                )
            );
            let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "dd"));
            return Err(1);
        }
    }
    Ok(())
}

/// Scan the argv the way dd.c's `scanargs` does: every non-option argument is
/// `NAME=VALUE`, `--help`/`--version` are the only options, and an argument
/// with no `=` is an unrecognized operand.
fn scan_args(args: &[OsString], io: &mut Io, ctx: &Ctx) -> Result<ScanOutcome, u32> {
    let mut cfg = Config {
        ibs: DEFAULT_BLOCKSIZE,
        obs: DEFAULT_BLOCKSIZE,
        ..Default::default()
    };
    let mut blocksize_set = false;

    // GNU processes options before decoding operands, even when mixed.
    let mut operands = Vec::new();
    let mut options = true;
    for raw in args {
        let text = raw.to_string_lossy().into_owned();
        if !options || !text.starts_with('-') || text == "-" {
            operands.push(text);
            continue;
        }
        if text == "--" {
            options = false;
            continue;
        }
        let body = if let Some(long) = text.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or_default();
            let canonical = ["--help", "--version"]
                .into_iter()
                .find(|opt| !name.is_empty() && opt[2..].starts_with(name));
            match canonical {
                Some(opt) if long.contains('=') => crate::argopt::option_no_argument(ctx, opt),
                Some("--help") => return Ok(ScanOutcome::Help),
                Some(_) => return Ok(ScanOutcome::Version),
                None => crate::argopt::unrecognized_option(ctx, &text),
            }
        } else {
            let letter = text[1..].chars().next().unwrap();
            crate::argopt::invalid_option(ctx, &letter.to_string())
        };
        let _ = winux_core::usage_error(ctx, io, "dd", &body);
        return Err(1);
    }
    for text in operands {
        let Some(eq) = text.find('=') else {
            let _ = writeln!(
                io.stderr,
                "dd: {}",
                tr!(
                    ctx,
                    "command.dd.error.unrecognized_operand",
                    "unrecognized operand '{operand}'",
                    operand = text
                )
            );
            let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "dd"));
            return Err(1);
        };
        if eq == 0 {
            let _ = writeln!(
                io.stderr,
                "dd: {}",
                tr!(
                    ctx,
                    "command.dd.error.unrecognized_operand",
                    "unrecognized operand '{operand}'",
                    operand = text
                )
            );
            let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "dd"));
            return Err(1);
        }
        let name = &text[..eq];
        let value = &text[eq + 1..];
        if name == "bs" {
            blocksize_set = true;
        }
        apply_operand(&mut cfg, name, value, &text, io, ctx)?;
    }

    // dd.c post-scan: bs= (if given) already set both; otherwise the two-buffer
    // path is on, which gates the partial-read warning and buffered writes.
    if !blocksize_set {
        cfg.conv.twobufs = true;
    }
    // A cbs= of 0 disables block/unblock.
    if cfg.cbs == 0 {
        cfg.conv.block = false;
        cfg.conv.unblock = false;
    }
    Ok(ScanOutcome::Run(cfg))
}

enum ScanOutcome {
    Help,
    Version,
    Run(Config),
}

// ---------------------------------------------------------------------------
// Conversion tables and the data path
// ---------------------------------------------------------------------------

// Provenance: these three EBCDIC tables are verbatim from GNU coreutils
// 9.4 src/dd.c (ascii_to_ebcdic, ascii_to_ibm, ebcdic_to_ascii), the
// POSIX 1003.1-2013 tables dd uses for conv=ebcdic / ibm / ascii.
static ASCII_TO_EBCDIC: [u8; 256] = [
    0x00, 0x01, 0x02, 0x03, 0x37, 0x2D, 0x2E, 0x2F, 0x16, 0x05, 0x25, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x3C, 0x3D, 0x32, 0x26, 0x18, 0x19, 0x3F, 0x27, 0x1C, 0x1D, 0x1E, 0x1F,
    0x40, 0x5A, 0x7F, 0x7B, 0x5B, 0x6C, 0x50, 0x7D, 0x4D, 0x5D, 0x5C, 0x4E, 0x6B, 0x60, 0x4B, 0x61,
    0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0x7A, 0x5E, 0x4C, 0x7E, 0x6E, 0x6F,
    0x7C, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6,
    0xD7, 0xD8, 0xD9, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xAD, 0xE0, 0xBD, 0x9A, 0x6D,
    0x79, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96,
    0x97, 0x98, 0x99, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xC0, 0x4F, 0xD0, 0x5F, 0x07,
    0x20, 0x21, 0x22, 0x23, 0x24, 0x15, 0x06, 0x17, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x09, 0x0A, 0x1B,
    0x30, 0x31, 0x1A, 0x33, 0x34, 0x35, 0x36, 0x08, 0x38, 0x39, 0x3A, 0x3B, 0x04, 0x14, 0x3E, 0xE1,
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57,
    0x58, 0x59, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75,
    0x76, 0x77, 0x78, 0x80, 0x8A, 0x8B, 0x8C, 0x8D, 0x8E, 0x8F, 0x90, 0x6A, 0x9B, 0x9C, 0x9D, 0x9E,
    0x9F, 0xA0, 0xAA, 0xAB, 0xAC, 0x4A, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7,
    0xB8, 0xB9, 0xBA, 0xBB, 0xBC, 0xA1, 0xBE, 0xBF, 0xCA, 0xCB, 0xCC, 0xCD, 0xCE, 0xCF, 0xDA, 0xDB,
    0xDC, 0xDD, 0xDE, 0xDF, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

static ASCII_TO_IBM: [u8; 256] = [
    0x00, 0x01, 0x02, 0x03, 0x37, 0x2D, 0x2E, 0x2F, 0x16, 0x05, 0x25, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x3C, 0x3D, 0x32, 0x26, 0x18, 0x19, 0x3F, 0x27, 0x1C, 0x1D, 0x1E, 0x1F,
    0x40, 0x5A, 0x7F, 0x7B, 0x5B, 0x6C, 0x50, 0x7D, 0x4D, 0x5D, 0x5C, 0x4E, 0x6B, 0x60, 0x4B, 0x61,
    0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0x7A, 0x5E, 0x4C, 0x7E, 0x6E, 0x6F,
    0x7C, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6,
    0xD7, 0xD8, 0xD9, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xAD, 0xE0, 0xBD, 0x5F, 0x6D,
    0x79, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96,
    0x97, 0x98, 0x99, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xC0, 0x4F, 0xD0, 0xA1, 0x07,
    0x20, 0x21, 0x22, 0x23, 0x24, 0x15, 0x06, 0x17, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x09, 0x0A, 0x1B,
    0x30, 0x31, 0x1A, 0x33, 0x34, 0x35, 0x36, 0x08, 0x38, 0x39, 0x3A, 0x3B, 0x04, 0x14, 0x3E, 0xE1,
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57,
    0x58, 0x59, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75,
    0x76, 0x77, 0x78, 0x80, 0x8A, 0x8B, 0x8C, 0x8D, 0x8E, 0x8F, 0x90, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E,
    0x9F, 0xA0, 0xAA, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7,
    0xB8, 0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xCA, 0xCB, 0xCC, 0xCD, 0xCE, 0xCF, 0xDA, 0xDB,
    0xDC, 0xDD, 0xDE, 0xDF, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

static EBCDIC_TO_ASCII: [u8; 256] = [
    0x00, 0x01, 0x02, 0x03, 0x9C, 0x09, 0x86, 0x7F, 0x97, 0x8D, 0x8E, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x9D, 0x85, 0x08, 0x87, 0x18, 0x19, 0x92, 0x8F, 0x1C, 0x1D, 0x1E, 0x1F,
    0x80, 0x81, 0x82, 0x83, 0x84, 0x0A, 0x17, 0x1B, 0x88, 0x89, 0x8A, 0x8B, 0x8C, 0x05, 0x06, 0x07,
    0x90, 0x91, 0x16, 0x93, 0x94, 0x95, 0x96, 0x04, 0x98, 0x99, 0x9A, 0x9B, 0x14, 0x15, 0x9E, 0x1A,
    0x20, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xD5, 0x2E, 0x3C, 0x28, 0x2B, 0x7C,
    0x26, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0x21, 0x24, 0x2A, 0x29, 0x3B, 0x7E,
    0x2D, 0x2F, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xCB, 0x2C, 0x25, 0x5F, 0x3E, 0x3F,
    0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xC1, 0xC2, 0x60, 0x3A, 0x23, 0x40, 0x27, 0x3D, 0x22,
    0xC3, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9,
    0xCA, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x72, 0x5E, 0xCC, 0xCD, 0xCE, 0xCF, 0xD0,
    0xD1, 0xE5, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0xD2, 0xD3, 0xD4, 0x5B, 0xD6, 0xD7,
    0xD8, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0x5D, 0xE6, 0xE7,
    0x7B, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0xE8, 0xE9, 0xEA, 0xEB, 0xEC, 0xED,
    0x7D, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0xEE, 0xEF, 0xF0, 0xF1, 0xF2, 0xF3,
    0x5C, 0x9F, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

/// The effective byte-translation table (identity composed with any
/// ascii/ebcdic/ibm selection).
fn build_translation(conv: &Conv) -> Option<[u8; 256]> {
    let mut table = [0u8; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        *slot = i as u8;
    }
    if conv.ebcdic {
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = ASCII_TO_EBCDIC[i];
        }
    } else if conv.ibm {
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = ASCII_TO_IBM[i];
        }
    } else if conv.ascii {
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = EBCDIC_TO_ASCII[i];
        }
    }
    if conv.lcase {
        for slot in table.iter_mut() {
            if slot.is_ascii_uppercase() {
                *slot = slot.to_ascii_lowercase();
            }
        }
    }
    if conv.ucase {
        for slot in table.iter_mut() {
            if slot.is_ascii_lowercase() {
                *slot = slot.to_ascii_uppercase();
            }
        }
    }
    if conv.ebcdic || conv.ibm || conv.ascii || conv.lcase || conv.ucase {
        Some(table)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------

fn emit_stats(io: &mut Io, cfg: &Config, stats: &Stats, start: std::time::Instant) {
    let level = cfg.status.unwrap_or(StatusLevel::Default);
    if level == StatusLevel::None {
        return;
    }
    let _ = writeln!(
        io.stderr,
        "{}+{} records in\n{}+{} records out",
        stats.r_full, stats.r_partial, stats.w_full, stats.w_partial
    );
    if stats.r_truncate != 0 {
        let word = if stats.r_truncate == 1 {
            "truncated record"
        } else {
            "truncated records"
        };
        let _ = writeln!(io.stderr, "{} {word}", stats.r_truncate);
    }
    if level == StatusLevel::Noxfer {
        return;
    }
    let elapsed = start.elapsed().as_secs_f64();
    let si = human_base(stats.w_bytes, 1000);
    let iec = human_base(stats.w_bytes, 1024);
    // gnulib's print_xfer_stats picks the form by whether each rendering
    // "lacks a prefix" (is a bare integer, no unit suffix):
    //   si bare           -> "N bytes copied"  (n < 1000)
    //   si has unit, iec bare -> "N bytes (si) copied"  (1000 <= n < 1024)
    //   both have units   -> "N bytes (si, iec) copied"  (n >= 1024)
    let si_has_unit = si.chars().any(|c| c.is_alphabetic());
    let iec_has_unit = iec.chars().any(|c| c.is_alphabetic());
    let byte_word = if stats.w_bytes == 1 { "byte" } else { "bytes" };
    let size = if !si_has_unit {
        format!("{} {byte_word}", stats.w_bytes)
    } else if !iec_has_unit {
        format!("{} {byte_word} ({si})", stats.w_bytes)
    } else {
        format!("{} {byte_word} ({si}, {iec})", stats.w_bytes)
    };
    let rate = if elapsed > 0.0 {
        stats.w_bytes as f64 / elapsed
    } else {
        0.0
    };
    let _ = writeln!(
        io.stderr,
        "{size} copied, {elapsed:e} s, {}",
        rate_string(rate)
    );
}

fn rate_string(bytes_per_sec: f64) -> String {
    // dd.c renders the rate through human_readable with SI (base 1000) and a
    // fractional block size (the elapsed delta), which always carries a unit:
    // a zero rate is "0.0 kB/s", not "0/s" (probe: `dd of=/dev/full` prints
    // "0 bytes copied, 0.0001393 s, 0.0 kB/s").
    if bytes_per_sec < 1000.0 {
        // Below one kB the value is printed as tenths of a kB.
        let tenths = (bytes_per_sec / 100.0).round() as u64;
        if tenths == 0 {
            return "0.0 kB/s".to_string();
        }
        return format!("{}.{} kB/s", tenths / 10, tenths % 10);
    }
    format!("{}/s", human_base(bytes_per_sec as u64, 1000))
}

/// The whole command.
pub fn dd_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let cfg = match scan_args(args, io, ctx) {
        Err(code) => return Ok(code),
        Ok(ScanOutcome::Help) => {
            write!(
                io.stdout,
                "{}{}",
                DD_HELP_BODY,
                gnuhelp::footer("dd", "dd invocation")
            )?;
            return Ok(0);
        }
        Ok(ScanOutcome::Version) => {
            write!(
                io.stdout,
                "{}",
                gnuhelp::coreutils_version_no_gnu(
                    "dd",
                    "Paul Rubin, David MacKenzie, and Stuart Kemp"
                )
            )?;
            return Ok(0);
        }
        Ok(ScanOutcome::Run(cfg)) => cfg,
    };

    // Validation dd.c does after scanargs (the mutually-exclusive conv sets).
    let conv = cfg.conv;
    if (conv.ascii as u8 + conv.ebcdic as u8 + conv.ibm as u8) > 1 {
        let _ = writeln!(
            io.stderr,
            "dd: {}",
            tr!(
                ctx,
                "command.dd.error.cannot_combine_charset",
                "cannot combine any two of {{ascii,ebcdic,ibm}}"
            )
        );
        return Ok(1);
    }
    if conv.block && conv.unblock {
        let _ = writeln!(
            io.stderr,
            "dd: {}",
            tr!(
                ctx,
                "command.dd.error.cannot_combine_block_unblock",
                "cannot combine block and unblock"
            )
        );
        return Ok(1);
    }
    if conv.lcase && conv.ucase {
        let _ = writeln!(
            io.stderr,
            "dd: {}",
            tr!(
                ctx,
                "command.dd.error.cannot_combine_lcase_ucase",
                "cannot combine lcase and ucase"
            )
        );
        return Ok(1);
    }
    if conv.excl && conv.nocreat {
        let _ = writeln!(
            io.stderr,
            "dd: {}",
            tr!(
                ctx,
                "command.dd.error.cannot_combine_excl_nocreat",
                "cannot combine excl and nocreat"
            )
        );
        return Ok(1);
    }

    run_copy(&cfg, io, ctx, args)
}

fn run_copy(cfg: &Config, io: &mut Io, ctx: &Ctx, _args: &[OsString]) -> CmdResult {
    let start = std::time::Instant::now();
    let mut stats = Stats::default();

    // The WinuxCmd file-size limit contract (issue #1453): Windows has no
    // setrlimit(), so a POSIX parent declares RLIMIT_FSIZE through the
    // environment and dd enforces it at write time with GNU's SIGXFSZ death
    // shape -- a write that would pass the limit is capped at it and the
    // process exits 128+25 with no diagnostic and no summary. The canonical
    // variable is WINUXCMD_RLIMIT_FSIZE; rubash's ulimit emulation passes
    // "<soft>:<hard>" through __RUBASH_ULIMIT_F. "unlimited" and an invalid
    // value disable it (the latter warns once).
    let fsize_limit: Option<u64> = read_fsize_limit(ctx, io);

    // ---- resolve skip/seek/count into records + bytes --------------------
    let conv = cfg.conv;
    let ibs = cfg.ibs;
    let obs = cfg.obs;
    // `iflag=skip_bytes` / `iflag=count_bytes` / `oflag=seek_bytes` make the
    // operand a byte count, exactly like the trailing-B spelling (dd.c scan).
    let skip_is_bytes = cfg.skip_is_bytes || cfg.iflag.skip_bytes;
    let count_is_bytes = cfg.count_is_bytes || cfg.iflag.count_bytes;
    let seek_is_bytes = cfg.seek_is_bytes || cfg.oflag.seek_bytes;
    let (skip_records, skip_bytes) = if skip_is_bytes {
        (cfg.skip / ibs, cfg.skip % ibs)
    } else {
        (cfg.skip, 0)
    };
    let (seek_records, seek_bytes) = if seek_is_bytes {
        (cfg.seek / obs, cfg.seek % obs)
    } else {
        (cfg.seek, 0)
    };
    let (max_records, max_bytes) = match cfg.count {
        Some(n) if count_is_bytes => (n / ibs, n % ibs),
        Some(n) => (n, 0),
        None => (u64::MAX, 0),
    };

    // ---- open input ------------------------------------------------------
    // Stream directly from `io.stdin` so `count=N` / `count=0` never drains
    // the whole stream into memory or steals bytes from later readers (#2161).
    let mut input: Box<dyn Read + '_> = if let Some(ref name) = cfg.input {
        match crate::fsutil::open_read_operand(ctx, name) {
            Ok(r) => r,
            Err(e) => {
                let reason = crate::fsutil::gnu_open_reason(ctx, name, &e, false);
                let _ = writeln!(
                    io.stderr,
                    "dd: {}",
                    tr!(
                        ctx,
                        "command.dd.error.open_input",
                        "failed to open '{name}': {reason}",
                        name = name,
                        reason = reason
                    )
                );
                return Ok(1);
            }
        }
    } else {
        Box::new(&mut *io.stdin)
    };

    // ---- open output -----------------------------------------------------
    let mut output: Sink = if let Some(ref name) = cfg.output {
        // Synthesized devices: /dev/full's writes fail ENOSPC; /dev/null and
        // friends are just a sink. Route the Full case to a failing sink so
        // the write path reports "No space left on device".
        if winux_core::path::synthesized_device(name)
            == Some(winux_core::path::SynthesizedDevice::Full)
        {
            Sink::Failing
        } else {
            // excl/nocreat/notrunc/seek shape the open like dd.c's flags. The
            // fsutil resolver maps /dev/null -> NUL, so a device rides this path.
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true);
            if cfg.oflag.append {
                opts.append(true);
            }
            if cfg.conv.excl {
                opts.create_new(true);
            } else if cfg.conv.nocreat {
                // create(false): the file must exist
            } else {
                opts.create(true);
            }
            if !cfg.conv.notrunc && seek_records == 0 && seek_bytes == 0 {
                opts.truncate(true);
            }
            let path = crate::fsutil::resolve(ctx, name);
            match opts.open(&path) {
                Ok(f) => Sink::File(f),
                Err(e) => {
                    let reason = crate::fsutil::gnu_open_reason(ctx, name, &e, true);
                    let _ = writeln!(
                        io.stderr,
                        "dd: {}",
                        tr!(
                            ctx,
                            "command.dd.error.open_output",
                            "failed to open '{name}': {reason}",
                            name = name,
                            reason = reason
                        )
                    );
                    return Ok(1);
                }
            }
        }
    } else {
        Sink::Buf(Vec::new())
    };

    // ---- skip input ------------------------------------------------------
    // GNU seeks; a non-seekable stdin is consumed block by block. We try a
    // skip over the reader with read-and-discard, which matches the observable
    // result for both.
    if skip_records > 0 || skip_bytes > 0 {
        let total = skip_records.saturating_mul(ibs).saturating_add(skip_bytes);
        let skipped = discard_input(&mut input, total).unwrap_or(0);
        // POSIX leaves "skip past EOF" unspecified; GNU warns and continues
        // (probe: `dd if=3byte of=out skip=100 bs=512` prints
        // "dd: input.bin: cannot skip to specified offset", rc 0).
        if skipped < total && cfg.status.unwrap_or(StatusLevel::Default) != StatusLevel::None {
            let _ = writeln!(
                io.stderr,
                "dd: {}",
                tr!(
                    ctx,
                    "command.dd.warning.cannot_skip_offset",
                    "{name}: cannot skip to specified offset",
                    name = cfg
                        .input
                        .clone()
                        .unwrap_or_else(|| "standard input".to_string())
                )
            );
        }
    }

    // ---- seek output -----------------------------------------------------
    // A real file honours a true seek and, without conv=notrunc, ftruncates to
    // the seek offset first (dd.c: `iftruncate (size)` only when !NOTRUNC).
    // stdout (a pipe or captured buffer) cannot lseek, so GNU zero-fills the
    // gap; we do the same with NUL writes.
    if seek_records > 0 || seek_bytes > 0 {
        let pad = seek_records.saturating_mul(obs).saturating_add(seek_bytes);
        match &mut output {
            Sink::File(f) => {
                use std::io::Seek;
                if !cfg.conv.notrunc {
                    // Commit the size at the seek point before writing data.
                    let _ = f.set_len(pad);
                }
                if f.seek(io::SeekFrom::Start(pad)).is_err() {
                    let _ = writeln!(
                        io.stderr,
                        "dd: {}: cannot seek: seek failed",
                        cfg.output.clone().unwrap_or_default()
                    );
                    return Ok(1);
                }
            }
            Sink::Buf(_) | Sink::Failing => {
                let zeros = vec![0u8; 8192.min(pad.max(1) as usize)];
                let mut remaining = pad;
                while remaining > 0 {
                    let n = remaining.min(zeros.len() as u64) as usize;
                    if output.write_all(&zeros[..n]).is_err() {
                        if cfg.status.unwrap_or(StatusLevel::Default) != StatusLevel::None {
                            let _ = writeln!(
                                io.stderr,
                                "dd: {}",
                                tr!(
                                    ctx,
                                    "command.dd.error.write_named",
                                    "error writing '{name}': {reason}",
                                    name = cfg
                                        .output
                                        .clone()
                                        .unwrap_or_else(|| "standard output".to_string()),
                                    reason = "No space left on device"
                                )
                            );
                        }
                        return Ok(1);
                    }
                    remaining -= n as u64;
                }
            }
        }
    }

    // ---- the copy loop ---------------------------------------------------
    // dd.c's model exactly: a single `obuf` of `output_blocksize` that
    // `write_output` drains; a full drain is a FULL write, a non-empty tail
    // at EOF is ONE partial write. This is why `dd ibs=2 conv=sync` over
    // "abc" reports `1+1 records out` (the padded 4-byte block is a phantom
    // full 2-byte write plus a partial 2-byte tail), which a naive
    // per-input-block write would not reproduce.
    let translation = build_translation(&conv);
    let mut ibuf = vec![0u8; ibs as usize];
    let mut copy = CopyState::new(cfg, translation);
    let mut read_err = false;

    {
        let sink_is_file = output.is_file();
        let mut writer = Writer::new(&mut output, obs);
        // The file-size limit only bites a regular-file `of=`; a stdout pipe
        // or console is exempt (Linux scopes RLIMIT_FSIZE to regular files).
        if sink_is_file {
            writer.fsize_left = fsize_limit;
        }
        loop {
            if stats.r_full + stats.r_partial
                >= max_records.saturating_add(u64::from(max_bytes > 0))
            {
                break;
            }
            let want = if stats.r_full + stats.r_partial >= max_records {
                max_bytes
            } else {
                ibs
            };
            if want == 0 {
                break;
            }
            // conv=sync+noerror pre-fills so an errored/short read is padded.
            if conv.sync && conv.noerror {
                let fill = if conv.block || conv.unblock { b' ' } else { 0 };
                ibuf[..ibs as usize].fill(fill);
            }
            let n = match read_block(&mut input, &mut ibuf[..want as usize], cfg.iflag.fullblock) {
                Ok(0) => break, // EOF
                Ok(n) => n,
                Err(e) => {
                    if !conv.noerror {
                        if cfg.status.unwrap_or(StatusLevel::Default) != StatusLevel::None {
                            let _ = writeln!(
                                io.stderr,
                                "dd: {}",
                                tr!(
                                    ctx,
                                    "command.dd.error.read_named",
                                    "error reading '{name}': {reason}",
                                    name = cfg
                                        .input
                                        .clone()
                                        .unwrap_or_else(|| "standard input".to_string()),
                                    reason = crate::fsutil::reason(&e)
                                )
                            );
                        }
                        read_err = true;
                        break;
                    }
                    // noerror: report, skip the bad block, continue.
                    let _ = writeln!(
                        io.stderr,
                        "dd: {}",
                        tr!(
                            ctx,
                            "command.dd.error.read_named",
                            "error reading '{name}': {reason}",
                            name = cfg
                                .input
                                .clone()
                                .unwrap_or_else(|| "standard input".to_string()),
                            reason = crate::fsutil::reason(&e)
                        )
                    );
                    continue;
                }
            };

            let mut n_bytes = n as u64;
            if n_bytes < want {
                stats.r_partial += 1;
                if conv.sync {
                    let fill = if conv.block || conv.unblock { b' ' } else { 0 };
                    ibuf[n..want as usize].fill(fill);
                    n_bytes = want;
                }
            } else {
                stats.r_full += 1;
            }

            copy.run(&ibuf[..n_bytes as usize], &mut writer);
            if writer.err.is_some() {
                break;
            }
        }
        drop(input);
        copy.finish(&mut writer);
        writer.finish();
        stats.w_full = writer.w_full;
        stats.w_partial = writer.w_partial;
        stats.w_bytes = writer.w_bytes;
        stats.r_truncate = copy.r_truncate;
        if writer.xfsz {
            // GNU dies by SIGXFSZ: no diagnostic, no summary, status 128+25.
            let _ = output.flush();
            return Ok(128 + 25);
        }
        if let Some(e) = writer.err.take() {
            // A write failure (e.g. /dev/full ENOSPC): report and fail. GNU's
            // summary is still printed after a write error, so fall through.
            if cfg.status.unwrap_or(StatusLevel::Default) != StatusLevel::None {
                let _ = writeln!(
                    io.stderr,
                    "dd: {}",
                    tr!(
                        ctx,
                        "command.dd.error.write_named",
                        "error writing '{name}': {reason}",
                        name = cfg
                            .output
                            .clone()
                            .unwrap_or_else(|| "standard output".to_string()),
                        reason = crate::fsutil::reason(&e)
                    )
                );
            }
            let _ = output.flush();
            emit_stats(io, cfg, &stats, start);
            return Ok(1);
        }
    }

    // Drain the stdout buffer (the Sink::Buf case) into io.stdout now that the
    // output borrow has ended, and flush a file sink.
    if let Sink::Buf(buf) = output {
        io.stdout.write_all(&buf)?;
    }
    let _ = io.stdout.flush();

    emit_stats(io, cfg, &stats, start);
    Ok(if read_err { 1 } else { 0 })
}

/// Output destination: a real file (so `seek=`/`conv=notrunc` can truly seek
/// and truncate like dd.c), or an in-memory buffer for stdout (a non-seekable
/// capture, where `seek=` degrades to NUL padding exactly as GNU's failed
/// `lseek` does).
enum Sink {
    File(std::fs::File),
    Buf(Vec<u8>),
    /// `/dev/full`: every write fails with ENOSPC, like the synthesized
    /// device's Linux behaviour.
    Failing,
}

impl Sink {
    /// True when the sink can lseek/ftruncate.
    fn is_file(&self) -> bool {
        matches!(self, Sink::File(_))
    }
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Sink::File(f) => f.write(buf),
            Sink::Buf(v) => {
                v.extend_from_slice(buf);
                Ok(buf.len())
            }
            // /dev/full: ENOSPC. io::ErrorKind::StorageFull renders as
            // "No space left on device" through fsutil::reason; a raw OS
            // error number would map to the wrong Win32 string.
            Sink::Failing => Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "No space left on device",
            )),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Sink::File(f) => f.flush(),
            Sink::Buf(_) => Ok(()),
            Sink::Failing => Ok(()),
        }
    }
}

fn read_block(input: &mut dyn Read, buf: &mut [u8], fullblock: bool) -> io::Result<usize> {
    if !fullblock {
        // A single read; dd's partial-vs-full accounting keys off this return.
        return input.read(buf);
    }
    // `iflag=fullblock` (dd.c `iread_fullblock`): accumulate reads until the
    // block is full or a read returns 0 (EOF), so a pipe short read no longer
    // counts as a partial record and truncates `count=N` (#2180). An error
    // after a partial fill returns the bytes read so far, exactly like dd.c
    // (`return nread ? nread : n`); the error resurfaces on the next call.
    let mut nread = 0;
    while nread < buf.len() {
        match input.read(&mut buf[nread..]) {
            Ok(0) => break,
            Ok(n) => nread += n,
            Err(_) if nread > 0 => return Ok(nread),
            Err(e) => return Err(e),
        }
    }
    Ok(nread)
}

fn discard_input(input: &mut dyn Read, total: u64) -> io::Result<u64> {
    let mut tmp = [0u8; 8192];
    let mut remaining = total;
    while remaining > 0 {
        let want = remaining.min(tmp.len() as u64) as usize;
        let n = input.read(&mut tmp[..want])?;
        if n == 0 {
            break;
        }
        remaining -= n as u64;
    }
    Ok(total - remaining)
}

/// Read the file-size limit contract (issue #1453). `WINUXCMD_RLIMIT_FSIZE`
/// is the canonical variable (a byte count, or "unlimited"); rubash's ulimit
/// emulation passes `soft:hard` through `__RUBASH_ULIMIT_F`. An invalid value
/// warns once and disables the limit.
fn read_fsize_limit(ctx: &Ctx, io: &mut Io) -> Option<u64> {
    let raw = ctx
        .env
        .get("WINUXCMD_RLIMIT_FSIZE")
        .or_else(|| ctx.env.get("__RUBASH_ULIMIT_F"))
        .map(|v| v.to_string_lossy().into_owned())?;
    let value = match raw.split(':').next() {
        Some(v) => v.trim().to_string(),
        None => raw.clone(),
    };
    if value.is_empty() || value == "unlimited" {
        return None;
    }
    // RLIM_INFINITY sentinel.
    if value == "18446744073709551615" {
        return None;
    }
    match value.parse::<u64>() {
        Ok(n) => Some(n),
        Err(_) => {
            let _ = writeln!(
                io.stderr,
                "dd: {}",
                tr!(
                    ctx,
                    "command.dd.warning.invalid_rlimit_fsize",
                    "warning: ignoring invalid WINUXCMD_RLIMIT_FSIZE value; file size limit not enforced"
                )
            );
            None
        }
    }
}

/// The output side, modelled on dd.c's `obuf`/`oc`/`write_output`: it fills
/// an `output_blocksize` buffer and counts a full write only when that buffer
/// drains, so block/unblock/sync report the padded-record counts GNU does.
struct Writer<'a> {
    inner: &'a mut dyn Write,
    obs: usize,
    buf: Vec<u8>,
    oc: usize,
    w_full: u64,
    w_partial: u64,
    w_bytes: u64,
    err: Option<io::Error>,
    /// Remaining bytes allowed by RLIMIT_FSIZE (None = unlimited). Only set
    /// for a regular-file `of=`, never for a pipe/console stdout.
    fsize_left: Option<u64>,
    /// Set when a write was capped by the file-size limit (SIGXFSZ shape).
    xfsz: bool,
}

impl<'a> Writer<'a> {
    fn new(inner: &'a mut dyn Write, obs: u64) -> Self {
        let obs = obs.max(1) as usize;
        Writer {
            inner,
            obs,
            buf: vec![0u8; obs],
            oc: 0,
            w_full: 0,
            w_partial: 0,
            w_bytes: 0,
            err: None,
            fsize_left: None,
            xfsz: false,
        }
    }

    fn put(&mut self, b: u8) {
        if self.err.is_some() || self.xfsz {
            return;
        }
        self.buf[self.oc] = b;
        self.oc += 1;
        if self.oc >= self.obs {
            self.write_output();
        }
    }

    fn write_output(&mut self) {
        if self.err.is_some() || self.xfsz {
            return;
        }
        self.write_buf(self.oc);
    }

    /// Write `len` bytes of the buffer, honoring the file-size limit: a write
    /// that would pass it is capped, the overflow is dropped, and `xfsz` is
    /// set so the caller exits 128+25 with no diagnostic.
    fn write_buf(&mut self, len: usize) {
        let mut len = len;
        if let Some(left) = self.fsize_left {
            if (len as u64) > left {
                len = left as usize;
                self.xfsz = true;
            }
        }
        if let Err(e) = self.inner.write_all(&self.buf[..len]) {
            self.err = Some(e);
            return;
        }
        if let Some(left) = &mut self.fsize_left {
            *left -= len as u64;
        }
        self.w_bytes += len as u64;
        if len == self.oc {
            self.w_full += 1;
        }
        self.oc = 0;
    }

    /// dd.c: `if (oc != 0) { ... if (nwritten != 0) w_partial++; }`.
    fn finish(&mut self) {
        if self.err.is_none() && !self.xfsz && self.oc != 0 {
            let len = self.oc;
            if let Some(left) = self.fsize_left {
                if (len as u64) > left {
                    // The tail overflows the limit: cap and flag the abort.
                    let take = left as usize;
                    if take > 0 && self.inner.write_all(&self.buf[..take]).is_ok() {
                        self.w_bytes += take as u64;
                        if let Some(l) = &mut self.fsize_left {
                            *l -= take as u64;
                        }
                    }
                    self.xfsz = true;
                    self.oc = 0;
                    return;
                }
            }
            match self.inner.write_all(&self.buf[..len]) {
                Ok(()) => {
                    self.w_bytes += len as u64;
                    if let Some(l) = &mut self.fsize_left {
                        *l -= len as u64;
                    }
                    self.w_partial += 1;
                }
                Err(e) => self.err = Some(e),
            }
            self.oc = 0;
        }
    }
}

/// Stateful converter: dd.c's `copy_simple` / `copy_with_block` /
/// `copy_with_unblock` plus `conv=swab`'s carried odd byte.
struct CopyState {
    conv: Conv,
    translation: Option<[u8; 256]>,
    cbs: u64,
    swab_saved: Option<u8>,
    col: u64,
    pending_spaces: u64,
    r_truncate: u64,
    /// The separator bytes after any charset translation (dd.c's
    /// `space_character` / `newline_character`): ASCII `0x20`/`0x0A` normally,
    /// EBCDIC `0x40`/`0x25` under conv=ebcdic/ibm.
    space_char: u8,
    newline_char: u8,
}

impl CopyState {
    fn new(cfg: &Config, translation: Option<[u8; 256]>) -> Self {
        // dd.c picks the space/newline output bytes from the composed table.
        let (space_char, newline_char) = match &translation {
            Some(t) => (t[0x20], t[0x0A]),
            None => (0x20, 0x0A),
        };
        CopyState {
            conv: cfg.conv,
            translation,
            cbs: cfg.cbs.max(1),
            swab_saved: None,
            col: 0,
            pending_spaces: 0,
            r_truncate: 0,
            space_char,
            newline_char,
        }
    }

    fn run(&mut self, block: &[u8], w: &mut Writer<'_>) {
        let mut data: Vec<u8> = block.to_vec();
        if let Some(t) = &self.translation {
            for b in data.iter_mut() {
                *b = t[*b as usize];
            }
        }
        if self.conv.swab {
            data = self.swab(&data);
        }
        if self.conv.block {
            self.copy_with_block(&data, w);
        } else if self.conv.unblock {
            self.copy_with_unblock(&data, w);
        } else {
            for &b in &data {
                w.put(b);
            }
        }
    }

    fn swab(&mut self, data: &[u8]) -> Vec<u8> {
        let mut input: Vec<u8> = Vec::with_capacity(data.len() + 1);
        if let Some(saved) = self.swab_saved.take() {
            input.push(saved);
        }
        input.extend_from_slice(data);
        let mut out = Vec::with_capacity(input.len());
        let mut i = 0;
        while i + 1 < input.len() {
            out.push(input[i + 1]);
            out.push(input[i]);
            i += 2;
        }
        if i < input.len() {
            self.swab_saved = Some(input[i]);
        }
        out
    }

    /// dd.c `copy_with_block`: pad a newline-terminated record to cbs with
    /// spaces; a record that fills cbs without a newline increments
    /// r_truncate and its overflow is dropped.
    fn copy_with_block(&mut self, data: &[u8], w: &mut Writer<'_>) {
        for &b in data {
            if b == self.newline_char {
                while self.col < self.cbs {
                    w.put(self.space_char);
                    self.col += 1;
                }
                self.col = 0;
            } else {
                if self.col == self.cbs {
                    self.r_truncate += 1;
                } else if self.col < self.cbs {
                    w.put(b);
                }
                self.col += 1;
            }
        }
    }

    /// dd.c `copy_with_unblock`: every cbs bytes becomes one output line,
    /// with trailing spaces stripped and a newline appended.
    fn copy_with_unblock(&mut self, data: &[u8], w: &mut Writer<'_>) {
        let mut i = 0usize;
        while i < data.len() {
            let c = data[i];
            if self.col >= self.cbs {
                self.col = 0;
                self.pending_spaces = 0;
                w.put(self.newline_char);
                continue;
            }
            self.col += 1;
            if c == self.space_char {
                self.pending_spaces += 1;
            } else {
                while self.pending_spaces > 0 {
                    w.put(self.space_char);
                    self.pending_spaces -= 1;
                }
                w.put(c);
            }
            i += 1;
        }
    }

    /// dd.c tail: emit the carried swab byte, pad an unterminated block
    /// record to cbs, and add the final unblock newline.
    fn finish(&mut self, w: &mut Writer<'_>) {
        if let Some(saved) = self.swab_saved.take() {
            w.put(saved);
        }
        if self.conv.block && self.col > 0 {
            while self.col < self.cbs {
                w.put(self.space_char);
                self.col += 1;
            }
        }
        if self.conv.unblock && self.col != 0 {
            w.put(self.newline_char);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = dd_cmd(&os_args, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    // Probed against `dd (coreutils) 9.4`, LC_ALL=C.UTF-8.
    #[test]
    fn option_prefixes_and_arguments_precede_operands() {
        let sc = ScratchCtx::new("dd-options");
        assert_eq!(run(&sc, &["--h"], ""), run(&sc, &["--help"], ""));
        assert_eq!(run(&sc, &["--v"], ""), run(&sc, &["--version"], ""));
        for (arg, message) in [
            ("-Q", "invalid option -- 'Q'"),
            ("--h=x", "option '--help' doesn't allow an argument"),
            ("--v=x", "option '--version' doesn't allow an argument"),
        ] {
            let expected = format!("dd: {message}\nTry 'dd --help' for more information.\n");
            assert_eq!(run(&sc, &["bs=0", arg], ""), (1, String::new(), expected));
        }
    }

    #[test]
    fn numeric_and_option_diagnostics() {
        let sc = ScratchCtx::new("dd-diagnostics");
        assert_eq!(
            run(&sc, &["bs=0"], ""),
            (1, String::new(), "dd: invalid number: '0'\n".into())
        );
        for args in [&["--bad-option"][..], &["bs=0", "--bad-option"]] {
            assert_eq!(run(&sc, args, ""), (1, String::new(),
                "dd: unrecognized option '--bad-option'\nTry 'dd --help' for more information.\n".into()));
        }
        assert!(run(&sc, &["--", "--bad-option"], "")
            .2
            .contains("unrecognized operand"));
    }

    #[test]
    fn human_base_matches_probed_shapes() {
        assert_eq!(human_base(999, 1000), "999");
        assert_eq!(human_base(1000, 1000), "1.0 kB");
        assert_eq!(human_base(9999, 1000), "10 kB");
        assert_eq!(human_base(1000000, 1000), "1.0 MB");
        assert_eq!(human_base(1024, 1024), "1.0 KiB");
        assert_eq!(human_base(1048576, 1024), "1.0 MiB");
        assert_eq!(human_base(999999, 1024), "977 KiB");
        assert_eq!(human_base(1500000, 1024), "1.4 MiB");
    }

    #[test]
    fn number_parsing_suffixes() {
        assert!(matches!(parse_integer("1"), Num::Ok(1)));
        assert!(matches!(parse_integer("1c"), Num::Ok(1)));
        assert!(matches!(parse_integer("1w"), Num::Ok(2)));
        assert!(matches!(parse_integer("1b"), Num::Ok(512)));
        assert!(matches!(parse_integer("1k"), Num::Ok(1024)));
        assert!(matches!(parse_integer("1K"), Num::Ok(1024)));
        assert!(matches!(parse_integer("1kB"), Num::Ok(1000)));
        assert!(matches!(parse_integer("1KiB"), Num::Ok(1024)));
        assert!(matches!(parse_integer("1M"), Num::Ok(n) if n == 1024 * 1024));
        assert!(matches!(parse_integer("1MB"), Num::Ok(n) if n == 1_000_000));
        assert!(matches!(parse_integer("1x1M"), Num::Ok(n) if n == 1024 * 1024));
        assert!(matches!(parse_integer("2x512"), Num::Ok(n) if n == 1024));
        assert!(matches!(parse_integer("x"), Num::Invalid));
        assert!(matches!(parse_integer(""), Num::Invalid));
        assert!(matches!(parse_integer("bogus"), Num::Invalid));
    }

    // The two accounting lines dd prints to stderr. Probed:
    //   "abc" (3 bytes) with default 512-byte blocks -> 0+1 records in/out
    //   ibs=2 over "abc" -> 1+1 records in (one full, one partial)
    #[test]
    fn accounting_lines() {
        let sc = ScratchCtx::new("dd-acct");
        let (rc, out, err) = run(&sc, &["status=noxfer"], "abc");
        assert_eq!(rc, 0);
        assert_eq!(out, "abc");
        assert!(
            err.starts_with("0+1 records in\n0+1 records out\n"),
            "{err:?}"
        );

        let (_, _, err) = run(&sc, &["ibs=2", "status=noxfer"], "abc");
        assert!(err.starts_with("1+1 records in\n"), "{err:?}");
    }

    // status=none suppresses the whole summary. Probed: no stderr line.
    #[test]
    fn status_none_is_silent() {
        let sc = ScratchCtx::new("dd-none");
        let (rc, out, err) = run(&sc, &["status=none"], "DATA");
        assert_eq!((rc, out.as_str()), (0, "DATA"));
        assert_eq!(err, "");
    }

    // conv=lcase / conv=ucase, probed: "AbC" -> "abc" / "ABC".
    #[test]
    fn conv_case() {
        let sc = ScratchCtx::new("dd-case");
        let (_, out, _) = run(&sc, &["conv=lcase", "status=none"], "AbC DeF\n");
        assert_eq!(out, "abc def\n");
        let (_, out, _) = run(&sc, &["conv=ucase", "status=none"], "AbC DeF\n");
        assert_eq!(out, "ABC DEF\n");
    }

    // conv=swab, probed: "abcdef" -> "badcfe"; odd tail "abcde" -> "badce".
    #[test]
    fn conv_swab() {
        let sc = ScratchCtx::new("dd-swab");
        let (_, out, _) = run(&sc, &["conv=swab", "status=none"], "abcdef");
        assert_eq!(out, "badcfe");
        let (_, out, _) = run(&sc, &["conv=swab", "status=none"], "abcde");
        assert_eq!(out, "badce");
    }

    // conv=notrunc to a file: the existing tail after the write is preserved.
    #[test]
    fn conv_notrunc_preserves_tail() {
        let sc = ScratchCtx::new("dd-notrunc");
        std::fs::write(sc.path("f"), "0123456789").unwrap();
        let (rc, _, _) = run(&sc, &["of=f", "conv=notrunc", "status=none"], "XXXX");
        assert_eq!(rc, 0);
        assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "XXXX456789");
    }

    // conv=block cbs=4, probed: "ab\ncdef\ngh" -> "ab  cdefgh  " (each
    // newline-terminated record padded to cbs with spaces; a full record
    // loses its newline and the final `gh` is padded at EOF).
    #[test]
    fn conv_block() {
        let sc = ScratchCtx::new("dd-block");
        let (_, out, _) = run(&sc, &["conv=block", "cbs=4", "status=none"], "ab\ncdef\ngh");
        assert_eq!(out, "ab  cdefgh  ");
    }

    // conv=unblock cbs=4, probed: "abcd  efgh  " -> "abcd\n  ef\ngh\n"
    // (every cbs bytes is a line; trailing spaces are stripped, a newline
    // appended, and a short final chunk still gets its newline).
    #[test]
    fn conv_unblock() {
        let sc = ScratchCtx::new("dd-unblock");
        let (_, out, _) = run(
            &sc,
            &["conv=unblock", "cbs=4", "status=none"],
            "abcd  efgh  ",
        );
        assert_eq!(out, "abcd\n  ef\ngh\n");
    }

    // A bad operand and an invalid number are the probed diagnostics.
    #[test]
    fn bad_operands() {
        let sc = ScratchCtx::new("dd-bad");
        let (rc, _, err) = run(&sc, &["foo=bar"], "");
        assert_eq!(rc, 1);
        assert!(err.contains("unrecognized operand 'foo=bar'"), "{err}");
        let (rc, _, err) = run(&sc, &["bs=x"], "");
        assert_eq!(rc, 1);
        assert!(err.contains("invalid number: 'x'"), "{err}");
        let (rc, _, err) = run(&sc, &["conv=bogus"], "");
        assert_eq!(rc, 1);
        assert!(err.contains("invalid conversion"), "{err}");
    }

    // help/version are the probed text.
    #[test]
    fn help_version() {
        let sc = ScratchCtx::new("dd-hv");
        let (rc, out, _) = run(&sc, &["--help"], "");
        assert_eq!(rc, 0);
        assert!(
            out.starts_with("Usage: dd [OPERAND]...\n  or:  dd OPTION\n"),
            "{out}"
        );
        assert!(out.ends_with("or available locally via: info '(coreutils) dd invocation'\n"));
        let (rc, out, _) = run(&sc, &["--version"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("dd (coreutils) 9.4\n"), "{out}");
        assert!(out.ends_with("Written by Paul Rubin, David MacKenzie, and Stuart Kemp.\n"));
    }

    // The RLIMIT_FSIZE contract (#1453): a regular-file write past the limit
    // is capped and exits 128+25 silently; an exact-boundary write succeeds.
    fn run_env(sc: &mut ScratchCtx, args: &[&str], stdin: &str) -> (u32, String) {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = dd_cmd(&os_args, &mut io.split(), &ctx).unwrap();
        (rc, io.err())
    }

    #[test]
    fn fsize_limit_caps_and_signals() {
        let mut sc = ScratchCtx::new("dd-rlimit");
        std::fs::write(sc.path("in"), "x".repeat(64)).unwrap();
        std::fs::write(sc.path("out"), "").unwrap();
        sc.env.set("WINUXCMD_RLIMIT_FSIZE", "10");
        let (rc, err) = run_env(
            &mut sc,
            &["if=in", "of=out", "bs=4", "obs=4", "count=16"],
            "",
        );
        assert_eq!(rc, 128 + 25, "{err}");
        assert_eq!(err, "");
        assert_eq!(std::fs::read(sc.path("out")).unwrap().len(), 10);
    }

    #[test]
    fn fsize_limit_exact_write_succeeds() {
        let mut sc = ScratchCtx::new("dd-rlimit-exact");
        std::fs::write(sc.path("in"), "12345678").unwrap();
        std::fs::write(sc.path("out"), "").unwrap();
        sc.env.set("WINUXCMD_RLIMIT_FSIZE", "8");
        let (rc, _) = run_env(&mut sc, &["if=in", "of=out", "bs=8", "count=1"], "");
        assert_eq!(rc, 0);
        assert_eq!(std::fs::read(sc.path("out")).unwrap(), b"12345678");
    }

    #[test]
    fn dev_full_write_fails_enospc() {
        let sc = ScratchCtx::new("dd-full");
        let (rc, err) = run_env(&mut ScratchCtx::new("dd-full2"), &["of=/dev/full"], "abc");
        let _ = sc;
        assert_eq!(rc, 1);
        assert!(err.contains("No space left on device"), "{err}");
    }

    #[test]
    fn count_n_and_count_zero_do_not_drain_stdin() {
        let sc = ScratchCtx::new("dd-streaming-count");
        let mut mem = MemIo::new("AAAABBBB");
        let mut split = mem.split();
        let rc = dd_cmd(
            &[
                OsString::from("bs=4"),
                OsString::from("count=1"),
                OsString::from("status=none"),
            ],
            &mut split,
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        let mut rest = String::new();
        let _ = split.stdin.read_to_string(&mut rest);
        assert_eq!(rest, "BBBB");
        assert_eq!(mem.out(), "AAAA");

        let mut mem2 = MemIo::new("AAAABBBB");
        let mut split2 = mem2.split();
        let rc2 = dd_cmd(
            &[OsString::from("count=0"), OsString::from("status=none")],
            &mut split2,
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc2, 0);
        let mut rest2 = String::new();
        let _ = split2.stdin.read_to_string(&mut rest2);
        assert_eq!(rest2, "AAAABBBB");
        assert_eq!(mem2.out(), "");
    }

    /// A stdin that hands out one pre-recorded chunk per `read()`, modelling
    /// the piped-stdin short reads issue #2180 reports (a real pipe drips
    /// bytes as the writer schedules; this makes that deterministic).
    struct ChunkReader {
        chunks: Vec<&'static str>,
        pos: usize,
    }

    impl ChunkReader {
        fn new(chunks: &[&'static str]) -> Self {
            ChunkReader {
                chunks: chunks.to_vec(),
                pos: 0,
            }
        }

        /// Bytes not yet handed out, i.e. what a later pipeline reader would
        /// still see after dd stops (the #2161 streaming contract).
        fn remaining(&self) -> String {
            self.chunks[self.pos..].concat()
        }
    }

    impl Read for ChunkReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos >= self.chunks.len() {
                return Ok(0);
            }
            let chunk = self.chunks[self.pos];
            self.pos += 1;
            let n = chunk.len().min(buf.len());
            buf[..n].copy_from_slice(&chunk.as_bytes()[..n]);
            Ok(n)
        }
    }

    fn run_reader(
        sc: &ScratchCtx,
        args: &[&str],
        reader: &mut ChunkReader,
    ) -> (u32, String, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let rc = {
            let mut io = Io {
                stdin: reader,
                stdout: &mut out,
                stderr: &mut err,
            };
            let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
            dd_cmd(&os_args, &mut io, &sc.ctx()).unwrap()
        };
        let rest = reader.remaining();
        (
            rc,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
            rest,
        )
    }

    // iflag=fullblock (#2180): with the flag dd accumulates short pipe reads
    // until the block is full (dd.c `iread_fullblock`), so the issue's shape
    // — `printf ab; sleep; printf cd | dd bs=4 count=1 iflag=fullblock` —
    // yields "abcd" and `1+0 records in`. Without the flag the first short
    // read IS the record: "ab", `0+1 records in` (both probed against GNU
    // coreutils; the no-flag half is the issue's repro 4).
    #[test]
    fn fullblock_accumulates_short_reads() {
        let sc = ScratchCtx::new("dd-fullblock");
        let mut r = ChunkReader::new(&["ab", "cd"]);
        let (rc, out, err, rest) = run_reader(
            &sc,
            &["bs=4", "count=1", "iflag=fullblock", "status=noxfer"],
            &mut r,
        );
        assert_eq!(rc, 0);
        assert_eq!(out, "abcd");
        assert!(err.starts_with("1+0 records in\n"), "{err}");
        assert_eq!(rest, "");

        let sc2 = ScratchCtx::new("dd-nofullblock");
        let mut r2 = ChunkReader::new(&["ab", "cd"]);
        let (rc2, out2, err2, rest2) =
            run_reader(&sc2, &["bs=4", "count=1", "status=noxfer"], &mut r2);
        assert_eq!(rc2, 0);
        assert_eq!(out2, "ab");
        assert!(err2.starts_with("0+1 records in\n"), "{err2}");
        assert_eq!(rest2, "cd");
    }

    // fullblock with count=2 over a byte-drip: two accumulated blocks out,
    // `2+0 records in`, and the tail chunk stays unconsumed for the next
    // pipeline reader (the #2161 streaming contract survives fullblock).
    #[test]
    fn fullblock_count_two_stops_at_block_boundary() {
        let sc = ScratchCtx::new("dd-fullblock-count2");
        let mut r = ChunkReader::new(&["AA", "AA", "BB", "BB", "CC"]);
        let (rc, out, err, rest) = run_reader(
            &sc,
            &["bs=4", "count=2", "iflag=fullblock", "status=noxfer"],
            &mut r,
        );
        assert_eq!(rc, 0);
        assert_eq!(out, "AAAABBBB");
        assert!(err.starts_with("2+0 records in\n"), "{err}");
        assert_eq!(rest, "CC");
    }

    // fullblock still reports a partial record when EOF arrives before the
    // block fills: "ab" + "c" with bs=4 copies "abc" and counts `0+1` —
    // a short return then means EOF, never a mid-stream drip.
    #[test]
    fn fullblock_partial_only_at_eof() {
        let sc = ScratchCtx::new("dd-fullblock-eof");
        let mut r = ChunkReader::new(&["ab", "c"]);
        let (rc, out, err, rest) = run_reader(
            &sc,
            &["bs=4", "count=1", "iflag=fullblock", "status=noxfer"],
            &mut r,
        );
        assert_eq!(rc, 0);
        assert_eq!(out, "abc");
        assert!(err.starts_with("0+1 records in\n"), "{err}");
        assert_eq!(rest, "");
    }
}
