//! `xxd` — make a hexdump or do the reverse, vim xxd semantics (#1488,
//! compatibility gaps #1950).
//!
//! Oracle: vim 9.2.1417 `src/xxd/xxd.c` (`xxd 2026-06-16 by Juergen Weigert
//! et al.`), built from that tag and probed under WSL. The port follows the
//! C program statement by statement, so every mode keeps xxd's exact byte
//! layout, quirks included:
//!
//! * Option scan (xxd.c `main`): a leading `--` folds to `-` and only the
//!   first two characters name the option, so `-ps`, `--autoskip`,
//!   `-capitalize` and `--version` all work. A value option takes an
//!   attached value unless the attached text spells its long name (`-cols`,
//!   `-group`, `-offset`, `-seek`/`-skip`, `-len`, `-name`); then the NEXT
//!   argument is the value (`--cols=5 f` reads `f` as the column count).
//!   Numbers go through `strtol(.., 0)`: `0x` hex and leading-zero octal
//!   work, garbage reads as 0. The scan stops at the first non-option (`-`
//!   included) or after `--`; an unknown option or more than two operands is
//!   the usage text on stderr with rc 1, `-v` prints the version line.
//! * `-b` bits, `-e` little-endian, `-p` plain and `-i` include exclude each
//!   other except `-b -i` ("only one of -b, -e, -u, -p, -i can be used").
//!   `-c 0` or a non-number selects the mode default (16; `-b` 6, `-i` 12,
//!   `-p` 30, and `-p -c 0` is one unbroken line); more than 256 columns is
//!   "invalid number of columns (max. 256)." for the dump modes. `-g 0` or a
//!   group wider than the line makes one group per line, and the last group
//!   of a short line is padded like every other; `-e` groups must be a power
//!   of two.
//! * `-s [+][-]N` seeks the input (absolute, `+` relative, `-` from the
//!   end) and the displayed address starts at the seek position; `-o` adds
//!   to it with unsigned 64-bit wrap (`-o -1` shows ffffffffffffffff), `-d`
//!   shows it in decimal. Addresses stay lower-case under `-u`, which only
//!   upper-cases the data (and the `0X` prefix of `-i`).
//! * `-a` replaces runs of all-zero lines with `*` by xxd's own rule, `-E`
//!   maps the text column through EBCDIC, `-C` capitalizes `-i` names, `-n`
//!   names the array, `-t` appends a terminating 0x00 to `-i` output and
//!   `-R always` colors the dump.
//! * Reverse (`-r`, also with `-p` or `-b`) decodes the way huntype() does:
//!   addresses position the output, gaps read back as zeros, `-s` is added
//!   to every address, and an output-file operand is patched in place, not
//!   truncated. A second operand is the output file in every mode.
//! * Exit statuses: usage 1, input open/read failure 2 (`xxd: NAME:
//!   strerror`), output open/write failure 3, "Sorry, cannot seek." 4,
//!   "Sorry, cannot seek backwards." 5, a type that cannot be reverted 255.
//!
//! Documented deviations: `-R auto` never colors, because the library's
//! stdout is an injected stream with no terminal identity. stdin and stdout
//! are modeled as seekable files (the bridge hands stdin over as one buffer
//! and collects stdout as one), so `-s` past the end of stdin is an empty
//! dump and out-of-order `-r` addresses patch earlier output bytes — what
//! xxd does with redirected files — instead of the pipe-only "cannot seek"
//! failures.

use std::ffi::OsString;
use std::io::{ErrorKind, Seek, SeekFrom, Write};

use winux_core::path::SynthesizedDevice;
use winux_core::{i18n, tr, CmdResult, Ctx, Io};

/// xxd.c `COLS`: the widest dump line.
const COLS: i64 = 256;

const HEX_NORMAL: u32 = 0x00;
const HEX_POSTSCRIPT: u32 = 0x01;
const HEX_CINCLUDE: u32 = 0x02;
const HEX_BITS: u32 = 0x04;
const HEX_LITTLEENDIAN: u32 = 0x08;

/// xxd.c `LLEN_NO_COLOR`: the line buffer of the dump modes.
const LLEN_NO_COLOR: usize = 39 + 2 + 9 * 256 + 2 + 256 + 2;

const COLOR_RED: u8 = b'1';
const COLOR_GREEN: u8 = b'2';
const COLOR_YELLOW: u8 = b'3';
const COLOR_BLUE: u8 = b'4';
const COLOR_WHITE: u8 = b'7';

const VERSION: &str = "xxd 2026-06-16 by Juergen Weigert et al.";

/// exit_with_usage() of the TRY_SEEK build, program name `xxd`.
const USAGE: &str = concat!(
    "Usage:\n",
    "       xxd [options] [infile [outfile]]\n",
    "    or\n",
    "       xxd -r [-s [-]offset] [-c cols] [-ps] [infile [outfile]]\n",
    "Options:\n",
    "    -a          toggle autoskip: A single '*' replaces nul-lines. Default off.\n",
    "    -b          binary digit dump (incompatible with -ps). Default hex.\n",
    "    -C          capitalize variable names in C include file style (-i).\n",
    "    -c cols     format <cols> octets per line. Default 16 (-i: 12, -ps: 30).\n",
    "    -E          show characters in EBCDIC. Default ASCII.\n",
    "    -e          little-endian dump (incompatible with -ps,-i,-r).\n",
    "    -g bytes    number of octets per group in normal output. Default 2 (-e: 4).\n",
    "    -h          print this summary.\n",
    "    -i          output in C include file style.\n",
    "    -t          append terminating zero to C include output (-i).\n",
    "    -l len      stop after <len> octets.\n",
    "    -n name     set the variable name used in C include output (-i).\n",
    "    -o off      add <off> to the displayed file position.\n",
    "    -ps         output in postscript plain hexdump style.\n",
    "    -r          reverse operation: convert (or patch) hexdump into binary.\n",
    "    -r -s off   revert with <off> added to file positions found in hexdump.\n",
    "    -d          show offset in decimal instead of hex.\n",
    "    -s [+][-]seek  start at <seek> bytes abs. (or +: rel.) infile offset.\n",
    "    -u          use upper case hex letters.\n",
    "    -R when     colorize the output; <when> can be 'always', 'auto' or 'never'. \
     Default: 'auto'.\n",
    "    -v          show version: \"xxd 2026-06-16 by Juergen Weigert et al.\".\n",
);

/// xxd.c `etoa64`: EBCDIC to ASCII for the bytes 64..=255.
const ETOA64: [u8; 192] = [
    0o040, 0o240, 0o241, 0o242, 0o243, 0o244, 0o245, 0o246, //
    0o247, 0o250, 0o325, 0o056, 0o074, 0o050, 0o053, 0o174, //
    0o046, 0o251, 0o252, 0o253, 0o254, 0o255, 0o256, 0o257, //
    0o260, 0o261, 0o041, 0o044, 0o052, 0o051, 0o073, 0o176, //
    0o055, 0o057, 0o262, 0o263, 0o264, 0o265, 0o266, 0o267, //
    0o270, 0o271, 0o313, 0o054, 0o045, 0o137, 0o076, 0o077, //
    0o272, 0o273, 0o274, 0o275, 0o276, 0o277, 0o300, 0o301, //
    0o302, 0o140, 0o072, 0o043, 0o100, 0o047, 0o075, 0o042, //
    0o303, 0o141, 0o142, 0o143, 0o144, 0o145, 0o146, 0o147, //
    0o150, 0o151, 0o304, 0o305, 0o306, 0o307, 0o310, 0o311, //
    0o312, 0o152, 0o153, 0o154, 0o155, 0o156, 0o157, 0o160, //
    0o161, 0o162, 0o136, 0o314, 0o315, 0o316, 0o317, 0o320, //
    0o321, 0o345, 0o163, 0o164, 0o165, 0o166, 0o167, 0o170, //
    0o171, 0o172, 0o322, 0o323, 0o324, 0o133, 0o326, 0o327, //
    0o330, 0o331, 0o332, 0o333, 0o334, 0o335, 0o336, 0o337, //
    0o340, 0o341, 0o342, 0o343, 0o344, 0o135, 0o346, 0o347, //
    0o173, 0o101, 0o102, 0o103, 0o104, 0o105, 0o106, 0o107, //
    0o110, 0o111, 0o350, 0o351, 0o352, 0o353, 0o354, 0o355, //
    0o175, 0o112, 0o113, 0o114, 0o115, 0o116, 0o117, 0o120, //
    0o121, 0o122, 0o356, 0o357, 0o360, 0o361, 0o362, 0o363, //
    0o134, 0o237, 0o123, 0o124, 0o125, 0o126, 0o127, 0o130, //
    0o131, 0o132, 0o364, 0o365, 0o366, 0o367, 0o370, 0o371, //
    0o060, 0o061, 0o062, 0o063, 0o064, 0o065, 0o066, 0o067, //
    0o070, 0o071, 0o372, 0o373, 0o374, 0o375, 0o376, 0o377, //
];

