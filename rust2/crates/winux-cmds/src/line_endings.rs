//! Line-ending conversion family: `dos2unix`, `unix2dos` and the WinuxCmd
//! aliases `d2u` / `u2d` (#1488, #1972).
//!
//! A port of dos2unix 7.5.4 (Erwin Waterlander; FreeBSD-style license,
//! printed by `-L`), checked byte-for-byte against the upstream 7.5.4
//! binaries built from the release tarball with the Linux defaults (Unicode
//! UTF-16 support, NLS, chown support) for #1972:
//!
//! * The argument loop is upstream's `parse_options`: options and files are
//!   processed strictly left to right, an exact spelling is required (no
//!   abbreviations: `--verb` is a wrong option), a wrong option prints the
//!   whole usage text to stdout and exits 1, `-h`/`-V`/`-L` print and stop
//!   at once, `--` ends option processing, and `-n` pairs files (an
//!   unpaired last input is silently ignored, an unpaired one before
//!   `-o`/`-n`/`-O` is "target of file X not specified in new-file mode").
//! * Every option of the Linux build exists: -n/-o/-O, -k, -f/-s, -q/-v,
//!   -e/--no-add-eol, -l, -m/-r/-b, -c ascii|7bit|iso|mac (case-blind),
//!   -ascii/-iso/-7/-437/-850/-860/-863/-865/-1252, -u/-ul/-ub, -i[FLAGS]
//!   and --info[=FLAGS], -F/-R/-S, --allow-chown/--no-allow-chown, -L, -V,
//!   -h. `-iso` asks the console for its output code page like upstream's
//!   Windows build (a code page without a table is "not supported").
//! * Conversion engines are upstream's: CR-LF -> LF (lone CRs kept) or, in
//!   mac mode, lone CR -> LF; LF -> CR-LF or LF -> CR the other way; binary
//!   symbols (bytes < 0x20 other than TAB/LF/FF/CR) stop the file unless
//!   `-f`, after any output produced so far; the code-page tables live in
//!   `tables.rs` (observed from the oracle). Upstream 7.5.4 reports an
//!   empty dos2unix input as binary symbol `0xFFFFFFFF`; that is reproduced.
//! * BOMs and UTF-16: a UTF-8/UTF-16/GB18030 BOM is read and dropped (and
//!   written back by `-b`, the unix2dos default, or added by `-m`);
//!   UTF-16 input (BOM or `-ul`/`-ub`) is converted to UTF-8 unless `-u`
//!   keeps UTF-16; invalid surrogate pairs stop with upstream's messages.
//! * Messages and exit codes follow upstream: `converting file f to Unix
//!   format...` (default verbosity) and `Converted N out of M line breaks.`
//!   plus BOM details under `-v`; a missing file is reported with strerror
//!   and the run exits with that errno (2); a binary stdin exits 1; `-q`
//!   suppresses every message and the error status that comes with it.
//! * Files are rewritten through a temporary file in the target's
//!   directory, keeping the input's read-only attribute (and its times with
//!   `-k`). Symbolic links are skipped by default, `-F` converts the link's
//!   target, `-R` replaces the link with the converted file.
//! * `--help`, `--version` and `--license` print upstream's texts (Linux
//!   build). `d2u`/`u2d` are dos2unix/unix2dos under their own names.

mod tables;

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use winux_core::{tr, CmdResult, Ctx, Io};

use crate::{fsutil, glob};

// status bits (common.h)
const BINARY_FILE: u32 = 0x1;
const NO_REGFILE: u32 = 0x2;
const WRONG_CODEPAGE: u32 = 0x4;
const OUTPUTFILE_SYMLINK: u32 = 0x8;
const INPUT_TARGET_NO_REGFILE: u32 = 0x10;
const OUTPUT_TARGET_NO_REGFILE: u32 = 0x20;
const UNICODE_CONVERSION_ERROR: u32 = 0x100;

// conversion modes
const CONV_ASCII: u32 = 0;
const CONV_UTF16LE: u32 = 1;
const CONV_UTF16BE: u32 = 2;
const CONV_7BIT: u32 = 3;
const CONV_437: u32 = 437;

// -i flags
const INFO_DOS: u32 = 0x1;
const INFO_UNIX: u32 = 0x2;
const INFO_MAC: u32 = 0x4;
const INFO_BOM: u32 = 0x8;
const INFO_TEXT: u32 = 0x10;
const INFO_DEFAULT: u32 = 0x1F;
const INFO_CONVERT: u32 = 0x20;
const INFO_HEADER: u32 = 0x40;
const INFO_NOPATH: u32 = 0x80;
const INFO_PRINT0: u32 = 0x100;
const INFO_EOL: u32 = 0x200;

const LF: u32 = 0x0a;
const CR: u32 = 0x0d;
/// The C `EOF`/`WEOF` sentinel of upstream's one-character look-behind.
const EOF: i64 = -1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Bom {
    Mbs,
    Utf16Le,
    Utf16Be,
    Utf8,
    Gb18030,
}

impl Bom {
    fn any(self) -> bool {
        self != Bom::Mbs
    }

    fn utf16(self) -> bool {
        matches!(self, Bom::Utf16Le | Bom::Utf16Be)
    }

    fn name(self) -> &'static str {
        match self {
            Bom::Utf16Le => "UTF-16LE",
            Bom::Utf16Be => "UTF-16BE",
            Bom::Utf8 => "UTF-8",
            Bom::Gb18030 => "GB18030",
            Bom::Mbs => "",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FromTo {
    Dos2Unix,
    Mac2Unix,
    Unix2Dos,
    Unix2Mac,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Symlinks {
    Skip,
    Follow,
    Replace,
}

/// Which upstream program a command is (`is_dos2unix`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Dos2Unix,
    Unix2Dos,
}

/// upstream `CFlag`, per invocation.
struct Flags {
    new_file: bool,
    verbose: u8,
    keep_date: bool,
    conv_mode: u32,
    new_line: bool,
    force: bool,
    follow: Symlinks,
    status: u32,
    stdio_mode: bool,
    to_stdout: bool,
    error: u32,
    bomtype: Bom,
    add_bom: bool,
    keep_bom: bool,
    keep_utf16: bool,
    file_info: u32,
    add_eol: bool,
    from_to: FromTo,
    line_nr: u32,
    header_done: bool,
}

impl Flags {
    fn new(family: Family) -> Self {
        Flags {
            new_file: false,
            verbose: 1,
            keep_date: false,
            conv_mode: CONV_ASCII,
            new_line: false,
            force: false,
            follow: Symlinks::Skip,
            status: 0,
            stdio_mode: true,
            to_stdout: false,
            error: 0,
            bomtype: Bom::Mbs,
            add_bom: false,
            keep_bom: family == Family::Unix2Dos,
            keep_utf16: false,
            file_info: 0,
            add_eol: false,
            from_to: match family {
                Family::Dos2Unix => FromTo::Dos2Unix,
                Family::Unix2Dos => FromTo::Unix2Dos,
            },
            line_nr: 0,
            header_done: false,
        }
    }
}

/// One invocation: the program identity plus the injected IO/context.
struct Run<'r, 'io, 'c> {
    prog: &'r str,
    family: Family,
    io: &'r mut Io<'io>,
    ctx: &'r Ctx<'c>,
    f: Flags,
}

impl Run<'_, '_, '_> {
    /// `D2U_UTF8_FPRINTF(stderr, "%s: ", progname)` + message.
    fn msg(&mut self, text: &str) {
        let _ = writeln!(self.io.stderr, "{}: {text}", self.prog);
    }

    fn resolve(&self, operand: &str) -> PathBuf {
        fsutil::resolve(self.ctx, operand)
    }
}

// ---------------------------------------------------------------------------
// Texts (Linux build of dos2unix 7.5.4, verbatim).
// ---------------------------------------------------------------------------

fn usage_text(ctx: &Ctx, prog: &str, family: Family) -> String {
    let (keep, remove) = match family {
        Family::Dos2Unix => (
            tr!(
                ctx,
                "command.dos2unix.help.keep_bom",
                " -b, --keep-bom        keep Byte Order Mark\n"
            ),
            tr!(
                ctx,
                "command.dos2unix.help.remove_bom",
                " -r, --remove-bom      remove Byte Order Mark (default)\n"
            ),
        ),
        Family::Unix2Dos => (
            tr!(
                ctx,
                "command.unix2dos.help.keep_bom",
                " -b, --keep-bom        keep Byte Order Mark (default)\n"
            ),
            tr!(
                ctx,
                "command.unix2dos.help.remove_bom",
                " -r, --remove-bom      remove Byte Order Mark\n"
            ),
        ),
    };
    format!(
        "Usage: {prog} [options] [file ...] [-n infile outfile ...]\n\
         \x20--allow-chown         allow file ownership change\n\
         \x20-ascii                default conversion mode\n\
         \x20-iso                  conversion between DOS and ISO-8859-1 character set\n\
         \x20  -1252               use Windows code page 1252 (Western European)\n\
         \x20  -437                use DOS code page 437 (US) (default)\n\
         \x20  -850                use DOS code page 850 (Western European)\n\
         \x20  -860                use DOS code page 860 (Portuguese)\n\
         \x20  -863                use DOS code page 863 (French Canadian)\n\
         \x20  -865                use DOS code page 865 (Nordic)\n\
         \x20-7                    convert 8 bit characters to 7 bit space\n\
         {keep}\
         \x20-c, --convmode        conversion mode\n\
         \x20  convmode            ascii, 7bit, iso, mac, default to ascii\n\
         \x20-e, --add-eol         add a line break to the last line if there isn't one\n\
         \x20-f, --force           force conversion of binary files\n\
         \x20-h, --help            display this help text\n\
         \x20-i, --info[=FLAGS]    display file information\n\
         \x20  file ...            files to analyze\n\
         \x20-k, --keepdate        keep output file date\n\
         \x20-L, --license         display software license\n\
         \x20-l, --newline         add additional newline\n\
         \x20-m, --add-bom         add Byte Order Mark (default UTF-8)\n\
         \x20-n, --newfile         write to new file\n\
         \x20  infile              original file in new-file mode\n\
         \x20  outfile             output file in new-file mode\n\
         \x20--no-allow-chown      don't allow file ownership change (default)\n\
         \x20--no-add-eol          don't add a line break to the last line if there isn't one (default)\n\
         \x20-O, --to-stdout       write to standard output\n\
         \x20-o, --oldfile         write to old file (default)\n\
         \x20  file ...            files to convert in old-file mode\n\
         \x20-q, --quiet           quiet mode, suppress all warnings\n\
         {remove}\
         \x20-s, --safe            skip binary files (default)\n\
         \x20-u,  --keep-utf16     keep UTF-16 encoding\n\
         \x20-ul, --assume-utf16le assume that the input format is UTF-16LE\n\
         \x20-ub, --assume-utf16be assume that the input format is UTF-16BE\n\
         \x20-v,  --verbose        verbose operation\n\
         \x20-F, --follow-symlink  follow symbolic links and convert the targets\n\
         \x20-R, --replace-symlink replace symbolic links with converted files\n\
         \x20                        (original target files remain unchanged)\n\
         \x20-S, --skip-symlink    keep symbolic links and targets unchanged (default)\n\
         \x20-V, --version         display version number\n"
    )
}

fn version_text(ctx: &Ctx, prog: &str) -> String {
    format!(
        "{prog} {body}",
        body = tr!(
            ctx,
            "command.dos2unix.version.body",
            "7.5.4 (2026-01-30)\n\
             With Unicode UTF-16 support.\n\
             With native language support.\n\
             With support to preserve the user and group ownership of files.\n\
             LOCALEDIR: /usr/share/locale\n\
             https://waterlan.home.xs4all.nl/dos2unix.html\n\
             https://dos2unix.sourceforge.io/\n"
        )
    )
}

const BSD_LICENSE: &str = "\
Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice in the documentation and/or other materials provided with
   the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY
EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT
OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR
BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY,
WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE
OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN
IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
";

fn license_text(ctx: &Ctx, family: Family) -> String {
    let head = match family {
        Family::Dos2Unix => tr!(
            ctx,
            "command.dos2unix.license.head",
            "Copyright (C) 2009-2025 Erwin Waterlander\n\
             Copyright (C) 1998      Christian Wurll (Version 3.1)\n\
             Copyright (C) 1998      Bernd Johannes Wuebben (Version 3.0)\n\
             Copyright (C) 1994-1995 Benjamin Lin\n\
             All rights reserved.\n\n"
        ),
        Family::Unix2Dos => tr!(
            ctx,
            "command.unix2dos.license.head",
            "Copyright (C) 2009-2025 Erwin Waterlander\n\
             Copyright (C) 1994-1995 Benjamin Lin\n\
             All rights reserved.\n\n"
        ),
    };
    format!("{head}{BSD_LICENSE}")
}

// ---------------------------------------------------------------------------
// Conversion engines.
// ---------------------------------------------------------------------------

const fn identity_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = i as u8;
        i += 1;
    }
    t
}

static IDENTITY: [u8; 256] = identity_table();

/// upstream `binaryChar`: control characters other than TAB, LF, FF, CR.
/// EOF (-1) counts, which is why 7.5.4 reports an empty dos2unix input.
fn binary_char(c: i64) -> bool {
    c < 32 && c != 0x0a && c != 0x0d && c != 0x09 && c != 0x0c
}

/// Output sink of one conversion: bytes, or UTF-16 units encoded as kept
/// UTF-16 or as UTF-8 (`d2u_putwc` with its surrogate state).
struct Sink<'o> {
    out: &'o mut Vec<u8>,
    wide: bool,
    keep_utf16: bool,
    little_endian: bool,
    lead: u32,
}

impl Sink<'_> {
    /// `fputc` / `d2u_putwc`. False on a UTF-16 conversion error.
    fn put(&mut self, c: u32, r: &mut Run) -> bool {
        if !self.wide {
            self.out.push(c as u8);
            return true;
        }
        if self.keep_utf16 {
            let (hi, lo) = ((c >> 8) as u8, c as u8);
            if self.little_endian {
                self.out.extend_from_slice(&[lo, hi]);
            } else {
                self.out.extend_from_slice(&[hi, lo]);
            }
            return true;
        }
        let is_lead = |u: u32| (0xd800..0xdc00).contains(&u);
        let is_trail = |u: u32| (0xdc00..0xe000).contains(&u);
        if is_lead(self.lead) && !is_trail(c) {
            if r.f.verbose > 0 {
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.missing_low_surrogate",
                    "error: Invalid surrogate pair. Missing low surrogate."
                ));
            }
            r.f.status |= UNICODE_CONVERSION_ERROR;
            return false;
        }
        if is_lead(c) {
            self.lead = c;
            return true;
        }
        let code = if is_trail(c) {
            if !is_lead(self.lead) {
                if r.f.verbose > 0 {
                    r.msg(&tr!(
                        r.ctx,
                        "command.dos2unix.error.missing_high_surrogate",
                        "error: Invalid surrogate pair. Missing high surrogate."
                    ));
                }
                r.f.status |= UNICODE_CONVERSION_ERROR;
                return false;
            }
            let code = 0x10000 + ((self.lead & 0x3ff) << 10) + (c & 0x3ff);
            self.lead = 0x01;
            code
        } else {
            c
        };
        let ch = char::from_u32(code).unwrap_or('\u{fffd}');
        let mut buf = [0u8; 4];
        self.out
            .extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        true
    }
}

fn log_converted(r: &mut Run, ok: bool, converted: u32, line_nr: u32) {
    if ok && r.f.verbose > 1 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.converted",
            "Converted {converted} out of {total} line breaks.",
            converted = converted,
            total = line_nr - 1
        ));
    }
}

/// Report a binary symbol (`Binary symbol 0x%02X` / `0x00%02X` for UTF-16).
fn binary_found(r: &mut Run, wide: bool, c: i64, line_nr: u32) {
    r.f.status |= BINARY_FILE;
    if r.f.verbose > 0 {
        if r.f.stdio_mode && r.f.error == 0 {
            r.f.error = 1;
        }
        let shown = c as u32;
        // `%02X` is a printf width, not a template placeholder, so it stays
        // in Rust and only the surrounding text is looked up. Both upstream
        // wordings are fixed strings otherwise.
        if wide {
            let hex = format!("00{shown:02X}");
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.binary_wide",
                "Binary symbol 0x{hex} found at line {line}",
                hex = hex,
                line = line_nr
            ));
        } else {
            let hex = format!("{shown:02X}");
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.binary",
                "Binary symbol 0x{hex} found at line {line}",
                hex = hex,
                line = line_nr
            ));
        }
    }
}

/// The decoded input of one conversion: bytes or UTF-16 code units.
struct Units<'a> {
    bytes: &'a [u8],
    wide: Option<bool>, // Some(little_endian) for UTF-16
}

impl Units<'_> {
    fn len(&self) -> usize {
        match self.wide {
            None => self.bytes.len(),
            Some(_) => self.bytes.len() / 2,
        }
    }

    fn get(&self, i: usize) -> u32 {
        match self.wide {
            None => u32::from(self.bytes[i]),
            Some(le) => {
                let (a, b) = (
                    u32::from(self.bytes[2 * i]),
                    u32::from(self.bytes[2 * i + 1]),
                );
                if le {
                    a | (b << 8)
                } else {
                    (a << 8) | b
                }
            }
        }
    }
}

/// dos2unix / dos2unixW.
fn conv_dos2unix(r: &mut Run, u: &Units, table: &[u8; 256], s: &mut Sink) -> bool {
    let wide = u.wide.is_some();
    let mut line_nr = 1u32;
    let mut converted = 0u32;
    let n = u.len();
    let mut prev: i64 = if n > 0 { i64::from(u.get(0)) } else { EOF };
    // dos2unixW compares WEOF unsigned, so an empty UTF-16 body is not
    // binary there; the byte engine's EOF is.
    if !r.f.force && (n > 0 || !wide) && binary_char(prev) {
        binary_found(r, wide, prev, line_nr);
        return false;
    }
    let map = |c: i64| -> u32 {
        if wide {
            c as u32
        } else {
            u32::from(table[c as usize])
        }
    };
    for i in 1..n {
        let next = i64::from(u.get(i));
        if !r.f.force && binary_char(next) {
            binary_found(r, wide, next, line_nr);
            return false;
        }
        if next == i64::from(LF) {
            line_nr += 1;
            if prev == i64::from(CR) {
                converted += 1;
                if r.f.new_line && !s.put(LF, r) {
                    r.f.line_nr = line_nr;
                    return false;
                }
            } else if !s.put(map(prev), r) {
                r.f.line_nr = line_nr;
                return false;
            }
        } else if !s.put(map(prev), r) {
            r.f.line_nr = line_nr;
            return false;
        }
        prev = next;
    }
    if prev != EOF && !s.put(map(prev), r) {
        r.f.line_nr = line_nr;
        return false;
    }
    if r.f.add_eol && prev != EOF && prev != i64::from(LF) {
        if r.f.verbose > 1 {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.added_line_break",
                "Added line break to last line."
            ));
        }
        if !s.put(LF, r) {
            r.f.line_nr = line_nr;
            return false;
        }
    }
    log_converted(r, true, converted, line_nr);
    true
}

/// mac2unix / mac2unixW.
fn conv_mac2unix(r: &mut Run, u: &Units, table: &[u8; 256], s: &mut Sink) -> bool {
    let wide = u.wide.is_some();
    let mut ok = true;
    let mut prev: i64 = EOF;
    let mut line_nr = 1u32;
    let mut converted = 0u32;
    let n = u.len();
    let mut i = 0usize;
    let mut reached_eof = true;
    while i < n {
        let cur = i64::from(u.get(i));
        i += 1;
        if !r.f.force && binary_char(cur) {
            ok = false;
            reached_eof = false;
            binary_found(r, wide, cur, line_nr);
            break;
        }
        if cur != i64::from(CR) {
            if cur == i64::from(LF) {
                line_nr += 1;
            }
            let out = if wide {
                cur as u32
            } else {
                u32::from(table[cur as usize])
            };
            if !s.put(out, r) {
                ok = false;
                reached_eof = false;
                break;
            }
        } else {
            if i < n && u.get(i) == LF {
                // CR-LF stays as it is.
                if !s.put(CR, r) {
                    ok = false;
                    reached_eof = false;
                    break;
                }
                prev = cur;
                continue;
            }
            if !s.put(LF, r) {
                ok = false;
                reached_eof = false;
                break;
            }
            converted += 1;
            line_nr += 1;
            if r.f.new_line && !s.put(LF, r) {
                ok = false;
                reached_eof = false;
                break;
            }
        }
        prev = cur;
    }
    if reached_eof && r.f.add_eol && prev != EOF && prev != i64::from(LF) && prev != i64::from(CR) {
        if r.f.verbose > 1 {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.added_line_break",
                "Added line break to last line."
            ));
        }
        if !s.put(LF, r) {
            ok = false;
        }
    }
    if r.f.status & UNICODE_CONVERSION_ERROR != 0 {
        r.f.line_nr = line_nr;
    }
    log_converted(r, ok, converted, line_nr);
    ok
}

/// unix2dos / unix2dosW.
fn conv_unix2dos(r: &mut Run, u: &Units, table: &[u8; 256], s: &mut Sink) -> bool {
    let wide = u.wide.is_some();
    let mut ok = true;
    let mut prev: i64 = EOF;
    let mut line_nr = 1u32;
    let mut converted = 0u32;
    let n = u.len();
    let mut i = 0usize;
    let mut reached_eof = true;
    while i < n {
        let mut cur = i64::from(u.get(i));
        i += 1;
        if !r.f.force && binary_char(cur) {
            ok = false;
            reached_eof = false;
            binary_found(r, wide, cur, line_nr);
            break;
        }
        if cur == i64::from(LF) {
            if !s.put(CR, r) {
                ok = false;
                reached_eof = false;
                break;
            }
            converted += 1;
        } else if cur == i64::from(CR) && i < n {
            // The character after a CR is written without a binary check,
            // exactly like upstream's second fgetc; a CR at EOF falls
            // through and is written as itself.
            cur = i64::from(u.get(i));
            i += 1;
            if !s.put(CR, r) {
                ok = false;
                reached_eof = false;
                break;
            }
            prev = i64::from(CR);
        }
        if cur == i64::from(LF) {
            line_nr += 1;
        }
        let out = if wide {
            cur as u32
        } else {
            u32::from(table[cur as usize])
        };
        if !s.put(out, r) {
            ok = false;
            reached_eof = false;
            break;
        }
        if r.f.new_line
            && cur == i64::from(LF)
            && prev != i64::from(CR)
            && !(s.put(CR, r) && s.put(LF, r))
        {
            ok = false;
            reached_eof = false;
            break;
        }
        prev = cur;
    }
    if reached_eof && r.f.add_eol && prev != EOF && prev != i64::from(LF) {
        if r.f.verbose > 1 {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.added_line_break",
                "Added line break to last line."
            ));
        }
        if !(s.put(CR, r) && s.put(LF, r)) {
            ok = false;
        }
    }
    if r.f.status & UNICODE_CONVERSION_ERROR != 0 {
        r.f.line_nr = line_nr;
    }
    log_converted(r, ok, converted, line_nr);
    ok
}