/// Everything xxd.c's option loop sets, with its C defaults.
struct Opts {
    autoskip: bool,
    hextype: u32,
    upper: bool,
    capitalize: bool,
    decimal_offset: bool,
    revert: bool,
    ebcdic: bool,
    termination: bool,
    cols: i64,
    colsgiven: bool,
    octspergrp: i64,
    length: i64,
    seekoff: i64,
    relseek: bool,
    negseek: bool,
    displayoff: u64,
    varname: Option<Vec<u8>>,
    color: bool,
    color_forced: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            autoskip: false,
            hextype: HEX_NORMAL,
            upper: false,
            capitalize: false,
            decimal_offset: false,
            revert: false,
            ebcdic: false,
            termination: false,
            cols: 0,
            colsgiven: false,
            octspergrp: -1,
            length: -1,
            seekoff: 0,
            relseek: true,
            negseek: false,
            displayoff: 0,
            varname: None,
            color: false,
            color_forced: false,
        }
    }
}

/// Result of the option scan.
enum Scan {
    Run(Opts, Vec<OsString>),
    Usage,
    Version,
}

/// glibc `strtol`/`strtoul` digit scan with base 0: leading `isspace`, an
/// optional sign, `0x`/`0X` hex or leading-zero octal, then the longest run
/// of valid digits. Returns (negative, magnitude, overflowed).
fn c_strto_parts(s: &[u8]) -> (bool, u64, bool) {
    let mut i = 0usize;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut base = 10u64;
    if i < s.len() && s[i] == b'0' {
        if i + 1 < s.len() && (s[i + 1] == b'x' || s[i + 1] == b'X') {
            if i + 2 < s.len() && s[i + 2].is_ascii_hexdigit() {
                base = 16;
                i += 2;
            } else {
                // "0x" without a hex digit converts the "0" alone.
                return (neg, 0, false);
            }
        } else {
            base = 8;
        }
    }
    let mut value = 0u64;
    let mut overflow = false;
    while i < s.len() {
        let digit = match s[i] {
            b'0'..=b'9' => u64::from(s[i] - b'0'),
            b'a'..=b'z' => u64::from(s[i] - b'a') + 10,
            b'A'..=b'Z' => u64::from(s[i] - b'A') + 10,
            _ => break,
        };
        if digit >= base {
            break;
        }
        match value.checked_mul(base).and_then(|v| v.checked_add(digit)) {
            Some(v) => value = v,
            None => overflow = true,
        }
        i += 1;
    }
    (neg, value, overflow)
}

/// `strtol(s, NULL, 0)` on LP64: saturates at LONG_MIN/LONG_MAX.
fn c_strtol(s: &[u8]) -> i64 {
    let (neg, mag, overflow) = c_strto_parts(s);
    if neg {
        if overflow || mag > i64::MAX as u64 + 1 {
            i64::MIN
        } else {
            (mag as i64).wrapping_neg()
        }
    } else if overflow || mag > i64::MAX as u64 {
        i64::MAX
    } else {
        mag as i64
    }
}

/// `(int)strtol(s, NULL, 0)`: the long truncated to int the way gcc does.
fn c_int(s: &[u8]) -> i64 {
    i64::from(c_strtol(s) as i32)
}

/// `strtoul(s, NULL, 0)`: a minus sign negates in unsigned arithmetic,
/// overflow saturates at ULONG_MAX.
fn c_strtoul(s: &[u8]) -> u64 {
    let (neg, mag, overflow) = c_strto_parts(s);
    if overflow {
        u64::MAX
    } else if neg {
        mag.wrapping_neg()
    } else {
        mag
    }
}

/// xxd.c's option loop. `STRNCMP(pp, "-x", 2)` is "pp starts with -x".
fn scan_args(args: &[OsString]) -> Scan {
    let bytes: Vec<Vec<u8>> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned().into_bytes())
        .collect();
    let mut o = Opts::default();
    let mut i = 0usize;
    while i < bytes.len() {
        let arg = bytes[i].as_slice();
        // pp = argv[1] + (!STRNCMP(argv[1], "--", 2) && argv[1][2])
        let pp: &[u8] = if arg.len() > 2 && arg.starts_with(b"--") {
            &arg[1..]
        } else {
            arg
        };
        let is = |c: u8| pp.len() >= 2 && pp[0] == b'-' && pp[1] == c;
        let rest: &[u8] = if pp.len() > 2 { &pp[2..] } else { &[] };
        // A value option's value: attached unless the attached text spells
        // the long name, otherwise the next argument (missing -> usage).
        macro_rules! value {
            ($($long:expr),+) => {{
                if !rest.is_empty() $(&& !rest.starts_with($long))+ {
                    rest.to_vec()
                } else {
                    match bytes.get(i + 1) {
                        Some(v) => {
                            i += 1;
                            v.clone()
                        }
                        None => return Scan::Usage,
                    }
                }
            }};
        }
        if is(b'a') {
            o.autoskip = !o.autoskip;
        } else if is(b'b') {
            o.hextype |= HEX_BITS;
        } else if is(b'e') {
            o.hextype |= HEX_LITTLEENDIAN;
        } else if is(b'u') {
            o.upper = true;
        } else if is(b'p') {
            o.hextype |= HEX_POSTSCRIPT;
        } else if is(b'i') {
            o.hextype |= HEX_CINCLUDE;
        } else if is(b'C') {
            o.capitalize = true;
        } else if is(b'd') {
            o.decimal_offset = true;
        } else if is(b'r') {
            o.revert = true;
        } else if is(b'E') {
            o.ebcdic = true;
        } else if is(b't') {
            o.termination = true;
        } else if is(b'v') {
            return Scan::Version;
        } else if is(b'c') {
            if rest.starts_with(b"apitalize") {
                o.capitalize = true;
            } else {
                let v = value!(b"ols");
                o.colsgiven = true;
                o.cols = c_int(&v);
            }
        } else if is(b'g') {
            let v = value!(b"roup");
            o.octspergrp = c_int(&v);
        } else if is(b'o') {
            if !rest.is_empty() && !rest.starts_with(b"ffset") {
                o.displayoff = c_strtoul(rest);
            } else {
                let Some(v) = bytes.get(i + 1) else {
                    return Scan::Usage;
                };
                i += 1;
                let mut k = 0usize;
                if v.first() == Some(&b'+') {
                    k += 1;
                }
                let neg = v.get(k) == Some(&b'-');
                if neg {
                    k += 1;
                }
                let x = c_strtoul(&v[k..]);
                o.displayoff = if neg {
                    u64::MAX.wrapping_sub(x).wrapping_add(1)
                } else {
                    x
                };
            }
        } else if is(b's') {
            o.relseek = false;
            o.negseek = false;
            let v = value!(b"kip", b"eek");
            let mut k = 0usize;
            if v.first() == Some(&b'+') {
                o.relseek = true;
                k += 1;
            }
            if v.get(k) == Some(&b'-') {
                o.negseek = true;
                k += 1;
            }
            o.seekoff = c_strtol(&v[k..]);
        } else if is(b'l') {
            let v = value!(b"en");
            o.length = c_strtol(&v);
        } else if is(b'n') {
            let v = value!(b"ame");
            o.varname = Some(v);
        } else if is(b'R') {
            let when: Vec<u8> = if rest.is_empty() {
                i += 1;
                match bytes.get(i) {
                    Some(v) => v.clone(),
                    None => return Scan::Usage,
                }
            } else {
                rest.to_vec()
            };
            if when.starts_with(b"always") {
                o.color = true;
                o.color_forced = true;
            } else if when.starts_with(b"never") || when.starts_with(b"auto") {
                // enable_color(): the injected stdout is never a terminal.
                o.color = false;
            } else {
                return Scan::Usage;
            }
        } else if arg == b"--" {
            i += 1;
            break;
        } else if pp.len() >= 2 && pp[0] == b'-' {
            return Scan::Usage;
        } else {
            break;
        }
        i += 1;
    }
    Scan::Run(o, args[i.min(args.len())..].to_vec())
}

/// The input bytes, plus the error the read after the last byte reports
/// instead of EOF (a directory opens on Linux and its first read is EISDIR).
struct Input {
    data: Vec<u8>,
    read_error: Option<String>,
}

/// The byte source of the dump modes: the input from the seek position on.
struct Bytes<'a> {
    input: &'a Input,
    pos: usize,
}

impl Bytes<'_> {
    fn next(&mut self) -> Result<Option<u8>, String> {
        if let Some(&b) = self.input.data.get(self.pos) {
            self.pos += 1;
            return Ok(Some(b));
        }
        match &self.input.read_error {
            Some(e) => Err(e.clone()),
            None => Ok(None),
        }
    }
}

/// The output of `-r`: an fseek-able stream. `seek_to` answers whether
/// fseek succeeded; `put` is putc.
trait RevertOut {
    fn seek_to(&mut self, pos: u64) -> bool;
    fn put(&mut self, byte: u8) -> std::io::Result<()>;
}

/// stdout as a seekable file: the bytes and the write position (a write
/// past the end zero-fills the hole, like a seek past EOF on a file).
struct MemFile {
    data: Vec<u8>,
    pos: usize,
}

impl RevertOut for MemFile {
    fn seek_to(&mut self, pos: u64) -> bool {
        match usize::try_from(pos) {
            Ok(pos) => {
                self.pos = pos;
                true
            }
            Err(_) => false,
        }
    }

    fn put(&mut self, byte: u8) -> std::io::Result<()> {
        if self.pos < self.data.len() {
            self.data[self.pos] = byte;
        } else {
            let grow = self.pos - self.data.len() + 1;
            self.data
                .try_reserve_exact(grow)
                .map_err(|_| std::io::Error::from(ErrorKind::OutOfMemory))?;
            self.data.resize(self.pos, 0);
            self.data.push(byte);
        }
        self.pos += 1;
        Ok(())
    }
}

/// An output-file operand: patched in place through real seeks.
struct FileOut(std::io::BufWriter<std::fs::File>);

impl RevertOut for FileOut {
    fn seek_to(&mut self, pos: u64) -> bool {
        self.0.seek(SeekFrom::Start(pos)).is_ok()
    }

    fn put(&mut self, byte: u8) -> std::io::Result<()> {
        self.0.write_all(&[byte])
    }
}

/// The synthesized write devices: /dev/zero and /dev/random discard,
/// /dev/full fails every write with ENOSPC.
struct DeviceOut {
    full: bool,
}

impl RevertOut for DeviceOut {
    fn seek_to(&mut self, _pos: u64) -> bool {
        true
    }

    fn put(&mut self, _byte: u8) -> std::io::Result<()> {
        if self.full {
            Err(ErrorKind::StorageFull.into())
        } else {
            Ok(())
        }
    }
}