/// unix2mac / unix2macW.
fn conv_unix2mac(r: &mut Run, u: &Units, table: &[u8; 256], s: &mut Sink) -> bool {
    let wide = u.wide.is_some();
    let mut ok = true;
    let mut prev: i64 = EOF;
    let mut line_nr = 1u32;
    let mut converted = 0u32;
    let n = u.len();
    let mut i = 0usize;
    let mut reached_eof = true;
    while i < n {
        let cur = i64::from(u.get(i));
        i += 1;
        if !r.f.force && binary_char(cur) {
            ok = false;
            reached_eof = false;
            binary_found(r, wide, cur, line_nr);
            break;
        }
        if cur != i64::from(LF) {
            let out = if wide {
                cur as u32
            } else {
                u32::from(table[cur as usize])
            };
            if !s.put(out, r) {
                ok = false;
                reached_eof = false;
                break;
            }
            prev = cur;
            if cur == i64::from(CR) {
                line_nr += 1;
            }
        } else {
            if prev != i64::from(CR) {
                line_nr += 1;
            }
            if prev == i64::from(CR) {
                if !s.put(LF, r) {
                    ok = false;
                    reached_eof = false;
                    break;
                }
                prev = cur;
                continue;
            }
            prev = cur;
            if !s.put(CR, r) {
                ok = false;
                reached_eof = false;
                break;
            }
            converted += 1;
            if r.f.new_line && !s.put(CR, r) {
                ok = false;
                reached_eof = false;
                break;
            }
        }
    }
    if reached_eof && r.f.add_eol && prev != EOF && prev != i64::from(LF) && prev != i64::from(CR) {
        if r.f.verbose > 1 {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.added_line_break",
                "Added line break to last line."
            ));
        }
        if !s.put(CR, r) {
            ok = false;
        }
    }
    if r.f.status & UNICODE_CONVERSION_ERROR != 0 {
        r.f.line_nr = line_nr;
    }
    log_converted(r, ok, converted, line_nr);
    ok
}

/// `ConvertDosToUnix[W]` / `ConvertUnixToDos[W]` over the input after its
/// BOM. False when the conversion failed (status says why).
fn convert(r: &mut Run, body: &[u8], out: &mut Vec<u8>) -> bool {
    r.f.status = 0;
    let wide = match r.f.bomtype {
        Bom::Utf16Le => Some(true),
        Bom::Utf16Be => Some(false),
        _ => None,
    };
    let d2u_side = matches!(r.f.from_to, FromTo::Dos2Unix | FromTo::Mac2Unix);
    let mut table: &[u8; 256] = &IDENTITY;
    if wide.is_none() {
        table = match (r.f.conv_mode, d2u_side) {
            (CONV_ASCII | CONV_UTF16LE | CONV_UTF16BE, _) => &IDENTITY,
            (CONV_7BIT, true) => &tables::D2U_7BIT,
            (CONV_7BIT, false) => &tables::U2D_7BIT,
            (437, true) => &tables::D2U_437,
            (437, false) => &tables::U2D_437,
            (850, true) => &tables::D2U_850,
            (850, false) => &tables::U2D_850,
            (860, true) => &tables::D2U_860,
            (860, false) => &tables::U2D_860,
            (863, true) => &tables::D2U_863,
            (863, false) => &tables::U2D_863,
            (865, true) => &tables::D2U_865,
            (865, false) => &tables::U2D_865,
            (1252, true) => &tables::D2U_1252,
            (1252, false) => &tables::U2D_1252,
            _ => {
                r.f.status |= WRONG_CODEPAGE;
                return false;
            }
        };
        // ISO and 7-bit conversion are off for Unicode text files.
        if r.f.bomtype.any() {
            table = &IDENTITY;
        }
        if r.f.conv_mode > CONV_7BIT && r.f.verbose > 0 {
            let cp = r.f.conv_mode;
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.using_code_page",
                "using code page {cp}.",
                cp = cp
            ));
        }
    }
    let units = Units { bytes: body, wide };
    let mut sink = Sink {
        out,
        wide: wide.is_some(),
        keep_utf16: r.f.keep_utf16,
        little_endian: wide.unwrap_or(true),
        lead: 0x01,
    };
    match r.f.from_to {
        FromTo::Dos2Unix => conv_dos2unix(r, &units, table, &mut sink),
        FromTo::Mac2Unix => conv_mac2unix(r, &units, table, &mut sink),
        FromTo::Unix2Dos => conv_unix2dos(r, &units, table, &mut sink),
        FromTo::Unix2Mac => conv_unix2mac(r, &units, table, &mut sink),
    }
}

// ---------------------------------------------------------------------------
// BOM handling.
// ---------------------------------------------------------------------------

/// upstream `read_bom`: the BOM type and its length.
fn read_bom(data: &[u8]) -> (Bom, usize) {
    match data {
        [0xff, 0xfe, ..] => (Bom::Utf16Le, 2),
        [0xfe, 0xff, ..] => (Bom::Utf16Be, 2),
        [0xef, 0xbb, 0xbf, ..] => (Bom::Utf8, 3),
        [0x84, 0x31, 0x95, 0x33, ..] => (Bom::Gb18030, 4),
        _ => (Bom::Mbs, 0),
    }
}

fn assume_encoding_messages(r: &mut Run) {
    if r.f.verbose > 1 {
        if r.f.conv_mode == CONV_UTF16LE {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.assume_utf16le",
                "Assuming UTF-16LE encoding."
            ));
        }
        if r.f.conv_mode == CONV_UTF16BE {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.assume_utf16be",
                "Assuming UTF-16BE encoding."
            ));
        }
    }
}

fn apply_assumption(f: &mut Flags) {
    if f.bomtype == Bom::Mbs && f.conv_mode == CONV_UTF16LE {
        f.bomtype = Bom::Utf16Le;
    }
    if f.bomtype == Bom::Mbs && f.conv_mode == CONV_UTF16BE {
        f.bomtype = Bom::Utf16Be;
    }
}

/// upstream `check_unicode`: read the BOM, report it, apply -ul/-ub, and
/// write the output BOM. Returns the BOM length to skip.
fn check_unicode(r: &mut Run, data: &[u8], label: &str, out: &mut Vec<u8>) -> usize {
    assume_encoding_messages(r);
    let (bom, skip) = read_bom(data);
    r.f.bomtype = bom;
    if r.f.verbose > 1 && bom.any() {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.input_has_bom",
            "Input file {label} has {bom} BOM.",
            label = label,
            bom = bom.name()
        ));
    }
    apply_assumption(&mut r.f);
    if r.f.add_bom || (r.f.keep_bom && r.f.bomtype.any()) {
        let (bytes, name): (&[u8], &str) = match (r.f.keep_utf16, r.f.bomtype) {
            (true, Bom::Utf16Le) => (b"\xff\xfe", "UTF-16LE"),
            (true, Bom::Utf16Be) => (b"\xfe\xff", "UTF-16BE"),
            (_, Bom::Gb18030) => (b"\x84\x31\x95\x33", "GB18030"),
            _ => (b"\xef\xbb\xbf", "UTF-8"),
        };
        out.extend_from_slice(bytes);
        if r.f.verbose > 1 {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.writing_bom",
                "Writing {name} BOM.",
                name = name
            ));
        }
    }
    skip
}

// ---------------------------------------------------------------------------
// Messages.
// ---------------------------------------------------------------------------

/// upstream `print_format`: input/output encodings for UTF-16 files.
fn formats(f: &Flags) -> (&'static str, &'static str) {
    if !f.bomtype.utf16() {
        return ("", "");
    }
    let input = f.bomtype.name();
    let output = if f.keep_utf16 { input } else { "UTF-8" };
    (input, output)
}

fn print_messages(r: &mut Run, infile: &str, outfile: Option<&str>, conversion_error: bool) {
    let st = r.f.status;
    if st & NO_REGFILE != 0 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_not_regular",
            "Skipping {infile}, not a regular file.",
            infile = infile
        ));
    } else if st & OUTPUTFILE_SYMLINK != 0 {
        match outfile {
            Some(out) => r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.skip_output_symlink",
                "Skipping {infile}, output file {out} is a symbolic link.",
                infile = infile,
                out = out
            )),
            None => r.msg(&tr!(
                r.ctx,
                "command.dos2unix.report.skip_symlink",
                "Skipping symbolic link {infile}.",
                infile = infile
            )),
        }
    } else if st & INPUT_TARGET_NO_REGFILE != 0 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_symlink_target_not_regular",
            "Skipping symbolic link {infile}, target is not a regular file.",
            infile = infile
        ));
    } else if st & OUTPUT_TARGET_NO_REGFILE != 0 && outfile.is_some() {
        let out = outfile.unwrap_or_default();
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_target_not_regular",
            "Skipping {infile}, target of symbolic link {out} is not a regular file.",
            infile = infile,
            out = out
        ));
    } else if st & BINARY_FILE != 0 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_binary",
            "Skipping binary file {infile}",
            infile = infile
        ));
    } else if st & WRONG_CODEPAGE != 0 {
        let cp = r.f.conv_mode;
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.error.codepage_unsupported",
            "code page {cp} is not supported.",
            cp = cp
        ));
    } else if st & UNICODE_CONVERSION_ERROR != 0 {
        let line = r.f.line_nr;
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_utf16_error",
            "Skipping UTF-16 file {infile}, an UTF-16 conversion error occurred on line {line}.",
            infile = infile,
            line = line
        ));
    } else if !conversion_error {
        let (informat, outformat) = formats(&r.f);
        let target = match r.f.from_to {
            FromTo::Dos2Unix | FromTo::Mac2Unix => "Unix",
            FromTo::Unix2Mac => "Mac",
            FromTo::Unix2Dos => "DOS",
        };
        let text = match (informat.is_empty(), outfile) {
            (true, Some(out)) => {
                format!("converting file {infile} to file {out} in {target} format...")
            }
            (true, None) => format!("converting file {infile} to {target} format..."),
            (false, Some(out)) => format!(
                "converting {informat} file {infile} to {outformat} file {out} in {target} format..."
            ),
            (false, None) => format!(
                "converting {informat} file {infile} to {outformat} {target} format..."
            ),
        };
        r.msg(&text);
    } else {
        match outfile {
            Some(out) => r.msg(&tr!(
                r.ctx,
                "command.dos2unix.error.convert_problems_to",
                "problems converting file {infile} to file {out}",
                infile = infile,
                out = out
            )),
            None => r.msg(&tr!(
                r.ctx,
                "command.dos2unix.error.convert_problems",
                "problems converting file {infile}",
                infile = infile
            )),
        }
    }
}

fn print_messages_stdio(r: &mut Run) {
    let st = r.f.status;
    if st & BINARY_FILE != 0 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_binary_stdin",
            "Skipping binary file stdin"
        ));
    } else if st & WRONG_CODEPAGE != 0 {
        let cp = r.f.conv_mode;
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.error.codepage_unsupported",
            "code page {cp} is not supported.",
            cp = cp
        ));
    } else if st & UNICODE_CONVERSION_ERROR != 0 {
        let line = r.f.line_nr;
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_utf16_error_stdin",
            "Skipping UTF-16 file stdin, an UTF-16 conversion error occurred on line {line}.",
            line = line
        ));
    }
}

fn print_messages_info(r: &mut Run, infile: &str) {
    if r.f.verbose == 0 {
        return;
    }
    if r.f.status & NO_REGFILE != 0 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_not_regular",
            "Skipping {infile}, not a regular file.",
            infile = infile
        ));
    } else if r.f.status & INPUT_TARGET_NO_REGFILE != 0 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.skip_symlink_target_not_regular",
            "Skipping symbolic link {infile}, target is not a regular file.",
            infile = infile
        ));
    }
}

// ---------------------------------------------------------------------------
// File-system helpers.
// ---------------------------------------------------------------------------

/// The errno value upstream returns as its exit status.
fn errno_of(e: &io::Error) -> u32 {
    match e.kind() {
        io::ErrorKind::NotFound => 2,
        io::ErrorKind::PermissionDenied => 13,
        io::ErrorKind::AlreadyExists => 17,
        io::ErrorKind::NotADirectory => 20,
        io::ErrorKind::IsADirectory => 21,
        io::ErrorKind::InvalidInput => 22,
        _ => match e.raw_os_error() {
            Some(32 | 33) => 13,
            _ => 5,
        },
    }
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// upstream `regfile (path, allowSymlinks=1)`.
fn regfile(r: &mut Run, operand: &str) -> bool {
    match fs::symlink_metadata(r.resolve(operand)) {
        Ok(m) => m.is_file() || m.file_type().is_symlink(),
        Err(e) => {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    &r.ctx,
                    "command.dos2unix.error.file_reason",
                    "{file}: {reason}",
                    file = operand,
                    reason = fsutil::reason(&e)
                ));
            }
            false
        }
    }
}