impl Write for DeviceOut {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.full && !buf.is_empty() {
            Err(ErrorKind::StorageFull.into())
        } else {
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// huntype() failures: "Sorry, cannot seek backwards." (rc 5) or a putc
/// error (rc 3).
enum HuntError {
    Backwards,
    Write(std::io::Error),
}

fn hex_digit(c: i32) -> i32 {
    match c {
        0x30..=0x39 => c - 0x30,
        0x61..=0x66 => c - 0x61 + 10,
        0x41..=0x46 => c - 0x41 + 10,
        _ => -1,
    }
}

fn bin_digit(c: i32) -> i32 {
    match c {
        0x30 | 0x31 => c - 0x30,
        _ => -1,
    }
}

/// huntype(): decode a hexdump (`-r`), a plain dump (`-r -p`) or a bit
/// dump (`-r -b`) into `out`, `cols` bytes per line at most.
fn huntype(
    input: &[u8],
    out: &mut dyn RevertOut,
    cols: i64,
    hextype: u32,
    base_off: i64,
) -> Result<(), HuntError> {
    const EOF: i32 = -1;
    let mut ign_garb = true;
    let (mut n1, mut n2, mut n3) = (-1i32, 0i32, 0i32);
    let mut p = cols;
    let mut b: u32 = 0;
    let mut bcnt = 0;
    let mut have_off: i64 = 0;
    let mut want_off: i64 = 0;
    let mut idx = 0usize;
    let next = |idx: &mut usize| -> i32 {
        match input.get(*idx) {
            Some(&c) => {
                *idx += 1;
                i32::from(c)
            }
            None => EOF,
        }
    };
    loop {
        let mut c = next(&mut idx);
        if c == EOF {
            break;
        }
        if c == 0x0d {
            continue; // Doze style input file?
        }
        // Multiple spaces are allowed in the PostScript form only.
        if hextype == HEX_POSTSCRIPT && (c == 0x20 || c == 0x0a || c == 0x09) {
            continue;
        }
        if hextype == HEX_NORMAL || hextype == HEX_POSTSCRIPT {
            n3 = n2;
            n2 = n1;
            n1 = hex_digit(c);
            if n1 == -1 && ign_garb {
                continue;
            }
        } else {
            n1 = hex_digit(c);
            if n1 == -1 && ign_garb {
                continue;
            }
            let bt = bin_digit(c);
            if bt != -1 {
                b = (b << 1) | bt as u32;
                bcnt += 1;
            }
        }
        ign_garb = false;

        if hextype != HEX_POSTSCRIPT && p >= cols {
            if n1 < 0 {
                p = 0;
                if hextype == HEX_BITS {
                    bcnt = 0;
                }
                continue;
            }
            want_off = (((want_off as u64) << 4) | n1 as u64) as i64;
            continue;
        }

        let target = base_off.wrapping_add(want_off);
        if target != have_off {
            // fseek(fpo, target - have_off, SEEK_CUR)
            if target >= 0 && out.seek_to(target as u64) {
                have_off = target;
            }
            if target < have_off {
                return Err(HuntError::Backwards);
            }
            while have_off < target {
                out.put(0).map_err(HuntError::Write)?;
                have_off += 1;
            }
        }

        if hextype == HEX_NORMAL || hextype == HEX_POSTSCRIPT {
            if n2 >= 0 && n1 >= 0 {
                out.put(((n2 << 4) | n1) as u8).map_err(HuntError::Write)?;
                have_off += 1;
                want_off = want_off.wrapping_add(1);
                n1 = -1;
                if hextype == HEX_NORMAL {
                    p += 1;
                    if p >= cols {
                        // skip the rest of the line as garbage
                        while c != 0x0a && c != EOF {
                            c = next(&mut idx);
                        }
                    }
                }
            } else if n1 < 0 && n2 < 0 && n3 < 0 {
                // already stumbled into garbage, skip line, wait and see
                while c != 0x0a && c != EOF {
                    c = next(&mut idx);
                }
            }
        } else if bcnt == 8 {
            out.put(b as u8).map_err(HuntError::Write)?;
            have_off += 1;
            want_off = want_off.wrapping_add(1);
            b = 0;
            bcnt = 0;
            p += 1;
            if p >= cols {
                while c != 0x0a && c != EOF {
                    c = next(&mut idx);
                }
            }
        }

        if c == 0x0a {
            if hextype == HEX_NORMAL || hextype == HEX_BITS {
                want_off = 0;
            }
            p = cols;
            ign_garb = true;
        }
    }
    Ok(())
}

fn get_color_char(e: u8, ebcdic: bool) -> u8 {
    if ebcdic {
        let e = u32::from(e);
        if (75..=80).contains(&e)
            || (90..=97).contains(&e)
            || (107..=111).contains(&e)
            || (121..=127).contains(&e)
            || (129..=137).contains(&e)
            || (145..=154).contains(&e)
            || (162..=169).contains(&e)
            || (192..=201).contains(&e)
            || (208..=217).contains(&e)
            || (226..=233).contains(&e)
            || (240..=249).contains(&e)
            || e == 189
            || e == 64
            || e == 173
            || e == 224
        {
            COLOR_GREEN
        } else if e == 37 || e == 13 || e == 5 {
            COLOR_YELLOW
        } else if e == 0 {
            COLOR_WHITE
        } else if e == 255 {
            COLOR_BLUE
        } else {
            COLOR_RED
        }
    } else if (32..127).contains(&e) {
        COLOR_GREEN
    } else if e == 9 || e == 10 || e == 13 {
        COLOR_YELLOW
    } else if e == 0 {
        COLOR_WHITE
    } else if e == 255 {
        COLOR_BLUE
    } else {
        COLOR_RED
    }
}

/// print_colored_line(): `colors[i]` is the color of `line[i]` (0 = none);
/// `colors[line.len()]` stands for the C string's terminator slot.
fn print_colored_line(
    out: &mut dyn Write,
    line: &[u8],
    colors: Option<&[u8]>,
) -> std::io::Result<()> {
    let Some(colors) = colors else {
        return out.write_all(line);
    };
    let color_at = |i: usize| colors.get(i).copied().unwrap_or(0);
    let prologue = |s: &mut Vec<u8>, color: u8| {
        s.extend_from_slice(b"\x1b[1;3");
        s.push(color);
        s.push(b'm');
    };
    let mut s = Vec::with_capacity(line.len() * 2);
    if color_at(0) != 0 {
        prologue(&mut s, color_at(0));
    }
    if let Some(&first) = line.first() {
        s.push(first);
    }
    let mut i = 1usize;
    while i < line.len() {
        if color_at(i) != color_at(i - 1) {
            if color_at(i - 1) != 0 {
                s.extend_from_slice(b"\x1b[0m");
            }
            if color_at(i) != 0 {
                prologue(&mut s, color_at(i));
            }
        }
        s.push(line[i]);
        i += 1;
    }
    if color_at(i) != 0 {
        s.extend_from_slice(b"\x1b[0m");
    }
    out.write_all(&s)
}

/// xxdline()'s static state: the saved zero line and the zero-line count.
struct LineSink {
    zero_seen: i32,
    z: Vec<u8>,
    z_colors: Vec<u8>,
}

impl LineSink {
    /// xxdline(): `nz` 0 marks an all-zero line under `-a`, a negative `nz`
    /// flushes the suppressed tail at the end of input.
    fn line(
        &mut self,
        out: &mut dyn Write,
        l: &[u8],
        colors: Option<&[u8]>,
        nz: i64,
    ) -> std::io::Result<()> {
        if nz == 0 && self.zero_seen == 1 {
            self.z = l.to_vec();
            if let Some(colors) = colors {
                let n = l.len().min(colors.len());
                self.z_colors[..n].copy_from_slice(&colors[..n]);
            }
        }
        let enter = if nz != 0 {
            true
        } else {
            let was = self.zero_seen;
            self.zero_seen += 1;
            was == 0
        };
        if enter {
            if nz != 0 {
                if nz < 0 {
                    self.zero_seen -= 1;
                }
                if self.zero_seen == 2 {
                    print_colored_line(out, &self.z, Some(&self.z_colors))?;
                }
                if self.zero_seen > 2 {
                    out.write_all(b"*\n")?;
                }
            }
            if nz >= 0 || self.zero_seen > 0 {
                print_colored_line(out, l, colors)?;
            }
            if nz != 0 {
                self.zero_seen = 0;
            }
        }
        if self.zero_seen >= 0x7f {
            self.zero_seen = 4;
        }
        Ok(())
    }
}

/// The C-identifier spelling `-i` gives a variable name.
fn c_name(name: &[u8], capitalize: bool) -> Vec<u8> {
    name.iter()
        .map(|&c| match c {
            c if c.is_ascii_alphanumeric() && capitalize => c.to_ascii_uppercase(),
            c if c.is_ascii_alphanumeric() => c,
            _ => b'_',
        })
        .collect()
}

/// How a dump ended: normally, or at a read error (rc 2).
enum DumpEnd {
    Done,
    ReadError(String),
}

fn dump_include(
    o: &Opts,
    src: &mut Bytes<'_>,
    varname: Option<&[u8]>,
    out: &mut dyn Write,
) -> std::io::Result<DumpEnd> {
    let digit_prefix = |name: &[u8]| -> &'static [u8] {
        if name.first().is_some_and(u8::is_ascii_digit) {
            b"__"
        } else {
            b""
        }
    };
    if let Some(name) = varname {
        out.write_all(b"unsigned char ")?;
        out.write_all(digit_prefix(name))?;
        out.write_all(&c_name(name, o.capitalize))?;
        out.write_all(b"[] = {\n")?;
    }
    let mut p: i64 = 0;
    let mut terminated = false;
    while o.length < 0 || p < o.length {
        let c = match src.next() {
            Ok(Some(c)) => c,
            Ok(None) if o.termination => {
                terminated = true;
                0
            }
            Ok(None) => break,
            Err(e) => return Ok(DumpEnd::ReadError(e)),
        };
        let sep: &[u8] = if p % o.cols != 0 {
            b", "
        } else if p == 0 {
            b"  "
        } else {
            b",\n  "
        };
        out.write_all(sep)?;
        if o.hextype & HEX_BITS != 0 {
            out.write_all(b"0b")?;
            for bit in (0..8).rev() {
                out.write_all(if c & (1 << bit) != 0 { b"1" } else { b"0" })?;
            }
        } else if o.upper {
            write!(out, "0X{c:02X}")?;
        } else {
            write!(out, "0x{c:02x}")?;
        }
        p += 1;
        if terminated {
            p -= 1;
            break;
        }
    }
    if p != 0 {
        out.write_all(b"\n")?;
    }
    if let Some(name) = varname {
        out.write_all(b"};\nunsigned int ")?;
        out.write_all(digit_prefix(name))?;
        out.write_all(&c_name(name, o.capitalize))?;
        let len = if o.capitalize { "LEN" } else { "len" };
        writeln!(out, "_{len} = {};", p as i32)?;
    }
    Ok(DumpEnd::Done)
}

fn dump_plain(o: &Opts, src: &mut Bytes<'_>, out: &mut dyn Write) -> std::io::Result<DumpEnd> {
    let hexx: &[u8; 16] = if o.upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let cols = o.cols;
    let mut p = cols;
    let mut n: i64 = 0;
    let mut line = Vec::new();
    while o.length < 0 || n < o.length {
        let e = match src.next() {
            Ok(Some(e)) => e,
            Ok(None) => break,
            Err(err) => {
                out.write_all(&line)?;
                return Ok(DumpEnd::ReadError(err));
            }
        };
        line.push(hexx[usize::from(e >> 4)]);
        line.push(hexx[usize::from(e & 0xf)]);
        n += 1;
        if cols > 0 {
            p -= 1;
            if p == 0 {
                line.push(b'\n');
                out.write_all(&line)?;
                line.clear();
                p = cols;
            }
        }
    }
    out.write_all(&line)?;
    if cols == 0 || p < cols {
        out.write_all(b"\n")?;
    }
    Ok(DumpEnd::Done)
}

/// The normal, `-b` and `-e` dump: xxd.c's main output loop on a line
/// buffer of LLEN_NO_COLOR blanks, with its exact column arithmetic.
fn dump_lines(
    o: &Opts,
    src: &mut Bytes<'_>,
    seekoff: i64,
    out: &mut dyn Write,
) -> std::io::Result<DumpEnd> {
    let hexx: &[u8; 16] = if o.upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let hextype = o.hextype;
    let cols = o.cols;
    let opg = o.octspergrp;
    let grplen: i64 = if hextype != HEX_BITS {
        opg + opg + 1
    } else {
        8 * opg + 1
    };
    let mut l = vec![b' '; LLEN_NO_COLOR + 64];
    let mut colors = vec![0u8; LLEN_NO_COLOR + 64];
    let mut sink = LineSink {
        zero_seen: 0,
        z: Vec::new(),
        z_colors: vec![0u8; LLEN_NO_COLOR + 64],
    };
    let (mut p, mut n, mut nonzero) = (0i64, 0i64, 0i64);
    let mut c: usize = 0;
    let mut addrlen: usize = 9;
    let mut cur_color = 0u8;
    while o.length < 0 || n < o.length {
        let e = match src.next() {
            Ok(Some(e)) => e,
            Ok(None) => break,
            // getc_or_die(): the pending line is never printed.
            Err(err) => return Ok(DumpEnd::ReadError(err)),
        };
        if p == 0 {
            let addr = (n.wrapping_add(seekoff) as u64).wrapping_add(o.displayoff);
            let text = if o.decimal_offset {
                format!("{addr:08}:")
            } else {
                format!("{addr:08x}:")
            };
            addrlen = text.len();
            l[..addrlen].copy_from_slice(text.as_bytes());
            l[addrlen..LLEN_NO_COLOR].fill(b' ');
        }
        let x = if hextype == HEX_LITTLEENDIAN {
            p ^ (opg - 1)
        } else {
            p
        };
        c = (addrlen as i64 + 1 + (grplen * x) / opg) as usize;
        if hextype == HEX_NORMAL || hextype == HEX_LITTLEENDIAN {
            if o.color {
                cur_color = get_color_char(e, o.ebcdic);
                colors[c] = cur_color;
                colors[c + 1] = cur_color;
            }
            l[c] = hexx[usize::from(e >> 4)];
            c += 1;
            l[c] = hexx[usize::from(e & 0xf)];
        } else {
            if o.color {
                cur_color = get_color_char(e, o.ebcdic);
            }
            for bit in (0..8).rev() {
                if o.color {
                    colors[c] = cur_color;
                }
                l[c] = if e & (1 << bit) != 0 { b'1' } else { b'0' };
                c += 1;
            }
        }
        if e != 0 {
            nonzero += 1;
        }
        let mut col: i64 = if hextype == HEX_LITTLEENDIAN {
            // last group will be fully used, round up
            grplen * ((cols + opg - 1) / opg)
        } else {
            (grplen * cols - 1) / opg
        };
        let shown = match (o.ebcdic, e) {
            (true, 0..=63) => b'.',
            (true, _) => ETOA64[usize::from(e - 64)],
            (false, _) => e,
        };
        if hextype == HEX_LITTLEENDIAN {
            col -= 1;
        }
        col += addrlen as i64 + 3 + p;
        c = col as usize;
        if o.color {
            colors[c] = cur_color;
        }
        l[c] = if (32..127).contains(&shown) {
            shown
        } else {
            b'.'
        };
        c += 1;
        n += 1;
        p += 1;
        if p == cols {
            l[c] = b'\n';
            c += 1;
            let nz = if o.autoskip { nonzero } else { 1 };
            sink.line(out, &l[..c], o.color.then_some(&colors[..]), nz)?;
            colors[..c].fill(0);
            nonzero = 0;
            p = 0;
        }
    }
    if p != 0 {
        l[c] = b'\n';
        c += 1;
        let line_len = c;
        if o.color {
            let addr = addrlen as i64;
            let mut x = p;
            if hextype == HEX_LITTLEENDIAN {
                let mut fill = opg - (p % opg);
                if fill == opg {
                    fill = 0;
                }
                // red blanks for the missing bytes of the last group
                let first = (addr + 1 + (grplen * (x - (opg - fill))) / opg) as usize;
                let span = first..first + fill as usize;
                colors[span.clone()].fill(COLOR_RED);
                l[span].fill(b' ');
                x += fill;
                p += fill;
            }
            if hextype != HEX_BITS {
                let first =
                    (addr + 1 + (grplen * x) / opg + (cols - p) + (cols - p) / opg) as usize;
                let span = first..first + (cols - p).max(0) as usize;
                colors[span.clone()].fill(COLOR_RED);
                l[span].fill(b' ');
            }
            sink.line(out, &l[..line_len], Some(&colors[..]), 1)?;
        } else {
            sink.line(out, &l[..line_len], None, 1)?;
        }
    } else if o.autoskip {
        // last chance to flush out suppressed lines
        sink.line(out, &l[..c], o.color.then_some(&colors[..]), -1)?;
    }
    Ok(DumpEnd::Done)
}

/// strerror text for a write failure on the output (rc 3).
fn write_reason(e: &std::io::Error) -> &'static str {
    match e.kind() {
        ErrorKind::StorageFull => "No space left on device",
        ErrorKind::OutOfMemory => "Cannot allocate memory",
        _ => crate::fsutil::reason(e),
    }
}

/// Read the input operand (None = stdin). Err is the rc-2 report.
fn load_input(ctx: &Ctx, io: &mut Io, name: Option<&str>, revert: bool) -> Result<Input, String> {
    let Some(name) = name else {
        let mut data = Vec::new();
        return match io.stdin.read_to_end(&mut data) {
            Ok(_) => Ok(Input {
                data,
                read_error: None,
            }),
            Err(e) => Err(crate::fsutil::reason(&e).to_string()),
        };
    };
    if crate::fsutil::failed_open_is_directory(ctx, name) {
        // fopen succeeds on a Linux directory and the first read fails with
        // EISDIR; huntype's plain getc() just sees EOF.
        return Ok(Input {
            data: Vec::new(),
            read_error: (!revert).then(|| "Is a directory".to_string()),
        });
    }
    match crate::fsutil::read_operand_all(ctx, name) {
        Ok(data) => Ok(Input {
            data,
            read_error: None,
        }),
        Err(e) => Err(format!(
            "{name}: {}",
            crate::fsutil::gnu_open_reason(ctx, name, &e, false)
        )),
    }
}

/// The input operand after the WINUX_SHELL_GLOB=native expansion the 1.x
/// body applied (the first match is the input).
fn input_operand(ctx: &Ctx, operand: &OsString) -> String {
    let text = operand.to_string_lossy().into_owned();
    let native_glob = winux_core::win32_env_get(ctx.env, "WINUX_SHELL_GLOB")
        .map(|v| v.to_string_lossy() == "native")
        .unwrap_or(false);
    if native_glob && crate::glob::contains_wildcard(&text) {
        if let Some(first) =
            crate::glob::glob_expand_in(ctx, &text).and_then(|m| m.into_iter().next())
        {
            return first;
        }
    }
    text
}

/// The output operand, opened before any conversion: `-r` patches a file
/// (no truncation), the dump modes truncate it.
enum OutTarget {
    Stdout,
    File(std::fs::File),
    Device(DeviceOut),
}

fn open_output(ctx: &Ctx, name: &str, revert: bool) -> std::io::Result<OutTarget> {
    match winux_core::path::synthesized_device(name) {
        Some(SynthesizedDevice::Full) => Ok(OutTarget::Device(DeviceOut { full: true })),
        Some(_) => Ok(OutTarget::Device(DeviceOut { full: false })),
        None => std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(!revert)
            .open(crate::fsutil::resolve(ctx, name))
            .map(OutTarget::File),
    }
}

fn usage(ctx: &Ctx, io: &mut Io) -> CmdResult {
    write!(io.stderr, "{}", i18n::text(ctx, "command.xxd.usage", USAGE))?;
    Ok(1)
}

/// `xxd: MESSAGE` on stderr with `status`.
fn fail(io: &mut Io, msg: &str, status: u32) -> CmdResult {
    writeln!(io.stderr, "xxd: {msg}")?;
    Ok(status)
}