/// upstream `regfile_target`: the link's target is a regular file.
fn regfile_target(r: &mut Run, operand: &str) -> bool {
    match fs::metadata(r.resolve(operand)) {
        Ok(m) => m.is_file(),
        Err(e) => {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    &r.ctx,
                    "command.dos2unix.error.file_reason",
                    "{file}: {reason}",
                    file = operand,
                    reason = fsutil::reason(&e)
                ));
            }
            false
        }
    }
}

/// `MakeTempFileFrom`: a fresh `d2utmpXXXXXX` beside the target.
fn make_temp(target: &Path) -> io::Result<(PathBuf, fs::File)> {
    use std::time::{SystemTime, UNIX_EPOCH};
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let dir = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ (u64::from(std::process::id()) << 32);
    for _ in 0..100 {
        let mut name = String::from("d2utmp");
        for _ in 0..6 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            name.push(ALPHABET[(seed % ALPHABET.len() as u64) as usize] as char);
        }
        let path = dir.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// POSIX rename: replaces the destination even when it is read-only.
// set_readonly(false) clears FILE_ATTRIBUTE_READONLY on Windows; the
// Unix "world-writable" concern of the lint does not apply.
#[allow(clippy::permissions_set_readonly_false)]
fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            let Ok(meta) = fs::symlink_metadata(to) else {
                return Err(e);
            };
            let mut perms = meta.permissions();
            if !perms.readonly() {
                return Err(e);
            }
            perms.set_readonly(false);
            fs::set_permissions(to, perms)?;
            fs::rename(from, to)
        }
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// The three conversion drivers and info mode.
// ---------------------------------------------------------------------------

/// After `convert`: a UTF-16 conversion error fails the file and, for
/// files, sets the error status (when not quiet).
fn conversion_outcome(r: &mut Run, ok: bool, count_error: bool) -> bool {
    if r.f.bomtype.utf16() && r.f.status & UNICODE_CONVERSION_ERROR != 0 {
        if count_error && r.f.error == 0 {
            r.f.error = 1;
        }
        return false;
    }
    ok
}

/// upstream `ConvertNewFile` (old-file mode passes the same name twice).
fn convert_new_file(r: &mut Run, infile: &str, outfile: &str) -> bool {
    r.f.status = 0;
    let rin = r.resolve(infile);
    let rout = r.resolve(outfile);
    if is_symlink(&rout) && r.f.follow == Symlinks::Skip {
        r.f.status |= OUTPUTFILE_SYMLINK;
        return false;
    }
    if !regfile(r, infile) {
        r.f.status |= NO_REGFILE;
        return false;
    }
    if is_symlink(&rin) && !regfile_target(r, infile) {
        r.f.status |= INPUT_TARGET_NO_REGFILE;
        return false;
    }
    if is_symlink(&rout) && r.f.follow == Symlinks::Follow && !regfile_target(r, outfile) {
        r.f.status |= OUTPUT_TARGET_NO_REGFILE;
        if r.f.error == 0 {
            r.f.error = 1;
        }
        return false;
    }
    let meta = match fs::metadata(&rin) {
        Ok(m) => m,
        Err(e) => {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.file_reason",
                    "{file}: {reason}",
                    file = infile,
                    reason = fsutil::reason(&e)
                ));
            }
            return false;
        }
    };
    let data = match fs::read(&rin) {
        Ok(d) => d,
        Err(e) => {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.file_reason",
                    "{file}: {reason}",
                    file = infile,
                    reason = fsutil::reason(&e)
                ));
            }
            return false;
        }
    };

    let mut ok = true;
    let mut target = rout.clone();
    let mut resolved_link = false;
    if is_symlink(&rout) && r.f.follow == Symlinks::Follow {
        match fs::read_link(&rout) {
            Ok(t) => {
                target = if t.is_absolute() {
                    t
                } else {
                    rout.parent().map_or_else(|| t.clone(), |p| p.join(&t))
                };
                resolved_link = true;
            }
            Err(_) => {
                if r.f.verbose > 0 {
                    r.msg(&tr!(
                        r.ctx,
                        "command.dos2unix.error.resolve_symlink",
                        "problems resolving symbolic link '{outfile}'",
                        outfile = outfile
                    ));
                }
                ok = false;
            }
        }
    }

    let mut temp = None;
    if ok {
        match make_temp(&target) {
            Ok(t) => temp = Some(t),
            Err(e) => {
                if r.f.verbose > 0 {
                    r.f.error = errno_of(&e);
                    r.msg(&tr!(
                        r.ctx,
                        "command.dos2unix.error.temp_open_failed",
                        "Failed to open temporary output file: {reason}",
                        reason = fsutil::reason(&e)
                    ));
                }
                ok = false;
            }
        }
    }

    let mut out = Vec::new();
    if ok {
        let skip = check_unicode(r, &data, infile, &mut out);
        let converted = convert(r, &data[skip..], &mut out);
        let count = r.f.verbose > 0;
        ok = conversion_outcome(r, converted, count);
    }

    let temp_path = temp.as_ref().map(|(p, _)| p.clone());
    if let Some((path, mut file)) = temp {
        if let Err(e) = file.write_all(&out).and_then(|_| file.flush()) {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.temp_write_failed",
                    "Failed to write to temporary output file {file}: {reason}",
                    file = path.display(),
                    reason = fsutil::reason(&e)
                ));
            }
            ok = false;
        }
        if ok && r.f.keep_date {
            let mut times = fs::FileTimes::new();
            if let Ok(a) = meta.accessed() {
                times = times.set_accessed(a);
            }
            if let Ok(m) = meta.modified() {
                times = times.set_modified(m);
            }
            if let Err(e) = file.set_times(times) {
                if r.f.verbose > 0 {
                    r.f.error = errno_of(&e);
                    r.msg(&tr!(
                        r.ctx,
                        "command.dos2unix.error.file_reason",
                        "{file}: {reason}",
                        file = path.display(),
                        reason = fsutil::reason(&e)
                    ));
                }
                ok = false;
            }
        }
    }

    let Some(temp_path) = temp_path else {
        return false;
    };
    if ok && meta.permissions().readonly() {
        // chmod (TempPath, StatBuf.st_mode): the output keeps the input's
        // owner-write bit, i.e. its read-only attribute.
        let result = fs::metadata(&temp_path).and_then(|m| {
            let mut perms = m.permissions();
            perms.set_readonly(true);
            fs::set_permissions(&temp_path, perms)
        });
        if let Err(e) = result {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.temp_chmod_failed",
                    "Failed to change the permissions of temporary output file {file}: {reason}",
                    file = temp_path.display(),
                    reason = fsutil::reason(&e)
                ));
            }
            ok = false;
        }
    }
    if !ok {
        if let Err(e) = fs::remove_file(&temp_path) {
            if e.kind() != io::ErrorKind::NotFound && r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.file_reason",
                    "{file}: {reason}",
                    file = temp_path.display(),
                    reason = fsutil::reason(&e)
                ));
            }
        }
        return false;
    }
    if let Err(e) = replace_file(&temp_path, &target) {
        if r.f.verbose > 0 {
            r.f.error = errno_of(&e);
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.error.rename_failed",
                "problems renaming '{from}' to '{to}': {reason}",
                from = temp_path.display(),
                to = target.display(),
                reason = fsutil::reason(&e)
            ));
            if resolved_link {
                let _ = writeln!(
                    r.io.stderr,
                    "{}",
                    tr!(
                        r.ctx,
                        "command.dos2unix.error.rename_failed_link_note",
                        "          which is the target of symbolic link '{outfile}'",
                        outfile = outfile
                    )
                );
            }
            let _ = writeln!(
                r.io.stderr,
                "{}",
                tr!(
                    r.ctx,
                    "command.dos2unix.error.rename_failed_remains",
                    "          output file remains in '{file}'",
                    file = temp_path.display()
                )
            );
        }
        return false;
    }
    true
}

/// upstream `ConvertToStdout` (`-O`).
fn convert_to_stdout(r: &mut Run, infile: &str) -> bool {
    r.f.status = 0;
    let rin = r.resolve(infile);
    if !regfile(r, infile) {
        r.f.status |= NO_REGFILE;
        return false;
    }
    if is_symlink(&rin) && !regfile_target(r, infile) {
        r.f.status |= INPUT_TARGET_NO_REGFILE;
        return false;
    }
    let data = match fs::read(&rin) {
        Ok(d) => d,
        Err(e) => {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.file_reason",
                    "{file}: {reason}",
                    file = infile,
                    reason = fsutil::reason(&e)
                ));
            }
            return false;
        }
    };
    let mut out = Vec::new();
    let skip = check_unicode(r, &data, infile, &mut out);
    let converted = convert(r, &data[skip..], &mut out);
    let _ = r.io.stdout.write_all(&out);
    conversion_outcome(r, converted, true)
}

/// upstream `ConvertStdio`.
fn convert_stdio(r: &mut Run) -> bool {
    r.f.new_file = true;
    r.f.keep_date = false;
    let mut data = Vec::new();
    if let Err(e) = r.io.stdin.read_to_end(&mut data) {
        r.f.error = errno_of(&e);
        if r.f.verbose > 0 {
            r.msg(&tr!(
                r.ctx,
                "command.dos2unix.error.stdin_read_failed",
                "can not read from input file: {reason}",
                reason = fsutil::reason(&e)
            ));
        }
        return false;
    }
    let mut out = Vec::new();
    let skip = check_unicode(r, &data, "stdin", &mut out);
    let converted = convert(r, &data[skip..], &mut out);
    let _ = r.io.stdout.write_all(&out);
    converted
}

/// upstream `printInfo`.
fn print_info(r: &mut Run, filename: &str, bom: Bom, counts: (u32, u32, u32), last_eol: u32) {
    let (lb_dos, lb_unix, lb_mac) = counts;
    let fi = r.f.file_info;
    if fi & INFO_CONVERT != 0 {
        let skip_eol = |want: u32| !r.f.add_eol || last_eol == want;
        let unconvertible = match r.f.from_to {
            FromTo::Dos2Unix => lb_dos == 0 && skip_eol(INFO_UNIX),
            FromTo::Unix2Dos => lb_unix == 0 && skip_eol(INFO_DOS),
            FromTo::Unix2Mac => lb_unix == 0 && skip_eol(INFO_MAC),
            FromTo::Mac2Unix => lb_mac == 0 && skip_eol(INFO_UNIX),
        };
        if unconvertible || (!r.f.force && r.f.status & BINARY_FILE != 0) {
            return;
        }
    }
    let eol_column = (r.f.add_eol && fi & INFO_CONVERT == 0) || fi & INFO_EOL != 0;
    let terminator: &[u8] = if fi & INFO_PRINT0 != 0 { b"\0" } else { b"\n" };
    let mut line = String::new();
    if fi & INFO_HEADER != 0 && !r.f.header_done {
        if fi & INFO_DOS != 0 {
            line.push_str("     DOS");
        }
        if fi & INFO_UNIX != 0 {
            line.push_str("    UNIX");
        }
        if fi & INFO_MAC != 0 {
            line.push_str("     MAC");
        }
        if fi & INFO_BOM != 0 {
            line.push_str("  BOM     ");
        }
        if fi & INFO_TEXT != 0 {
            line.push_str("  TXTBIN");
        }
        if eol_column {
            line.push_str(" LASTLN");
        }
        if !filename.is_empty() {
            if fi & INFO_DEFAULT != 0 || fi & INFO_EOL != 0 {
                line.push_str("  ");
            }
            line.push_str("FILE");
        }
        let _ = r.io.stdout.write_all(line.as_bytes());
        let _ = r.io.stdout.write_all(terminator);
        r.f.header_done = true;
        line.clear();
    }
    let eol = match last_eol {
        INFO_DOS => "dos  ",
        INFO_UNIX => "unix ",
        INFO_MAC => "mac  ",
        _ => "noeol",
    };
    if fi & INFO_DOS != 0 {
        line.push_str(&format!("  {lb_dos:6}"));
    }
    if fi & INFO_UNIX != 0 {
        line.push_str(&format!("  {lb_unix:6}"));
    }
    if fi & INFO_MAC != 0 {
        line.push_str(&format!("  {lb_mac:6}"));
    }
    if fi & INFO_BOM != 0 {
        line.push_str(match bom {
            Bom::Utf16Le => "  UTF-16LE",
            Bom::Utf16Be => "  UTF-16BE",
            Bom::Utf8 => "  UTF-8   ",
            Bom::Gb18030 => "  GB18030 ",
            Bom::Mbs => "  no_bom  ",
        });
    }
    if fi & INFO_TEXT != 0 {
        line.push_str(if r.f.status & BINARY_FILE != 0 {
            "  binary"
        } else {
            "  text  "
        });
    }
    if eol_column {
        line.push_str(&format!(" {eol} "));
    }
    if !filename.is_empty() {
        let shown = if fi & INFO_NOPATH != 0 {
            filename
                .rfind('/')
                .or_else(|| filename.rfind('\\'))
                .map_or(filename, |i| &filename[i + 1..])
        } else {
            filename
        };
        if fi & INFO_DEFAULT != 0 || fi & INFO_EOL != 0 {
            line.push_str("  ");
        }
        line.push_str(shown);
    }
    let _ = r.io.stdout.write_all(line.as_bytes());
    let _ = r.io.stdout.write_all(terminator);
}

/// upstream `FileInfo` / `FileInfoW` over the input after its BOM.
fn file_info(r: &mut Run, body: &[u8], filename: &str, bom_orig: Bom) {
    r.f.status = 0;
    let wide = match r.f.bomtype {
        Bom::Utf16Le => Some(true),
        Bom::Utf16Be => Some(false),
        _ => None,
    };
    let u = Units { bytes: body, wide };
    let (mut lb_dos, mut lb_unix, mut lb_mac) = (0u32, 0u32, 0u32);
    let mut last_eol = 0u32;
    let mut prev = 0u32;
    for i in 0..u.len() {
        let c = u.get(i);
        if binary_char(i64::from(c)) {
            r.f.status |= BINARY_FILE;
        }
        if c != LF {
            prev = c;
            if c == CR {
                lb_mac += 1;
                last_eol = INFO_MAC;
            } else {
                last_eol = 0;
            }
        } else {
            if prev == CR {
                lb_dos += 1;
                lb_mac -= 1;
                last_eol = INFO_DOS;
                prev = c;
                continue;
            }
            prev = c;
            lb_unix += 1;
            last_eol = INFO_UNIX;
        }
    }
    print_info(r, filename, bom_orig, (lb_dos, lb_unix, lb_mac), last_eol);
}

/// upstream `check_unicode_info`: BOM of the file (reported as-is) plus
/// the -ul/-ub assumption for the counting.
fn check_unicode_info(r: &mut Run, data: &[u8]) -> (Bom, usize) {
    assume_encoding_messages(r);
    let (bom, skip) = read_bom(data);
    r.f.bomtype = bom;
    apply_assumption(&mut r.f);
    (bom, skip)
}

/// upstream `GetFileInfo`.
fn get_file_info(r: &mut Run, infile: &str) {
    r.f.status = 0;
    let rin = r.resolve(infile);
    if !regfile(r, infile) {
        r.f.status |= NO_REGFILE;
        return;
    }
    if is_symlink(&rin) && !regfile_target(r, infile) {
        r.f.status |= INPUT_TARGET_NO_REGFILE;
        return;
    }
    let data = match fs::read(&rin) {
        Ok(d) => d,
        Err(e) => {
            if r.f.verbose > 0 {
                r.f.error = errno_of(&e);
                r.msg(&tr!(
                    r.ctx,
                    "command.dos2unix.error.file_reason",
                    "{file}: {reason}",
                    file = infile,
                    reason = fsutil::reason(&e)
                ));
            }
            return;
        }
    };
    let (bom, skip) = check_unicode_info(r, &data);
    file_info(r, &data[skip..], infile, bom);
}

/// upstream `GetFileInfoStdio`.
fn get_file_info_stdio(r: &mut Run) {
    r.f.status = 0;
    let mut data = Vec::new();
    if let Err(e) = r.io.stdin.read_to_end(&mut data) {
        r.f.error = errno_of(&e);
        return;
    }
    let (bom, skip) = check_unicode_info(r, &data);
    file_info(r, &data[skip..], "", bom);
}

// ---------------------------------------------------------------------------
// Option loop (parse_options).
// ---------------------------------------------------------------------------

/// upstream `get_info_options`; Err(flag) for a wrong flag.
fn get_info_options(flags: &str, f: &mut Flags) -> Result<(), char> {
    if flags.is_empty() {
        f.file_info |= INFO_DEFAULT;
        return Ok(());
    }
    let mut default_info = true;
    for c in flags.chars() {
        match c {
            '0' => f.file_info |= INFO_PRINT0,
            'd' => {
                f.file_info |= INFO_DOS;
                default_info = false;
            }
            'u' => {
                f.file_info |= INFO_UNIX;
                default_info = false;
            }
            'm' => {
                f.file_info |= INFO_MAC;
                default_info = false;
            }
            'b' => {
                f.file_info |= INFO_BOM;
                default_info = false;
            }
            't' => {
                f.file_info |= INFO_TEXT;
                default_info = false;
            }
            'e' => {
                f.file_info |= INFO_EOL;
                default_info = false;
            }
            'c' => {
                f.file_info |= INFO_CONVERT;
                default_info = false;
            }
            'h' => f.file_info |= INFO_HEADER,
            'p' => f.file_info |= INFO_NOPATH,
            other => return Err(other),
        }
    }
    if default_info {
        f.file_info |= INFO_DEFAULT;
    }
    Ok(())
}

/// The console's output code page (`query_con_codepage`, Windows build).
#[cfg(windows)]
fn query_con_codepage() -> u32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleOutputCP() -> u32;
    }
    unsafe { GetConsoleOutputCP() }
}

#[cfg(not(windows))]
fn query_con_codepage() -> u32 {
    0
}

fn set_iso_mode(r: &mut Run) {
    let cp = query_con_codepage();
    r.f.conv_mode = cp;
    if r.f.verbose > 0 {
        r.msg(&tr!(
            r.ctx,
            "command.dos2unix.report.active_codepage",
            "active code page: {cp}",
            cp = cp
        ));
    }
    if cp < 2 {
        r.f.conv_mode = CONV_437;
    }
}

/// Windows shells hand wildcards through unexpanded: expand file operands
/// the way upstream's Windows build globs its argv.
fn expand_operands(ctx: &Ctx, args: &[OsString]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    for a in args {
        let s = a.to_string_lossy().into_owned();
        if !s.starts_with('-') && glob::contains_wildcard(&s) {
            if let Some(files) = glob::glob_expand_in(ctx, &s) {
                if !files.is_empty() {
                    out.extend(files);
                    continue;
                }
            }
        }
        out.push(s);
    }
    out
}

fn parse_and_run(r: &mut Run, argv: &[String]) -> u32 {
    let mut idx = 0usize;
    let mut should_exit = false;
    let mut can_switch = true;
    let mut process_options = true;
    let prog = r.prog.to_string();
    let family = r.family;
    while idx < argv.len() && !should_exit {
        let arg = argv[idx].as_str();
        if arg.starts_with('-') && process_options {
            match arg {
                "--" => process_options = false,
                "-h" | "--help" => {
                    let _ =
                        r.io.stdout
                            .write_all(usage_text(r.ctx, &prog, family).as_bytes());
                    return r.f.error;
                }
                "-b" | "--keep-bom" => r.f.keep_bom = true,
                "-k" | "--keepdate" => r.f.keep_date = true,
                "-e" | "--add-eol" => r.f.add_eol = true,
                "--no-add-eol" => r.f.add_eol = false,
                "-f" | "--force" => r.f.force = true,
                // Ownership is not modelled on Windows: accepted no-ops.
                "--allow-chown" | "--no-allow-chown" => {}
                "-s" | "--safe" => r.f.force = false,
                "-q" | "--quiet" => r.f.verbose = 0,
                "-v" | "--verbose" => r.f.verbose = 2,
                "-l" | "--newline" => r.f.new_line = true,
                "-m" | "--add-bom" => r.f.add_bom = true,
                "-r" | "--remove-bom" => {
                    r.f.keep_bom = false;
                    r.f.add_bom = false;
                }
                "-S" | "--skip-symlink" => r.f.follow = Symlinks::Skip,
                "-F" | "--follow-symlink" => r.f.follow = Symlinks::Follow,
                "-R" | "--replace-symlink" => r.f.follow = Symlinks::Replace,
                "-V" | "--version" => {
                    let _ = r.io.stdout.write_all(version_text(r.ctx, &prog).as_bytes());
                    return r.f.error;
                }
                "-L" | "--license" => {
                    let _ =
                        r.io.stdout
                            .write_all(license_text(r.ctx, family).as_bytes());
                    return r.f.error;
                }
                "-ascii" => {
                    r.f.conv_mode = CONV_ASCII;
                    r.f.keep_utf16 = false;
                }
                "-7" => r.f.conv_mode = CONV_7BIT,
                "-iso" => set_iso_mode(r),
                "-437" => r.f.conv_mode = 437,
                "-850" => r.f.conv_mode = 850,
                "-860" => r.f.conv_mode = 860,
                "-863" => r.f.conv_mode = 863,
                "-865" => r.f.conv_mode = 865,
                "-1252" => r.f.conv_mode = 1252,
                "-u" | "--keep-utf16" => r.f.keep_utf16 = true,
                "-ul" | "--assume-utf16le" => r.f.conv_mode = CONV_UTF16LE,
                "-ub" | "--assume-utf16be" => r.f.conv_mode = CONV_UTF16BE,
                "--info" => r.f.file_info |= INFO_DEFAULT,
                "-c" | "--convmode" => {
                    if idx + 1 < argv.len() {
                        idx += 1;
                        let mode = argv[idx].to_ascii_lowercase();
                        match mode.as_str() {
                            "ascii" => {
                                r.f.conv_mode = CONV_ASCII;
                                r.f.keep_utf16 = false;
                            }
                            "7bit" => r.f.conv_mode = CONV_7BIT,
                            "iso" => set_iso_mode(r),
                            "mac" => {
                                r.f.from_to = match family {
                                    Family::Dos2Unix => FromTo::Mac2Unix,
                                    Family::Unix2Dos => FromTo::Unix2Mac,
                                };
                            }
                            _ => {
                                let shown = argv[idx].clone();
                                r.msg(&tr!(
                                    r.ctx,
                                    "command.dos2unix.error.invalid_convmode",
                                    "invalid {shown} conversion mode specified",
                                    shown = shown
                                ));
                                r.f.error = 1;
                                should_exit = true;
                                r.f.stdio_mode = false;
                            }
                        }
                    } else {
                        r.msg(&tr!(
                            r.ctx,
                            "command.dos2unix.error.option_requires_argument",
                            "option '{arg}' requires an argument",
                            arg = arg
                        ));
                        r.f.error = 1;
                        should_exit = true;
                        r.f.stdio_mode = false;
                    }
                }
                "-o" | "--oldfile" | "-n" | "--newfile" | "-O" | "--to-stdout" => {
                    if !can_switch {
                        let unpaired = argv[idx - 1].clone();
                        r.msg(&tr!(
                            r.ctx,
                            "command.dos2unix.error.target_not_specified",
                            "target of file {unpaired} not specified in new-file mode",
                            unpaired = unpaired
                        ));
                        r.f.error = 1;
                        should_exit = true;
                        r.f.stdio_mode = false;
                    }
                    match arg {
                        "-o" | "--oldfile" => {
                            r.f.new_file = false;
                            r.f.file_info = 0;
                            r.f.to_stdout = false;
                        }
                        "-n" | "--newfile" => {
                            r.f.new_file = true;
                            r.f.file_info = 0;
                        }
                        _ => {
                            r.f.new_file = false;
                            r.f.to_stdout = true;
                        }
                    }
                }
                _ => {
                    let info = arg
                        .strip_prefix("--info=")
                        .or_else(|| arg.strip_prefix("-i"));
                    match info {
                        Some(flags) => {
                            if let Err(c) = get_info_options(flags, &mut r.f) {
                                r.msg(&tr!(
                                    r.ctx,
                                    "command.dos2unix.error.wrong_info_flag",
                                    "wrong flag '{c}' for option -i or --info",
                                    c = c
                                ));
                                return 1;
                            }
                        }
                        None => {
                            let _ =
                                r.io.stdout
                                    .write_all(usage_text(r.ctx, &prog, family).as_bytes());
                            should_exit = true;
                            r.f.error = 1;
                            r.f.stdio_mode = false;
                        }
                    }
                }
            }
        } else {
            r.f.stdio_mode = false;
            if r.f.new_file {
                if can_switch {
                    can_switch = false;
                } else {
                    let (infile, outfile) = (argv[idx - 1].clone(), argv[idx].clone());
                    let ok = convert_new_file(r, &infile, &outfile);
                    if r.f.verbose > 0 {
                        print_messages(r, &infile, Some(&outfile), !ok);
                    }
                    can_switch = true;
                }
            } else if r.f.file_info != 0 {
                let infile = argv[idx].clone();
                get_file_info(r, &infile);
                print_messages_info(r, &infile);
            } else {
                let infile = argv[idx].clone();
                let ok = if r.f.to_stdout {
                    convert_to_stdout(r, &infile)
                } else {
                    convert_new_file(r, &infile, &infile)
                };
                if r.f.verbose > 0 {
                    print_messages(r, &infile, None, !ok);
                }
            }
        }
        idx += 1;
    }

    if r.f.stdio_mode {
        if r.f.file_info != 0 {
            get_file_info_stdio(r);
            print_messages_info(r, "stdin");
        } else {
            convert_stdio(r);
            if r.f.verbose > 0 {
                print_messages_stdio(r);
            }
        }
    }
    r.f.error
}