pub fn xxd_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let (mut o, operands) = match scan_args(args) {
        Scan::Run(o, rest) => (o, rest),
        Scan::Usage => return usage(ctx, io),
        Scan::Version => {
            writeln!(io.stderr, "{VERSION}")?;
            return Ok(0);
        }
    };

    if o.hextype != (HEX_CINCLUDE | HEX_BITS) && o.hextype & o.hextype.wrapping_sub(1) != 0 {
        let msg = tr!(
            ctx,
            "command.xxd.error.only_one_dump_type",
            "only one of -b, -e, -u, -p, -i can be used"
        );
        return fail(io, &msg, 1);
    }
    if !o.colsgiven || (o.cols == 0 && o.hextype != HEX_POSTSCRIPT) {
        o.cols = match o.hextype {
            HEX_POSTSCRIPT => 30,
            HEX_CINCLUDE => 12,
            h if h & HEX_BITS != 0 => 6,
            _ => 16,
        };
    }
    if o.octspergrp < 0 {
        o.octspergrp = match o.hextype {
            h if h & HEX_BITS != 0 => 1,
            HEX_NORMAL => 2,
            HEX_LITTLEENDIAN => 4,
            _ => 0,
        };
    }
    let dump_mode = matches!(o.hextype, HEX_NORMAL | HEX_BITS | HEX_LITTLEENDIAN);
    if (o.hextype == HEX_POSTSCRIPT && o.cols < 0)
        || (o.hextype != HEX_POSTSCRIPT && o.cols < 1)
        || (dump_mode && o.cols > COLS)
    {
        let msg = tr!(
            ctx,
            "command.xxd.error.columns_out_of_range",
            "invalid number of columns (max. {max}).",
            max = COLS
        );
        return fail(io, &msg, 1);
    }
    if o.octspergrp < 1 || o.octspergrp > o.cols {
        o.octspergrp = o.cols;
    } else if o.hextype == HEX_LITTLEENDIAN && o.octspergrp & (o.octspergrp - 1) != 0 {
        let msg = tr!(
            ctx,
            "command.xxd.error.group_not_power_of_two",
            "number of octets per group must be a power of 2 with -e."
        );
        return fail(io, &msg, 1);
    }
    if operands.len() > 2 {
        return usage(ctx, io);
    }

    let in_name: Option<String> = operands
        .first()
        .filter(|a| a.as_os_str() != "-")
        .map(|a| input_operand(ctx, a));
    let out_name: Option<String> = operands
        .get(1)
        .filter(|a| a.as_os_str() != "-")
        .map(|a| a.to_string_lossy().into_owned());

    let input = match load_input(ctx, io, in_name.as_deref(), o.revert) {
        Ok(input) => input,
        Err(report) => return fail(io, &report, 2),
    };

    let mut target = OutTarget::Stdout;
    if let Some(name) = &out_name {
        match open_output(ctx, name, o.revert) {
            Ok(t) => target = t,
            Err(e) => {
                let reason = crate::fsutil::gnu_open_reason(ctx, name, &e, true);
                return fail(io, &format!("{name}: {reason}"), 3);
            }
        }
        // Disable auto color when writing to a file.
        if !o.color_forced {
            o.color = false;
        }
    }

    if o.revert {
        if !matches!(o.hextype, HEX_NORMAL | HEX_POSTSCRIPT | HEX_BITS) {
            let msg = tr!(
                ctx,
                "command.xxd.error.cannot_revert_type",
                "Sorry, cannot revert this type of hexdump"
            );
            return fail(io, &msg, 255);
        }
        let base_off = if o.negseek {
            o.seekoff.wrapping_neg()
        } else {
            o.seekoff
        };
        let mut mem = MemFile {
            data: Vec::new(),
            pos: 0,
        };
        let (outcome, flushed) = match target {
            OutTarget::Stdout => {
                let outcome = huntype(&input.data, &mut mem, o.cols, o.hextype, base_off);
                // Whatever was decoded before a failure stays written.
                io.stdout.write_all(&mem.data)?;
                (outcome, Ok(()))
            }
            OutTarget::File(f) => {
                let mut file = FileOut(std::io::BufWriter::new(f));
                let outcome = huntype(&input.data, &mut file, o.cols, o.hextype, base_off);
                (outcome, file.0.flush())
            }
            OutTarget::Device(mut dev) => {
                let outcome = huntype(&input.data, &mut dev, o.cols, o.hextype, base_off);
                (outcome, Ok(()))
            }
        };
        return match (outcome, flushed) {
            (Err(HuntError::Write(e)), _) | (Ok(()), Err(e)) => fail(io, write_reason(&e), 3),
            (Err(HuntError::Backwards), _) => {
                let msg = tr!(
                    ctx,
                    "command.xxd.error.cannot_seek_backwards",
                    "Sorry, cannot seek backwards."
                );
                fail(io, &msg, 5)
            }
            (Ok(()), Ok(())) => Ok(0),
        };
    }

    // -s: fseek on a regular file succeeds for every position >= 0.
    let mut start = 0usize;
    let mut seekoff = o.seekoff;
    if o.seekoff != 0 || o.negseek || !o.relseek {
        let off = if o.negseek {
            o.seekoff.wrapping_neg()
        } else {
            o.seekoff
        };
        let position = if !o.relseek && o.negseek {
            (input.data.len() as i64).checked_add(off)
        } else {
            Some(off)
        };
        match position {
            Some(t) if t >= 0 => {
                seekoff = t;
                start = usize::try_from(t).unwrap_or(usize::MAX);
            }
            _ => {
                let msg = tr!(ctx, "command.xxd.error.cannot_seek", "Sorry, cannot seek.");
                return fail(io, &msg, 4);
            }
        }
    }
    let mut src = Bytes {
        input: &input,
        pos: start.min(input.data.len()),
    };

    // A user-set variable name overrides "the input is stdin".
    let varname: Option<Vec<u8>> = o
        .varname
        .clone()
        .or_else(|| in_name.as_ref().map(|n| n.clone().into_bytes()));

    let mut redirected: Option<Box<dyn Write>> = match target {
        OutTarget::Stdout => None,
        OutTarget::File(f) => Some(Box::new(std::io::BufWriter::new(f))),
        OutTarget::Device(dev) => Some(Box::new(dev)),
    };
    let result = {
        let out: &mut dyn Write = match redirected.as_mut() {
            Some(w) => w.as_mut(),
            None => &mut *io.stdout,
        };
        let dumped = if o.hextype & HEX_CINCLUDE != 0 {
            dump_include(&o, &mut src, varname.as_deref(), out)
        } else if o.hextype == HEX_POSTSCRIPT {
            dump_plain(&o, &mut src, out)
        } else {
            dump_lines(&o, &mut src, seekoff, out)
        };
        dumped.and_then(|end| out.flush().map(|()| end))
    };
    match result {
        Ok(DumpEnd::Done) => Ok(0),
        Ok(DumpEnd::ReadError(reason)) => fail(io, &reason, 2),
        Err(e) if redirected.is_some() => fail(io, write_reason(&e), 3),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &[u8]) -> (u32, Vec<u8>, String) {
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        io.input = std::io::Cursor::new(stdin.to_vec());
        let rc = xxd_cmd(&os(args), &mut io.split(), &ctx).unwrap();
        (rc, io.output.clone(), io.err())
    }

    /// (rc, stdout as text, stderr) of a run in a fresh scratch dir.
    fn run(args: &[&str], stdin: &[u8]) -> (u32, String, String) {
        let sc = ScratchCtx::new("xxd");
        let (rc, out, err) = run_in(&sc, args, stdin);
        (rc, String::from_utf8(out).unwrap(), err)
    }

    fn out(args: &[&str], stdin: &[u8]) -> String {
        run(args, stdin).1
    }

    const A36: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

    fn pad(n: usize) -> String {
        " ".repeat(n)
    }

    #[test]
    fn default_plain_include_and_reverse() {
        assert_eq!(
            out(&[], b"hello"),
            "00000000: 6865 6c6c 6f                             hello\n"
        );
        assert_eq!(out(&["-r", "-p"], b"68656c6c6f"), "hello");
        assert_eq!(out(&["-i"], b"hi"), "  0x68, 0x69\n");
    }

    // #1950 items 1-4: -b, -e, -a and -v (vim xxd 9.2.1417 probes).
    #[test]
    fn bits_mode_layout() {
        let (rc, text, _) = run(&["-b", "-c", "4", "-l", "6"], A36);
        assert_eq!(rc, 0);
        assert_eq!(
            text,
            format!(
                "00000000: 01100001 01100010 01100011 01100100  abcd\n\
                 00000004: 01100101 01100110{}ef\n",
                pad(20)
            )
        );
        assert_eq!(
            out(&["-b", "-l", "7"], A36),
            format!(
                "00000000: 01100001 01100010 01100011 01100100 01100101 01100110  abcdef\n\
                 00000006: 01100111{}g\n",
                pad(47)
            )
        );
    }

    #[test]
    fn little_endian_groups() {
        assert_eq!(
            out(&["-e"], A36),
            "00000000: 64636261 68676665 6c6b6a69 706f6e6d  abcdefghijklmnop\n\
             00000010: 74737271 78777675 31307a79 35343332  qrstuvwxyz012345\n\
             00000020: 39383736                             6789\n"
        );
        assert_eq!(
            out(&["-e", "-c", "5"], A36).lines().last(),
            Some("00000023:       39           9")
        );
        assert_eq!(
            out(&["-e", "-g", "8"], A36).lines().last(),
            Some("00000020:         39383736                   6789")
        );
        assert_eq!(
            out(&["-e", "-c", "3"], &[0xab, 0xcd, 0xef]),
            "00000000: ef  ab cd..\n"
        );
        assert_eq!(
            run(&["-e", "-g", "3"], A36),
            (
                1,
                String::new(),
                "xxd: number of octets per group must be a power of 2 with -e.\n".to_string()
            )
        );
    }

    #[test]
    fn autoskip_collapses_zero_lines_like_xxd() {
        let line = |addr: &str| {
            format!("{addr}: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n")
        };
        // a run of zero lines: the first, '*', then the last
        assert_eq!(
            out(&["-a"], &[0; 64]),
            format!("{}*\n{}", line("00000000"), line("00000030"))
        );
        // exactly three zero lines at the end are all printed
        assert_eq!(
            out(&["-a"], &[0; 48]),
            format!(
                "{}{}{}",
                line("00000000"),
                line("00000010"),
                line("00000020")
            )
        );
        // a nonzero line ends the run
        let mut data = vec![0u8; 48];
        data.push(b'X');
        data.extend([0u8; 47]);
        assert!(out(&["-a"], &data).starts_with(&format!("{}*\n00000030: 5800", line("00000000"))));
        // -a toggles: -a -a is off again
        assert_eq!(out(&["-a", "-a"], &[0; 64]).lines().count(), 4);
        assert_eq!(
            out(&["-c", "1", "-a"], &[0; 48]),
            "00000000: 00  .\n*\n0000002f: 00  .\n"
        );
        // a trailing partial line flushes the suppressed run
        assert_eq!(
            out(&["-a"], &[0; 40]).lines().count(),
            3,
            "first, second and the partial line"
        );
    }

    #[test]
    fn version_and_usage() {
        assert_eq!(
            run(&["-v"], b""),
            (
                0,
                String::new(),
                "xxd 2026-06-16 by Juergen Weigert et al.\n".to_string()
            )
        );
        assert_eq!(run(&["--version"], b"").0, 0);
        let bad: [&[&str]; 6] = [
            &["-h"],
            &["-x"],
            &["--help"],
            &["a", "b", "c"],
            &["-Rbogus"],
            &["-c"],
        ];
        for args in bad {
            let (rc, text, err) = run(args, b"");
            assert_eq!((rc, text.as_str()), (1, ""), "{args:?}");
            assert!(
                err.starts_with("Usage:\n       xxd [options] [infile [outfile]]\n"),
                "{args:?}"
            );
        }
    }

    // #1950 item 5: -s advances the displayed address; hex, '+' and '-'
    // seek forms.
    #[test]
    fn seek_sets_the_address_base() {
        assert_eq!(
            out(&["-s", "5"], A36),
            "00000005: 6667 6869 6a6b 6c6d 6e6f 7071 7273 7475  fghijklmnopqrstu\n\
             00000015: 7677 7879 7a30 3132 3334 3536 3738 39    vwxyz0123456789\n"
        );
        assert_eq!(out(&["-s", "+5"], A36), out(&["-s", "5"], A36));
        assert_eq!(out(&["-s5"], A36), out(&["-s", "5"], A36));
        assert_eq!(
            out(&["-s", "0x10", "-l", "4"], A36),
            format!("00000010: 7172 7374{}qrst\n", pad(32))
        );
        assert_eq!(
            out(&["-s", "-5"], A36),
            "0000001f: 3536 3738 39                             56789\n"
        );
        assert_eq!(run(&["-s", "100"], A36), (0, String::new(), String::new()));
        assert_eq!(
            run(&["-s", "-100"], A36),
            (4, String::new(), "xxd: Sorry, cannot seek.\n".to_string())
        );
        assert_eq!(
            out(&["-d", "-s", "10", "-l", "20"], A36),
            "00000010: 6b6c 6d6e 6f70 7172 7374 7576 7778 797a  klmnopqrstuvwxyz\n\
             00000026: 3031 3233                                0123\n"
        );
        assert_eq!(out(&["-s", "1", "-p"], &[1, 2]), "02\n");
        assert_eq!(out(&["-s", "-1", "-i"], &[1, 2]), "  0x02\n");
    }

    #[test]
    fn display_offset_wraps_unsigned() {
        assert_eq!(
            out(&["-o", "-1", "-l", "4"], A36),
            "ffffffffffffffff: 6162 6364                                abcd\n"
        );
        assert_eq!(
            out(&["-o0x10", "-l", "4"], A36),
            "00000010: 6162 6364                                abcd\n"
        );
    }

    // #1950 item 6: -c 0 / non-number / out of range.
    #[test]
    fn columns_follow_xxd_rules() {
        let default = out(&[], A36);
        assert_eq!(out(&["-c", "0"], A36), default);
        assert_eq!(out(&["-c", "abc"], A36), default);
        assert_eq!(
            out(&["-c", "0x8", "-l", "8"], A36),
            "00000000: 6162 6364 6566 6768  abcdefgh\n"
        );
        assert_eq!(
            out(&["-c010", "-l", "8"], A36),
            out(&["-c", "8", "-l", "8"], A36)
        );
        assert_eq!(
            out(&["-cols", "5", "-l", "5"], A36),
            "00000000: 6162 6364 65  abcde\n"
        );
        for bad in ["-3", "300", "257"] {
            assert_eq!(
                run(&["-c", bad], A36),
                (
                    1,
                    String::new(),
                    "xxd: invalid number of columns (max. 256).\n".to_string()
                )
            );
        }
        // the 256 limit belongs to the dump modes only
        assert_eq!(out(&["-i", "-c", "300"], b"ab"), "  0x61, 0x62\n");
        let hex: String = A36.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(out(&["-p", "-c", "0"], A36), format!("{hex}\n"));
        assert_eq!(out(&["-p", "-c", "0"], b""), "\n");
        assert_eq!(out(&["-p"], b""), "");
    }

    // #1950 item 7: -g 0/1 and the padding of the last group.
    #[test]
    fn groups_follow_xxd_rules() {
        assert_eq!(
            out(&["-g", "0"], A36).lines().last(),
            Some("00000020: 36373839                          6789")
        );
        assert_eq!(
            out(&["-g", "1"], A36).lines().next(),
            Some("00000000: 61 62 63 64 65 66 67 68 69 6a 6b 6c 6d 6e 6f 70  abcdefghijklmnop")
        );
        assert_eq!(
            out(&["-g", "3", "-c", "10"], A36),
            "00000000: 616263 646566 676869 6a  abcdefghij\n\
             0000000a: 6b6c6d 6e6f70 717273 74  klmnopqrst\n\
             00000014: 757677 78797a 303132 33  uvwxyz0123\n\
             0000001e: 343536 373839            456789\n"
        );
        assert_eq!(out(&["-g", "20"], A36), out(&["-g", "0"], A36));
    }

    // #1950 item 8: -u upper-cases the data, never the address.
    #[test]
    fn upper_case_leaves_the_address_alone() {
        assert_eq!(
            out(&["-u", "-o", "255"], &[0xab]),
            format!("000000ff: AB{}.\n", pad(39))
        );
        assert_eq!(
            out(&["-i", "-u", "-c", "2"], &[0xab, 0xcd, 0xef]),
            "  0XAB, 0XCD,\n  0XEF\n"
        );
        assert_eq!(
            out(&["-u", "-b"], &[0xab]),
            format!("00000000: 10101011{}.\n", pad(47))
        );
    }

    // #1950 item 9: -r zero-fills gaps and patches out-of-order addresses.
    #[test]
    fn reverse_fills_gaps_and_seeks() {
        let sc = ScratchCtx::new("xxd");
        let rev = |args: &[&str], dump: &[u8]| run_in(&sc, args, dump);
        assert_eq!(
            rev(&["-r"], b"00000000: 4142 4344\n00000010: 4546\n").1,
            b"ABCD\0\0\0\0\0\0\0\0\0\0\0\0EF"
        );
        assert_eq!(
            rev(&["-r"], b"00000010: 4142\n00000000: 43\n").1,
            b"C\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0AB"
        );
        assert_eq!(
            rev(&["-r", "-s", "4"], b"00000000: 4142 4344  ABCD\n").1,
            b"\0\0\0\0ABCD"
        );
        assert_eq!(
            rev(&["-r", "-s", "-2"], b"00000000: 4142\n"),
            (
                5,
                Vec::new(),
                "xxd: Sorry, cannot seek backwards.\n".to_string()
            )
        );
        assert_eq!(
            rev(&["-r"], b"garbage line\n00000002: 4142\n").1,
            b"\0\0AB\0\0\0\0\0\0\xba"
        );
        assert_eq!(rev(&["-r"], b"00000000: 41 4 2 43\n").1, b"AC");
        assert_eq!(rev(&["-r"], b"00000000: 414\n").1, b"A");
        assert_eq!(
            rev(&["-r", "-c", "4"], b"00000000: 4142 4344 4546  ABCDEF\n").1,
            b"ABCD"
        );
        assert_eq!(rev(&["-r", "-p"], b"41 42\n4 3\n44").1, b"ABCD");
        assert_eq!(rev(&["-r", "-p"], b"41424X43\n").1, b"ABC");
        assert_eq!(
            rev(&["-r", "-b"], b"00000000: 01000001 01000010  AB\n").1,
            b"AB"
        );
        assert_eq!(rev(&["-r"], b"0000: 41 42 43\r\n0003: 44\r\n").1, b"ABCD");
        for t in ["-e", "-i"] {
            assert_eq!(
                rev(&["-r", t], b"00000000: 41\n"),
                (
                    255,
                    Vec::new(),
                    "xxd: Sorry, cannot revert this type of hexdump\n".to_string()
                )
            );
        }
        // an offset no file can reach fails like a full disk, never panics
        let (rc, _, err) = rev(&["-r"], b"7fffffffffffffff: 41\n");
        assert_eq!(rc, 3, "{err}");
    }

    // #1950 item 10: an input that cannot be opened is rc 2.
    #[test]
    fn open_failures_use_xxd_statuses() {
        let sc = ScratchCtx::new("xxd");
        assert_eq!(
            run_in(&sc, &["nonexist"], b""),
            (
                2,
                Vec::new(),
                "xxd: nonexist: No such file or directory\n".to_string()
            )
        );
        assert_eq!(
            run_in(&sc, &["--", "-nonexist"], b""),
            (
                2,
                Vec::new(),
                "xxd: -nonexist: No such file or directory\n".to_string()
            )
        );
        std::fs::create_dir(sc.path("sub")).unwrap();
        assert_eq!(
            run_in(&sc, &["sub"], b""),
            (2, Vec::new(), "xxd: Is a directory\n".to_string())
        );
        assert_eq!(
            run_in(&sc, &["-r", "sub"], b""),
            (0, Vec::new(), String::new())
        );
        std::fs::write(sc.path("in"), "abc").unwrap();
        assert_eq!(
            run_in(&sc, &["in", "missing-dir/out"], b""),
            (
                3,
                Vec::new(),
                "xxd: missing-dir/out: No such file or directory\n".to_string()
            )
        );
        // the input fails first: the output is never created
        assert_eq!(run_in(&sc, &["missing", "never"], b"").0, 2);
        assert!(!sc.path("never").exists());
        // /dev/full takes the write failure (rc 3), /dev/zero discards
        assert_eq!(
            run_in(&sc, &["in", "/dev/full"], b""),
            (3, Vec::new(), "xxd: No space left on device\n".to_string())
        );
        assert_eq!(
            run_in(&sc, &["in", "/dev/zero"], b""),
            (0, Vec::new(), String::new())
        );
    }

    // #1950 item 11: the second operand is the output file in every mode;
    // -r patches it in place.
    #[test]
    fn second_operand_is_the_output_file() {
        let sc = ScratchCtx::new("xxd");
        std::fs::write(sc.path("in"), "abc").unwrap();
        std::fs::write(sc.path("out"), "stale content that is longer").unwrap();
        assert_eq!(
            run_in(&sc, &["in", "out"], b""),
            (0, Vec::new(), String::new())
        );
        assert_eq!(
            std::fs::read_to_string(sc.path("out")).unwrap(),
            format!("00000000: 6162 63{}abc\n", pad(34))
        );
        std::fs::write(sc.path("hex"), "00000000: 41\n").unwrap();
        std::fs::write(sc.path("pre"), "XYZW").unwrap();
        assert_eq!(run_in(&sc, &["-r", "hex", "pre"], b"").0, 0);
        assert_eq!(std::fs::read(sc.path("pre")).unwrap(), b"AYZW");
        assert_eq!(run_in(&sc, &["-r", "hex", "fresh"], b"").0, 0);
        assert_eq!(std::fs::read(sc.path("fresh")).unwrap(), b"A");
        std::fs::write(sc.path("far"), "00000004: 42\n").unwrap();
        assert_eq!(run_in(&sc, &["-r", "far", "pre"], b"").0, 0);
        assert_eq!(std::fs::read(sc.path("pre")).unwrap(), b"AYZWB");
        // "-" as the output operand is stdout
        assert_eq!(run_in(&sc, &["-p", "in", "-"], b"").1, b"616263\n");
    }

    #[test]
    fn option_spelling_follows_the_two_character_rule() {
        assert_eq!(out(&["-ps"], b"ab"), "6162\n");
        assert_eq!(out(&["--plain"], b"ab"), "6162\n");
        assert_eq!(out(&["-postscript", "-u"], &[0xab]), "AB\n");
        assert_eq!(out(&["--len", "1", "-p"], b"ab"), "61\n");
        assert_eq!(out(&["--seek", "1", "-p"], b"ab"), "62\n");
        // --cols=5 takes the NEXT argument ("-p") as the column count
        assert_eq!(
            out(&["--cols=5", "-p", "-l", "1"], b"ab"),
            format!("00000000: 61{}a\n", pad(39))
        );
        // options stop at the first operand; three operands is usage
        assert_eq!(run(&["-", "-p", "x"], b"ab").0, 1);
        assert_eq!(
            run(&["-b", "-p"], b"ab"),
            (
                1,
                String::new(),
                "xxd: only one of -b, -e, -u, -p, -i can be used\n".to_string()
            )
        );
        assert_eq!(run(&["-e", "-i"], b"ab").0, 1);
    }

    #[test]
    fn include_mode_follows_xxd() {
        let sc = ScratchCtx::new("xxd");
        std::fs::create_dir(sc.path("sub")).unwrap();
        std::fs::write(sc.path("sub/a.bin"), "abc").unwrap();
        std::fs::write(sc.path("empty"), "").unwrap();
        let text = |args: &[&str]| String::from_utf8(run_in(&sc, args, b"a").1).unwrap();
        assert_eq!(
            text(&["-i", "sub/a.bin"]),
            "unsigned char sub_a_bin[] = {\n  0x61, 0x62, 0x63\n};\n\
             unsigned int sub_a_bin_len = 3;\n"
        );
        assert!(text(&["-i", "./sub/a.bin"]).starts_with("unsigned char __sub_a_bin[] = {\n"));
        assert_eq!(
            text(&["-i", "-C", "-n", "my.var", "sub/a.bin"]),
            "unsigned char MY_VAR[] = {\n  0x61, 0x62, 0x63\n};\nunsigned int MY_VAR_LEN = 3;\n"
        );
        assert!(text(&["-capitalize", "-i", "-n", "9x", "sub/a.bin"])
            .starts_with("unsigned char __9X[] = {\n"));
        assert_eq!(
            text(&["-i", "-b", "-c", "2", "sub/a.bin"]),
            "unsigned char sub_a_bin[] = {\n  0b01100001, 0b01100010,\n  0b01100011\n};\n\
             unsigned int sub_a_bin_len = 3;\n"
        );
        assert_eq!(
            text(&["-i", "-t", "sub/a.bin"]),
            "unsigned char sub_a_bin[] = {\n  0x61, 0x62, 0x63, 0x00\n};\n\
             unsigned int sub_a_bin_len = 3;\n"
        );
        assert_eq!(
            text(&["-i", "-t", "empty"]),
            "unsigned char empty[] = {\n  0x00};\nunsigned int empty_len = 0;\n"
        );
        assert_eq!(
            text(&["-i", "empty"]),
            "unsigned char empty[] = {\n};\nunsigned int empty_len = 0;\n"
        );
        assert_eq!(
            text(&["-i", "-n", "x", "-"]),
            "unsigned char x[] = {\n  0x61\n};\nunsigned int x_len = 1;\n"
        );
    }

    #[test]
    fn ebcdic_text_column() {
        assert_eq!(
            out(&["-E", "-l", "16"], A36),
            "00000000: 6162 6364 6566 6768 696a 6b6c 6d6e 6f70  /.........,%_>?.\n"
        );
    }

    #[test]
    fn colors_follow_print_colored_line() {
        assert_eq!(
            out(&["-R", "always", "-c", "4", "-l", "4"], b"\x00\x01A\xff"),
            "00000000: \x1b[1;37m00\x1b[0m\x1b[1;31m01\x1b[0m \x1b[1;32m41\x1b[0m\
             \x1b[1;34mff\x1b[0m  \x1b[1;37m.\x1b[0m\x1b[1;31m.\x1b[0m\x1b[1;32mA\x1b[0m\
             \x1b[1;34m.\x1b[0m\n"
        );
        // never/auto print plain bytes; the plain dump never colors
        assert_eq!(
            out(&["-R", "never", "-l", "2"], b"AB"),
            out(&["-l", "2"], b"AB")
        );
        assert_eq!(out(&["-Rauto", "-p"], b"AB"), "4142\n");
        assert_eq!(out(&["-R", "always", "-p"], b"AB"), "4142\n");
    }

    #[test]
    fn strtol_matches_glibc() {
        assert_eq!(c_strtol(b"0x10"), 16);
        assert_eq!(c_strtol(b"010"), 8);
        assert_eq!(c_strtol(b"  -12abc"), -12);
        assert_eq!(c_strtol(b"0x"), 0);
        assert_eq!(c_strtol(b"zz"), 0);
        assert_eq!(c_strtol(b"99999999999999999999"), i64::MAX);
        assert_eq!(c_strtol(b"-99999999999999999999"), i64::MIN);
        assert_eq!(c_strtoul(b"-1"), u64::MAX);
        assert_eq!(c_int(b"4294967312"), 16);
    }
}