fn run_line_endings(
    prog: &str,
    family: Family,
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
) -> CmdResult {
    let argv = expand_operands(ctx, args);
    let mut r = Run {
        prog,
        family,
        io,
        ctx,
        f: Flags::new(family),
    };
    let rc = parse_and_run(&mut r, &argv);
    Ok(rc & 0xff)
}

pub fn dos2unix_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("dos2unix", Family::Dos2Unix, args, io, ctx)
}

pub fn d2u_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("d2u", Family::Dos2Unix, args, io, ctx)
}

pub fn unix2dos_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("unix2dos", Family::Unix2Dos, args, io, ctx)
}

pub fn u2d_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("u2d", Family::Unix2Dos, args, io, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    type Cmd = fn(&[OsString], &mut Io, &Ctx) -> CmdResult;

    struct Out {
        rc: u32,
        out: Vec<u8>,
        err: String,
    }

    fn run_bytes(sc: &ScratchCtx, cmd: Cmd, args: &[&str], stdin: &[u8]) -> Out {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        io.input = std::io::Cursor::new(stdin.to_vec());
        let rc = {
            let mut sio = io.split();
            cmd(&owned, &mut sio, &sc.ctx()).unwrap()
        };
        Out {
            rc,
            out: io.output.clone(),
            err: io.err(),
        }
    }

    fn d2u(args: &[&str], stdin: &[u8]) -> Out {
        let sc = ScratchCtx::new("d2u-stdin");
        run_bytes(&sc, dos2unix_cmd, args, stdin)
    }

    fn u2d(args: &[&str], stdin: &[u8]) -> Out {
        let sc = ScratchCtx::new("u2d-stdin");
        run_bytes(&sc, unix2dos_cmd, args, stdin)
    }

    /// Result of one fixture run: rc, streams, and the resulting f/g bytes.
    /// The two scratch dirs are read before they are dropped.
    struct Fixture {
        rc: u32,
        out: Vec<u8>,
        err: String,
        f: Option<Vec<u8>>,
        g: Option<Vec<u8>>,
    }

    fn run_fixture(cmd: Cmd, args: &[&str], f: &[u8], g: &[u8], stdin: &[u8]) -> Fixture {
        let sc = ScratchCtx::new("alias-eq");
        if !f.is_empty() {
            std::fs::write(sc.path("f"), f).unwrap();
        }
        if !g.is_empty() {
            std::fs::write(sc.path("g"), g).unwrap();
        }
        let o = run_bytes(&sc, cmd, args, stdin);
        Fixture {
            rc: o.rc,
            out: o.out,
            err: o.err,
            f: std::fs::read(sc.path("f")).ok(),
            g: std::fs::read(sc.path("g")).ok(),
        }
    }

    /// The alias and its sibling must differ only in the program name: rc and
    /// stdout byte-equal, stderr equal once the sibling's `name:` prefix
    /// becomes the alias's, and identical resulting files.
    fn assert_alias_eq(a: &Fixture, b: &Fixture, alias: &str, sib: &str, args: &[&str]) {
        assert_eq!(a.rc, b.rc, "rc differs for {args:?}");
        assert_eq!(a.out, b.out, "stdout differs for {args:?}");
        assert_eq!(a.f, b.f, "file f differs for {args:?}");
        assert_eq!(a.g, b.g, "file g differs for {args:?}");
        let norm_sib = b.err.replace(&format!("{sib}: "), "NAME: ");
        let norm_alias = a.err.replace(&format!("{alias}: "), "NAME: ");
        assert_eq!(norm_alias, norm_sib, "stderr text differs for {args:?}");
    }

    #[test]
    fn stdin_conversions_match_the_oracle() {
        let o = d2u(&[], b"a\r\nb\r\n");
        assert_eq!(
            (o.rc, o.out.as_slice(), o.err.as_str()),
            (0, &b"a\nb\n"[..], "")
        );
        let o = d2u(&["-v"], b"a\r\nb\r\n");
        assert_eq!(o.err, "dos2unix: Converted 2 out of 2 line breaks.\n");
        assert_eq!(d2u(&["-e"], b"a\r\nb\r\nc").out, b"a\nb\nc\n");
        assert_eq!(d2u(&["-l"], b"a\r\nb\r\n").out, b"a\n\nb\n\n");
        assert_eq!(d2u(&[], b"a\rb\r\nc\n").out, b"a\rb\nc\n");
        let o = d2u(&["-c", "mac", "-v"], b"a\rb\r\nc\n");
        assert_eq!(o.out, b"a\nb\r\nc\n");
        assert_eq!(o.err, "dos2unix: Converted 1 out of 3 line breaks.\n");
        assert_eq!(d2u(&["-l", "-c", "mac"], b"a\rb\r").out, b"a\n\nb\n\n");
        assert_eq!(d2u(&[], b"a\r\r\n").out, b"a\r\n");
        let o = u2d(&["-v"], b"a\nb\r\nc\n");
        assert_eq!(o.out, b"a\r\nb\r\nc\r\n");
        assert_eq!(o.err, "unix2dos: Converted 2 out of 3 line breaks.\n");
        let o = u2d(&["-e", "-v"], b"a\nb\r\nc");
        assert_eq!(o.out, b"a\r\nb\r\nc\r\n");
        assert_eq!(
            o.err,
            "unix2dos: Added line break to last line.\nunix2dos: Converted 1 out of 2 line breaks.\n"
        );
        assert_eq!(u2d(&["-l"], b"a\nb\r\nc\n").out, b"a\r\n\r\nb\r\nc\r\n\r\n");
        assert_eq!(
            u2d(&["-c", "mac"], b"a\nb\r\nc\rd\n").out,
            b"a\rb\r\nc\rd\r"
        );
        assert_eq!(u2d(&["-l", "-c", "mac"], b"a\nb\n").out, b"a\r\rb\r\r");
        assert_eq!(u2d(&[], b"a\r").out, b"a\r");
        let o = d2u(&["-v"], b"x");
        assert_eq!(
            (o.out.as_slice(), o.err.as_str()),
            (&b"x"[..], "dos2unix: Converted 0 out of 0 line breaks.\n")
        );
    }

    #[test]
    fn binary_input_is_skipped_after_partial_output() {
        let o = d2u(&[], b"abc\x01");
        assert_eq!(o.rc, 1);
        assert_eq!(o.out, b"ab");
        assert_eq!(
            o.err,
            "dos2unix: Binary symbol 0x01 found at line 1\ndos2unix: Skipping binary file stdin\n"
        );
        let o = d2u(&["-q"], b"a\x01b\r\n");
        assert_eq!((o.rc, o.err.as_str()), (0, ""));
        assert_eq!(d2u(&["-f"], b"a\x01b\r\n").out, b"a\x01b\n");
        let o = u2d(&[], b"ab\nc\x01");
        assert_eq!(o.out, b"ab\r\nc");
        assert!(o
            .err
            .starts_with("unix2dos: Binary symbol 0x01 found at line 2\n"));
        // Upstream 7.5.4 reads EOF as a binary symbol on an empty input.
        let o = d2u(&[], b"");
        assert_eq!(o.rc, 1);
        assert_eq!(
            o.err,
            "dos2unix: Binary symbol 0xFFFFFFFF found at line 1\ndos2unix: Skipping binary file stdin\n"
        );
        let o = u2d(&["-v"], b"");
        assert_eq!(
            (o.rc, o.err.as_str()),
            (0, "unix2dos: Converted 0 out of 0 line breaks.\n")
        );
    }

    #[test]
    fn byte_order_marks() {
        assert_eq!(d2u(&[], b"\xef\xbb\xbfa\r\n").out, b"a\n");
        let o = d2u(&["-v", "-b"], b"\xef\xbb\xbfa\r\n");
        assert_eq!(o.out, b"\xef\xbb\xbfa\n");
        assert_eq!(
            o.err,
            "dos2unix: Input file stdin has UTF-8 BOM.\ndos2unix: Writing UTF-8 BOM.\n\
             dos2unix: Converted 1 out of 1 line breaks.\n"
        );
        assert_eq!(d2u(&["-m"], b"a\r\n").out, b"\xef\xbb\xbfa\n");
        assert_eq!(d2u(&["-r", "-b", "-m"], b"a\r\n").out, b"\xef\xbb\xbfa\n");
        assert_eq!(u2d(&[], b"\xef\xbb\xbfa\n").out, b"\xef\xbb\xbfa\r\n");
        assert_eq!(u2d(&["-r"], b"\xef\xbb\xbfa\n").out, b"a\r\n");
    }

    #[test]
    fn utf16_input() {
        let o = d2u(&["-v"], b"\xff\xfea\x00\r\x00\n\x00");
        assert_eq!(o.out, b"a\n");
        assert_eq!(
            o.err,
            "dos2unix: Input file stdin has UTF-16LE BOM.\ndos2unix: Converted 1 out of 1 line breaks.\n"
        );
        assert_eq!(
            d2u(&["-u"], b"\xff\xfea\x00\r\x00\n\x00").out,
            b"a\x00\n\x00"
        );
        assert_eq!(
            d2u(&["-b"], b"\xff\xfea\x00\r\x00\n\x00").out,
            b"\xef\xbb\xbfa\n"
        );
        assert_eq!(
            d2u(&["-u", "-m"], b"\xff\xfea\x00\r\x00\n\x00").out,
            b"\xff\xfea\x00\n\x00"
        );
        assert_eq!(d2u(&[], b"\xfe\xff\x00a\x00\r\x00\n").out, b"a\n");
        let o = d2u(&["-ul", "-v"], b"a\x00\r\x00\n\x00");
        assert_eq!(o.out, b"a\n");
        assert_eq!(
            o.err,
            "dos2unix: Assuming UTF-16LE encoding.\ndos2unix: Converted 1 out of 1 line breaks.\n"
        );
        assert_eq!(d2u(&["-ub"], b"\x00a\x00\r\x00\n").out, b"a\n");
        assert_eq!(
            u2d(&["-ul", "-u"], b"a\x00\n\x00").out,
            b"\xff\xfea\x00\r\x00\n\x00"
        );
        // A surrogate pair decodes to one UTF-8 character.
        assert_eq!(
            d2u(&[], b"\xff\xfe=\xd8\x00\xde\r\x00\n\x00").out,
            "\u{1f600}\n".as_bytes()
        );
        let o = d2u(&["-v"], b"\xff\xfe=\xd8a\x00\r\x00\n\x00");
        assert_eq!((o.rc, o.out.as_slice()), (0, &b""[..]));
        assert_eq!(
            o.err,
            "dos2unix: Input file stdin has UTF-16LE BOM.\n\
             dos2unix: error: Invalid surrogate pair. Missing low surrogate.\n\
             dos2unix: Skipping UTF-16 file stdin, an UTF-16 conversion error occurred on line 1.\n"
        );
        // An odd trailing byte and a dangling lead surrogate are dropped.
        assert_eq!(d2u(&[], b"\xff\xfea\x00b").out, b"a");
        assert_eq!(d2u(&[], b"\xff\xfea\x00\x3d\xd8").out, b"a");
        let o = d2u(&["-v"], b"\xff\xfea\x00\x01\x00");
        assert!(o
            .err
            .contains("dos2unix: Binary symbol 0x0001 found at line 1\n"));
    }

    #[test]
    fn code_pages() {
        let o = d2u(&["-437"], b"a\xe9b\r\n");
        assert_eq!(o.out, b"a.b\n");
        assert_eq!(o.err, "dos2unix: using code page 437.\n");
        assert_eq!(d2u(&["-7"], b"a\xe9b\r\n").out, b"a b\n");
        assert_eq!(d2u(&["-c", "7bit"], b"a\xe9b\r\n").out, b"a b\n");
        let o = u2d(&["-1252", "-v"], b"a\xe9b\n");
        assert_eq!(o.out, b"a\xe9b\r\n");
        assert_eq!(
            o.err,
            "unix2dos: using code page 1252.\nunix2dos: Converted 1 out of 1 line breaks.\n"
        );
        // A UTF-8 BOM switches the table off but the notice still prints.
        let o = d2u(&["-437", "-v"], b"\xef\xbb\xbfa\xe9\r\n");
        assert_eq!(o.out, b"a\xe9\n");
        assert!(o.err.contains("dos2unix: using code page 437.\n"));
        assert_eq!(tables::D2U_437[0x80], 0xc7);
        assert_eq!(tables::U2D_437[0xe9], 0x82);
    }

    #[test]
    fn info_mode() {
        assert_eq!(
            d2u(&["-i"], b"a\r\nb\r\nc\nd\re").out,
            b"       2       1       1  no_bom    text  \n"
        );
        assert_eq!(
            d2u(&["-idumbte"], b"a\r\nb\r\nc\nd\re").out,
            b"       2       1       1  no_bom    text   noeol \n"
        );
        assert_eq!(
            d2u(&["-ih"], b"a\r\nb\r\nc\nd\re").out,
            b"     DOS    UNIX     MAC  BOM       TXTBIN\n       2       1       1  no_bom    text  \n"
        );
        assert_eq!(d2u(&["-ic"], b"a\r\nb\r\n").out, b"\n");
        assert_eq!(d2u(&["-ic"], b"a\nb\n").out, b"");
        assert_eq!(u2d(&["-ic"], b"a\nb\n").out, b"\n");
        assert_eq!(d2u(&["-it"], b"a\x01b\r\n").out, b"  binary\n");
        assert_eq!(
            d2u(&["-ib"], b"\xff\xfea\x00\r\x00\n\x00").out,
            b"  UTF-16LE\n"
        );
        assert_eq!(
            d2u(&["-i0"], b"a\r\n").out,
            b"       1       0       0  no_bom    text  \0"
        );
        assert_eq!(
            d2u(&["-e", "-i"], b"a\r\n").out,
            b"       1       0       0  no_bom    text   dos   \n"
        );
        assert_eq!(d2u(&["-ieh"], b"a\r\n").out, b" LASTLN\n dos   \n");
        assert_eq!(d2u(&["-ice"], b"a\r\nb").out, b" noeol \n");
        assert_eq!(d2u(&["-ic", "-e"], b"a\nb").out, b"\n");
        assert_eq!(d2u(&["-ic", "-f"], b"a\x01\r\n").out, b"\n");
        assert_eq!(d2u(&["-ic"], b"a\x01\r\n").out, b"");
        assert_eq!(
            d2u(&["-i", "-ul"], b"a\x00\r\x00\n\x00").out,
            b"       1       0       0  no_bom    text  \n"
        );
        let o = d2u(&["-ix"], b"");
        assert_eq!(
            (o.rc, o.err.as_str()),
            (1, "dos2unix: wrong flag 'x' for option -i or --info\n")
        );
    }

    #[test]
    fn option_errors_and_texts() {
        let sc = ScratchCtx::new("d2u-help-texts");
        let ctx = sc.ctx();
        let o = d2u(&["--bogus"], b"");
        assert_eq!(o.rc, 1);
        assert_eq!(
            String::from_utf8(o.out).unwrap(),
            usage_text(&ctx, "dos2unix", Family::Dos2Unix)
        );
        // No abbreviations: --verb is a wrong option, `-` too.
        assert_eq!(d2u(&["--verb"], b"").rc, 1);
        assert_eq!(d2u(&["-"], b"").rc, 1);
        let o = d2u(&["-c"], b"");
        assert_eq!(
            (o.rc, o.err.as_str()),
            (1, "dos2unix: option '-c' requires an argument\n")
        );
        let o = d2u(&["-c", "bogus"], b"");
        assert_eq!(
            (o.rc, o.err.as_str()),
            (1, "dos2unix: invalid bogus conversion mode specified\n")
        );
        let o = d2u(&["-c", "-v"], b"");
        assert_eq!(o.err, "dos2unix: invalid -v conversion mode specified\n");
        let o = d2u(&["-n", "a", "-o"], b"");
        assert_eq!(
            (o.rc, o.err.as_str()),
            (
                1,
                "dos2unix: target of file a not specified in new-file mode\n"
            )
        );
        let o = d2u(&["-h", "--bogus"], b"");
        assert_eq!(o.rc, 0);
        let o = d2u(&["--bogus", "-h"], b"");
        assert_eq!(o.rc, 1);
        let help = String::from_utf8(d2u(&["--help"], b"").out).unwrap();
        assert!(help.starts_with(
            "Usage: dos2unix [options] [file ...] [-n infile outfile ...]\n --allow-chown"
        ));
        assert!(help.contains(" -r, --remove-bom      remove Byte Order Mark (default)\n"));
        assert!(help.ends_with(" -V, --version         display version number\n"));
        let uhelp = String::from_utf8(u2d(&["-h"], b"").out).unwrap();
        assert!(uhelp.contains(" -b, --keep-bom        keep Byte Order Mark (default)\n"));
        let v = String::from_utf8(d2u(&["-V"], b"").out).unwrap();
        assert!(v.starts_with("dos2unix 7.5.4 (2026-01-30)\nWith Unicode UTF-16 support.\n"));
        assert!(v.ends_with("https://dos2unix.sourceforge.io/\n"));
        let l = String::from_utf8(u2d(&["--license"], b"").out).unwrap();
        assert!(l.starts_with(
            "Copyright (C) 2009-2025 Erwin Waterlander\nCopyright (C) 1994-1995 Benjamin Lin\n"
        ));
        // -o/-O/-n without files still convert stdin.
        assert_eq!(d2u(&["-O"], b"a\r\n").out, b"a\n");
        assert_eq!(d2u(&["-n"], b"a\r\n").out, b"a\n");
    }

    #[test]
    fn files_in_place_new_file_and_stdout() {
        let sc = ScratchCtx::new("d2u-files");
        std::fs::write(sc.path("f"), b"one\r\ntwo\r\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["f"], b"");
        assert_eq!(
            (o.rc, o.err.as_str()),
            (0, "dos2unix: converting file f to Unix format...\n")
        );
        assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"one\ntwo\n");

        std::fs::write(sc.path("f"), b"one\r\ntwo\r\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["-v", "f"], b"");
        assert_eq!(
            o.err,
            "dos2unix: Converted 2 out of 2 line breaks.\ndos2unix: converting file f to Unix format...\n"
        );

        std::fs::write(sc.path("in"), b"one\r\ntwo\r\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["-n", "in", "out"], b"");
        assert_eq!(
            o.err,
            "dos2unix: converting file in to file out in Unix format...\n"
        );
        assert_eq!(std::fs::read(sc.path("in")).unwrap(), b"one\r\ntwo\r\n");
        assert_eq!(std::fs::read(sc.path("out")).unwrap(), b"one\ntwo\n");

        // An unpaired last -n operand is silently ignored.
        let o = run_bytes(&sc, dos2unix_cmd, &["-n", "in"], b"");
        assert_eq!((o.rc, o.err.as_str()), (0, ""));

        let o = run_bytes(&sc, dos2unix_cmd, &["-O", "in"], b"");
        assert_eq!(o.out, b"one\ntwo\n");
        assert_eq!(o.err, "dos2unix: converting file in to Unix format...\n");

        let o = run_bytes(&sc, dos2unix_cmd, &["-q", "-O", "in"], b"");
        assert_eq!((o.out.as_slice(), o.err.as_str()), (&b"one\ntwo\n"[..], ""));

        std::fs::write(sc.path("g"), b"x\r\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["in", "-q", "g"], b"");
        assert_eq!(o.err, "dos2unix: converting file in to Unix format...\n");
        assert_eq!(std::fs::read(sc.path("g")).unwrap(), b"x\n");
    }

    #[test]
    fn missing_directory_binary_and_exit_status() {
        let sc = ScratchCtx::new("d2u-errors");
        let o = run_bytes(&sc, dos2unix_cmd, &["nofile"], b"");
        assert_eq!(o.rc, 2);
        assert_eq!(
            o.err,
            "dos2unix: nofile: No such file or directory\ndos2unix: Skipping nofile, not a regular file.\n"
        );
        let o = run_bytes(&sc, dos2unix_cmd, &["-q", "nofile"], b"");
        assert_eq!((o.rc, o.err.as_str()), (0, ""));
        std::fs::create_dir(sc.path("d")).unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["d"], b"");
        assert_eq!(
            (o.rc, o.err.as_str()),
            (0, "dos2unix: Skipping d, not a regular file.\n")
        );
        std::fs::write(sc.path("bin"), b"a\x01b\r\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["bin"], b"");
        assert_eq!(o.rc, 0);
        assert_eq!(
            o.err,
            "dos2unix: Binary symbol 0x01 found at line 1\ndos2unix: Skipping binary file bin\n"
        );
        assert_eq!(std::fs::read(sc.path("bin")).unwrap(), b"a\x01b\r\n");
        let o = run_bytes(&sc, dos2unix_cmd, &["-f", "bin"], b"");
        assert_eq!(o.err, "dos2unix: converting file bin to Unix format...\n");
        assert_eq!(std::fs::read(sc.path("bin")).unwrap(), b"a\x01b\n");
        // -- ends option processing: -f is a (missing) file name.
        std::fs::write(sc.path("f"), b"a\r\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["--", "-f", "f"], b"");
        assert_eq!(o.rc, 2);
        assert!(o
            .err
            .starts_with("dos2unix: -f: No such file or directory\n"));
        assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"a\n");
        // No stray temporary files are left behind.
        let leftovers: Vec<_> = std::fs::read_dir(&sc.dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("d2utmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn utf16_file_messages_and_info_files() {
        let sc = ScratchCtx::new("d2u-utf16-file");
        std::fs::write(sc.path("u"), b"\xff\xfea\x00\r\x00\n\x00").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["u"], b"");
        assert_eq!(
            o.err,
            "dos2unix: converting UTF-16LE file u to UTF-8 Unix format...\n"
        );
        assert_eq!(std::fs::read(sc.path("u")).unwrap(), b"a\n");
        std::fs::write(sc.path("u"), b"\xff\xfea\x00\r\x00\n\x00").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["-n", "u", "o"], b"");
        assert_eq!(
            o.err,
            "dos2unix: converting UTF-16LE file u to UTF-8 file o in Unix format...\n"
        );
        let o = run_bytes(&sc, dos2unix_cmd, &["-u", "u"], b"");
        assert_eq!(
            o.err,
            "dos2unix: converting UTF-16LE file u to UTF-16LE Unix format...\n"
        );

        std::fs::write(sc.path("f"), b"a\r\n").unwrap();
        std::fs::create_dir(sc.path("sub")).unwrap();
        std::fs::write(sc.path("sub/g"), b"b\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["-i", "f", "sub/g"], b"");
        assert_eq!(
            o.out,
            b"       1       0       0  no_bom    text    f\n       0       1       0  no_bom    text    sub/g\n"
        );
        let o = run_bytes(&sc, dos2unix_cmd, &["-ip", "sub/g"], b"");
        assert_eq!(o.out, b"       0       1       0  no_bom    text    g\n");
        let o = run_bytes(&sc, dos2unix_cmd, &["-ich", "f", "sub/g"], b"");
        assert_eq!(o.out, b"FILE\nf\n");
        let o = run_bytes(&sc, dos2unix_cmd, &["-i", "nofile", "f"], b"");
        assert_eq!(o.rc, 2);
        assert_eq!(o.out, b"       1       0       0  no_bom    text    f\n");
    }

    #[test]
    fn keepdate_and_readonly_attribute_survive() {
        let sc = ScratchCtx::new("d2u-keep");
        std::fs::write(sc.path("f"), b"a\r\n").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400 * 30);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(sc.path("f"))
            .unwrap();
        file.set_times(fs::FileTimes::new().set_modified(old))
            .unwrap();
        drop(file);
        let o = run_bytes(&sc, dos2unix_cmd, &["-k", "f"], b"");
        assert_eq!(o.rc, 0, "{}", o.err);
        let mtime = std::fs::metadata(sc.path("f")).unwrap().modified().unwrap();
        assert_eq!(mtime, old);

        std::fs::write(sc.path("ro"), b"a\r\n").unwrap();
        let mut perms = std::fs::metadata(sc.path("ro")).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(sc.path("ro"), perms).unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["ro"], b"");
        assert_eq!(o.rc, 0, "{}", o.err);
        assert_eq!(std::fs::read(sc.path("ro")).unwrap(), b"a\n");
        assert!(std::fs::metadata(sc.path("ro"))
            .unwrap()
            .permissions()
            .readonly());
    }

    // #1969: the wildcard operand pin. Windows shells hand `*.txt` through
    // unexpanded, so the family globs its own file operands (expand_operands
    // -> crate::glob::glob_expand_in, this Rust body, not the C++
    // dispatcher). One wildcard operand over two DOS files must convert both
    // and leave the non-matching name alone.
    #[test]
    fn wildcard_operand_expands_over_the_directory() {
        let sc = ScratchCtx::new("d2u-glob");
        std::fs::write(sc.path("one.txt"), b"a\r\nb\r\n").unwrap();
        std::fs::write(sc.path("two.txt"), b"c\r\n").unwrap();
        std::fs::write(sc.path("skip.log"), b"d\r\n").unwrap();
        let o = run_bytes(&sc, dos2unix_cmd, &["*.txt"], b"");
        assert_eq!(o.rc, 0, "{}", o.err);
        assert_eq!(std::fs::read(sc.path("one.txt")).unwrap(), b"a\nb\n");
        assert_eq!(std::fs::read(sc.path("two.txt")).unwrap(), b"c\n");
        // The wildcard never matches the operand it did not name.
        assert_eq!(std::fs::read(sc.path("skip.log")).unwrap(), b"d\r\n");
        // Both matches were reported, in either directory order.
        assert_eq!(o.err.matches("converting file ").count(), 2, "{}", o.err);
    }

    #[test]
    fn aliases_use_their_own_name() {
        let sc = ScratchCtx::new("d2u-alias");
        std::fs::write(sc.path("f"), b"one\r\n").unwrap();
        let o = run_bytes(&sc, d2u_cmd, &["f"], b"");
        assert_eq!(o.err, "d2u: converting file f to Unix format...\n");
        let o = run_bytes(&sc, u2d_cmd, &["f"], b"");
        assert_eq!(o.err, "u2d: converting file f to DOS format...\n");
        assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"one\r\n");
    }

    /// The alias is the sibling under a different name: every text surface
    /// must be byte-identical once the program name is substituted, and the
    /// name-bearing texts must really carry the alias name. This is what the
    /// gate's `exit`-mode name rows stand on (upstream 7.5.4 hardcodes
    /// progname "dos2unix", so the oracle cannot supply the alias spelling).
    #[test]
    fn alias_texts_differ_from_the_sibling_only_by_name() {
        let on = |cmd: Cmd, tag: &str, args: &[&str]| {
            let sc = ScratchCtx::new(tag);
            run_bytes(&sc, cmd, args, b"").out
        };
        let dos = |args: &[&str]| on(dos2unix_cmd, "dos2unix-text", args);
        let ux = |args: &[&str]| on(unix2dos_cmd, "unix2dos-text", args);
        let alias_d = |args: &[&str]| on(d2u_cmd, "d2u-text", args);
        let alias_u = |args: &[&str]| on(u2d_cmd, "u2d-text", args);

        let d2u_help = String::from_utf8(alias_d(&["--help"])).unwrap();
        assert_eq!(
            d2u_help,
            String::from_utf8(dos(&["--help"]))
                .unwrap()
                .replacen("dos2unix", "d2u", 1)
        );
        assert!(d2u_help.starts_with("Usage: d2u [options]"));
        let u2d_help = String::from_utf8(alias_u(&["--help"])).unwrap();
        assert_eq!(
            u2d_help,
            String::from_utf8(ux(&["--help"]))
                .unwrap()
                .replacen("unix2dos", "u2d", 1)
        );
        assert!(u2d_help.starts_with("Usage: u2d [options]"));

        let d2u_ver = String::from_utf8(alias_d(&["--version"])).unwrap();
        assert_eq!(
            d2u_ver,
            String::from_utf8(dos(&["--version"]))
                .unwrap()
                .replacen("dos2unix", "d2u", 1)
        );
        assert!(d2u_ver.starts_with("d2u 7.5.4 (2026-01-30)\n"));
        let u2d_ver = String::from_utf8(alias_u(&["--version"])).unwrap();
        assert_eq!(
            u2d_ver,
            String::from_utf8(ux(&["--version"]))
                .unwrap()
                .replacen("unix2dos", "u2d", 1)
        );

        // -h and -V are the same texts as the long spellings.
        assert_eq!(alias_d(&["-h"]), alias_d(&["--help"]));
        assert_eq!(alias_d(&["-V"]), alias_d(&["--version"]));
        assert_eq!(alias_u(&["-h"]), alias_u(&["--help"]));
        assert_eq!(alias_u(&["-V"]), alias_u(&["--version"]));

        // A wrong option prints the full usage text in the alias's name.
        let o = run_bytes(&ScratchCtx::new("d2u-bogus"), d2u_cmd, &["--bogus"], b"");
        assert_eq!((o.rc, o.out), (1, alias_d(&["--help"])));
        let o = run_bytes(&ScratchCtx::new("u2d-bogus"), u2d_cmd, &["--bogus"], b"");
        assert_eq!((o.rc, o.out), (1, alias_u(&["--help"])));

        // The license prints no program name, so it is byte-equal.
        assert_eq!(alias_d(&["--license"]), dos(&["--license"]));
        assert_eq!(alias_u(&["--license"]), ux(&["--license"]));
    }

    /// Alias equivalence, not just text: every conversion the sibling handles
    /// must come out byte-identical through the alias. Inputs are the modes
    /// the dos2unix/unix2dos gate tables encode (-O, -c mac, -l, -e, BOMs,
    /// UTF-16, code pages, -f, -i, -n, in place, stdin). Each row writes the
    /// same bytes into `f`, `g` in two scratch dirs, runs the alias in one and
    /// the sibling in the other, and compares rc, stdout, stderr (with the
    /// program-name prefix normalised) and the resulting file bytes.
    #[test]
    fn aliases_convert_exactly_like_their_sibling() {
        const DOS: &[u8] = b"a\r\nb\r\n";
        const DOS_MAC: &[u8] = b"a\rb\r\nc\n";
        const DOS_BOM: &[u8] = b"\xef\xbb\xbfa\r\n";
        const DOS_U16: &[u8] = b"\xff\xfea\x00\r\x00\n\x00";
        const DOS_U16UL: &[u8] = b"a\x00\r\x00\n\x00";
        const DOS_HI: &[u8] = b"a\xe9b\r\n";
        const DOS_BIN: &[u8] = b"a\x01b\r\n";
        const DOS_MIX: &[u8] = b"a\r\nb\r\nc\nd\re";

        const UNIX: &[u8] = b"a\nb\r\nc\n";
        const UNIX_MAC: &[u8] = b"a\nb\r\nc\rd\n";
        const UNIX_BOM: &[u8] = b"\xef\xbb\xbfa\n";
        const UNIX_U16: &[u8] = b"a\x00\n\x00";
        const UNIX_HI: &[u8] = b"a\xe9b\n";
        const UNIX_CR: &[u8] = b"a\r";
        const UNIX_MIX: &[u8] = b"a\nb\n";

        // (args, f bytes, g bytes, stdin)
        let d2u_cases: &[(&[&str], &[u8], &[u8], &[u8])] = &[
            (&["-O", "f"], DOS, b"", b""),
            (&["-v", "-O", "f"], DOS, b"", b""),
            (&["-c", "mac", "-O", "f"], DOS_MAC, b"", b""),
            (&["-l", "-O", "f"], DOS, b"", b""),
            (&["-e", "-O", "f"], b"a\r\nb", b"", b""),
            (&["-O", "f"], DOS_BIN, b"", b""),
            (&["-f", "-O", "f"], DOS_BIN, b"", b""),
            (&["-O", "f"], DOS_BOM, b"", b""),
            (&["-b", "-O", "f"], DOS_BOM, b"", b""),
            (&["-m", "-O", "f"], DOS, b"", b""),
            (&["-O", "f"], DOS_U16, b"", b""),
            (&["-u", "-O", "f"], DOS_U16, b"", b""),
            (&["-ul", "-O", "f"], DOS_U16UL, b"", b""),
            (&["-437", "-O", "f"], DOS_HI, b"", b""),
            (&["-7", "-O", "f"], DOS_HI, b"", b""),
            (&["-1252", "-O", "f"], DOS_HI, b"", b""),
            (&["-i", "f"], DOS_MIX, b"", b""),
            (&["-ih", "f"], DOS_MIX, b"", b""),
            (&["-idumbte", "f"], DOS_MIX, b"", b""),
            (&["-ic", "f", "g"], DOS, b"b\n", b""),
            (&["-i0", "f"], DOS, b"", b""),
            (&["-O", "f", "g"], DOS, b"b\r\n", b""),
            (&["-n", "f", "g"], DOS, b"", b""),
            (&["-n", "f"], DOS, b"", b""),
            (&["f"], DOS, b"", b""),
            (&["-v", "f"], DOS, b"", b""),
            (&["f"], b"", b"", b""),
            (&[], b"", b"", b""),
            (&[], b"", b"", b"abc"),
        ];
        let u2d_cases: &[(&[&str], &[u8], &[u8], &[u8])] = &[
            (&["-O", "f"], UNIX, b"", b""),
            (&["-v", "-O", "f"], UNIX, b"", b""),
            (&["-c", "mac", "-O", "f"], UNIX_MAC, b"", b""),
            (&["-l", "-O", "f"], UNIX, b"", b""),
            (&["-e", "-O", "f"], b"a\nb", b"", b""),
            (&["-O", "f"], UNIX_BOM, b"", b""),
            (&["-r", "-O", "f"], UNIX_BOM, b"", b""),
            (&["-ul", "-u", "-O", "f"], UNIX_U16, b"", b""),
            (&["-1252", "-O", "f"], UNIX_HI, b"", b""),
            (&["-ic", "f"], UNIX_MIX, b"", b""),
            (&["-O", "f"], UNIX_CR, b"", b""),
            (&["f"], UNIX_MIX, b"", b""),
            (&["-v", "f"], UNIX_MIX, b"", b""),
            (&[], b"", b"", b""),
        ];

        for (args, f, g, stdin) in d2u_cases {
            let a = run_fixture(d2u_cmd, args, f, g, stdin);
            let b = run_fixture(dos2unix_cmd, args, f, g, stdin);
            assert_alias_eq(&a, &b, "d2u", "dos2unix", args);
        }
        for (args, f, g, stdin) in u2d_cases {
            let a = run_fixture(u2d_cmd, args, f, g, stdin);
            let b = run_fixture(unix2dos_cmd, args, f, g, stdin);
            assert_alias_eq(&a, &b, "u2d", "unix2dos", args);
        }
    }
}
