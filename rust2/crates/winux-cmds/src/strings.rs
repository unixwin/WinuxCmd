//! `strings` — GNU binutils `strings` (2.42, the gate oracle under Ubuntu
//! 24.04) ported from `binutils/strings.c`.
//!
//! Every rule below is a probe against `/usr/bin/strings` (binutils 2.42,
//! WSL Ubuntu 24.04) rather than a reading of the manual, and the gate
//! table (`gate/cases/strings.tsv`) keeps the bytes honest.
//!
//! * Default scan is the whole file (`DEFAULT_STRINGS_ALL`; the `--help`
//!   text marks `-a/--all` "[default]"), minimum run length 4, and a run
//!   ends at the first non-graphic *character* (a tab is graphic; space is
//!   graphic; `-w/--include-all-whitespace` admits the rest of the C
//!   `isspace` set: `\n \v \f \r`).
//! * `-n/--bytes` (and the obsolete `-NUM` shorthand) go through
//!   `set_string_min`, i.e. `strtoul(arg, &s, 0)`: base-0 (so `0x8`=8,
//!   `010`=8), leading blanks and `+` accepted, and four distinct
//!   diagnostics (`invalid integer argument X`, `... is too big: X`,
//!   `... is too small: X`, `minimum string length X is too big` for the
//!   `string_min + 1 == 0` overflow at 2^32-1).
//! * `-t/--radix` prints `%7llo`/`%7llu`/`%7llx` followed by one space —
//!   a *minimum* width, so a 7-digit offset is followed by that single
//!   space (`strings -t x` on an offset 0x200003 run: `2000003 BINGO`).
//!   `-o` is exactly `-t o`. The radix/encoding operands must be exactly
//!   one character: `-t ox` and `-e ""` print the usage block on stderr
//!   and exit 1.
//! * `-e/--encoding` picks the character width and byte order (`s`/`S` =
//!   1, `b`/`l` = 2, `B`/`L` = 4). A rejected 16/32-bit boundary is
//!   re-aligned the way `get_char`/`unget_part_char` do it: the decoding
//!   address advances by exactly one byte, and the remaining `width-1`
//!   bytes of the rejected character are pushed back — `strings -e l` on
//!   `61 00 62 63 64 00 65 00` prints `de` at offset 4.
//! * `-f/--print-file-name` prefixes `FILE: `; stdin is
//!   `{standard input}`. A `-` operand does **not** read stdin: it only
//!   turns off `-d`, so `strings -` with no real file prints the usage
//!   block and exits 1 (probed).
//! * `-U/--unicode` accepts `default|d locale|l escape|e invalid|i hex|x
//!   highlight|h` (the help's `show` is *not* accepted: `strings -U show`
//!   is `invalid argument to -U/--unicode: show`), implies `-e S`, and
//!   rewrites the output (`<0xe4b8ad>`, `\u4e2d`, one byte per character
//!   for `locale`, and `invalid` treating valid UTF-8 as non-graphic).
//!   Highlight's colour wrap is suppressed here: captured output is never
//!   a terminal, and the library has no `isatty(1)` fact to consult.
//! * Exit status is `0` when every operand was scanned, `1` when any
//!   operand failed (`stat` ENOENT, a directory, a failed open) or when
//!   the usage block ran. Finding no string at all is still `0` (the 1.x
//!   C++ help block's "0 if any string was found" claim is wrong).
//! * `@file` response files are expanded first, exactly like libiberty
//!   `expandargv`/`buildargv`: whitespace-separated, `'`/`"` quoting,
//!   backslash escaping, recursive expansion, `error: @-file refers to a
//!   directory` and `error: too many @-files encountered`.
//! * `-d/--data` cannot be honoured: it scans BFD initialized-data
//!   sections of an object file, and this build links no BFD. Every file
//!   is therefore treated as a non-object file, which is exactly what GNU
//!   does for non-object input — `strings -d plain.txt` is byte-identical
//!   (gated), while `-d` on a real ELF/PE object would print more here
//!   than GNU prints. `-T/--target` is accepted and ignored for the same
//!   reason (probed: an unknown target name does not fail the scan).
//!
//! Precedent reused instead of re-derived: `od`'s `-S/--strings` mode
//! (`crate::od::od_dump_strings`) is the coreutils NUL-terminated word
//! model; binutils' model is different — a run is delimited by any
//! non-graphic character, not only NUL, and the offset is the run's start
//! — but the graphic-byte test and the offset formatter are the same
//! idea, so the classification here is the C-locale one od already uses
//! (`0x20..=0x7e`) plus binutils' tab/`-w` exceptions.
//!
//! Diagnostics that this build cannot reproduce byte-for-byte (BFD target
//! list in `--help`) are called out at their site; the `--help`/`--version`
//! rows are `win` (Rust vs C++ status) because the product's dispatcher
//! keeps the WinuxCmd-branded interception (REPLACEMENT-RECIPE §1).

use std::ffi::OsString;
use std::io::{Read, Write};

use crate::argopt;
use crate::fsutil;
use winux_core::{tr, CmdResult, Ctx, Io};

/// `strings --help` body, probed on binutils 2.42. The BFD target list
/// (`strings: supported targets: elf64-x86-64 ... plugin`) that GNU prints
/// after the option table is a property of the linked BFD — this build has
/// none — so it is omitted rather than faked. `--help` is a `win` gate row
/// for the same reason; the product answers it with the branded dispatcher
/// surface anyway.
const HELP_BODY: &str = "\
Usage: strings [option(s)] [file(s)]
 Display printable strings in [file(s)] (stdin by default)
 The options are:
  -a - --all                Scan the entire file, not just the data section [default]
  -d --data                 Only scan the data sections in the file
  -f --print-file-name      Print the name of the file before each string
  -n <number>               Locate & print any sequence of at least <number>
    --bytes=<number>         displayable characters.  (The default is 4).
  -t --radix={o,d,x}        Print the location of the string in base 8, 10 or 16
  -w --include-all-whitespace Include all whitespace as valid string characters
  -o                        An alias for --radix=o
  -T --target=<BFDNAME>     Specify the binary file format
  -e --encoding={s,S,b,l,B,L} Select character size and endianness:
                            s = 7-bit, S = 8-bit, {b,l} = 16-bit, {B,L} = 32-bit
  --unicode={default|show|invalid|hex|escape|highlight}
  -U {d|s|i|x|e|h}          Specify how to treat UTF-8 encoded unicode characters
  -s --output-separator=<string> String used to separate strings in output.
  @<file>                   Read options from <file>
  -h --help                 Display this information
  -v -V --version           Print the program's version number
";

/// `strings --version`, probed verbatim on the gate oracle (binutils 2.42,
/// Ubuntu 24.04). Only ever seen through the library driver: the wired
/// product answers `--version` from the C++ dispatcher.
const VERSION_BODY: &str = "\
GNU strings (GNU Binutils for Ubuntu) 2.42
Copyright (C) 2024 Free Software Foundation, Inc.
This program is free software; you may redistribute it under the terms of
the GNU General Public License version 3 or (at your option) any later version.
This program has absolutely no warranty.
";

/// `REPORT_BUGS_TO` tail, printed by `usage()` only for the success exit
/// (`--help`), never for a usage error (probed: stderr usage is 50 bytes
/// shorter than stdout usage).
const REPORT_BUGS: &str = "Report bugs to <https://sourceware.org/bugzilla/>\n";

/// Character width and byte order of the scan, from `-e/--encoding`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Ascii7,
    /// `S`: 8-bit, and bytes > 0x7f count as graphic.
    Ascii8,
    Be16,
    Le16,
    Be32,
    Le32,
}

impl Encoding {
    fn from_char(c: char) -> Option<Encoding> {
        match c {
            's' => Some(Encoding::Ascii7),
            'S' => Some(Encoding::Ascii8),
            'b' => Some(Encoding::Be16),
            'l' => Some(Encoding::Le16),
            'B' => Some(Encoding::Be32),
            'L' => Some(Encoding::Le32),
            _ => None,
        }
    }

    fn width(self) -> usize {
        match self {
            Encoding::Ascii7 | Encoding::Ascii8 => 1,
            Encoding::Be16 | Encoding::Le16 => 2,
            Encoding::Be32 | Encoding::Le32 => 4,
        }
    }
}

/// `--unicode` display mode (binutils `unicode_display_type`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unicode {
    Default,
    Locale,
    Escape,
    Hex,
    Highlight,
    Invalid,
}

impl Unicode {
    fn from_arg(arg: &str) -> Option<Unicode> {
        match arg {
            "default" | "d" => Some(Unicode::Default),
            "locale" | "l" => Some(Unicode::Locale),
            "escape" | "e" => Some(Unicode::Escape),
            "invalid" | "i" => Some(Unicode::Invalid),
            "hex" | "x" => Some(Unicode::Hex),
            "highlight" | "h" => Some(Unicode::Highlight),
            _ => None,
        }
    }
}

/// `-t/--radix` and `-o` (the `address_radix` global).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Radix {
    None,
    Octal,
    Decimal,
    Hex,
}

struct Config {
    /// `string_min`, already validated by `set_string_min`.
    string_min: u32,
    include_all_whitespace: bool,
    print_addresses: bool,
    radix: Radix,
    print_filenames: bool,
    encoding: Encoding,
    /// `-s`: `None` means the default `\n`.
    output_separator: Option<Vec<u8>>,
    unicode: Unicode,
}

// ---------------------------------------------------------------------------
// libiberty expandargv/buildargv (@file response files)
// ---------------------------------------------------------------------------

/// `buildargv`: whitespace-separated fields, with `'`/`"` quoting and
/// backslash escaping; an empty input yields one empty argument. The
/// trailing `consume_whitespace` is load-bearing (libiberty argv.c): it is
/// what keeps `"-n 2\n"` from emitting a third empty field.
fn build_argv(input: &str) -> Vec<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut arg = Vec::new();
        let mut squote = false;
        let mut dquote = false;
        let mut bslash = false;
        while i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_whitespace() && !squote && !dquote && !bslash {
                break;
            }
            if bslash {
                bslash = false;
                arg.push(c);
            } else if c == b'\\' {
                bslash = true;
            } else if squote {
                if c == b'\'' {
                    squote = false;
                } else {
                    arg.push(c);
                }
            } else if dquote {
                if c == b'"' {
                    dquote = false;
                } else {
                    arg.push(c);
                }
            } else if c == b'\'' {
                squote = true;
            } else if c == b'"' {
                dquote = true;
            } else {
                arg.push(c);
            }
            i += 1;
        }
        out.push(String::from_utf8_lossy(&arg).into_owned());
        // libiberty's bottom `consume_whitespace`: without it a trailing
        // newline would produce an extra empty argument.
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
    }
    out
}

/// `expandargv`: replace every `@file` argument with the fields of that
/// file, rescanning the inserted fields so response files nest. A `@name`
/// whose file cannot be read stays an operand (probed: `strings @nope f`
/// warns `'@nope': No such file` and still scans `f`).
fn expand_argv(args: Vec<String>, ctx: &Ctx) -> Result<Vec<String>, String> {
    let mut argv = args;
    let mut i = 0usize;
    let mut iteration_limit: u64 = 2000;
    while i < argv.len() {
        let token = argv[i].clone();
        let Some(name) = token.strip_prefix('@') else {
            i += 1;
            continue;
        };
        iteration_limit -= 1;
        if iteration_limit == 0 {
            return Err(tr!(
                ctx,
                "command.strings.error.too_many_at_files",
                "error: too many @-files encountered"
            ));
        }
        let path = fsutil::resolve(ctx, name);
        if std::fs::metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false)
        {
            return Err(tr!(
                ctx,
                "command.strings.error.at_file_directory",
                "error: @-file refers to a directory"
            ));
        }
        match std::fs::read(&path) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let file_args = if text.trim_ascii().is_empty() {
                    Vec::new()
                } else {
                    build_argv(&text)
                };
                argv.splice(i..=i, file_args);
                // rescan the inserted fields (`--i` in libiberty)
            }
            // stat/open failure: keep the token as an operand.
            Err(_) => i += 1,
        }
    }
    Ok(argv)
}

// ---------------------------------------------------------------------------
// glibc getopt_long (the exact run binutils strings performs)
// ---------------------------------------------------------------------------

/// The long-option table in `strings.c` order (the ambiguity diagnostic
/// lists candidates in this order).
const LONG_OPTIONS: &[(&str, char)] = &[
    ("all", 'a'),
    ("bytes", 'n'),
    ("data", 'd'),
    ("encoding", 'e'),
    ("help", 'h'),
    ("include-all-whitespace", 'w'),
    ("output-separator", 's'),
    ("print-file-name", 'f'),
    ("radix", 't'),
    ("target", 'T'),
    ("unicode", 'U'),
    ("version", 'v'),
];

/// `getopt_long` optstring: `"adfhHn:wot:e:T:s:U:Vv0123456789"`.
fn short_takes_value(c: char) -> bool {
    matches!(c, 'n' | 't' | 'e' | 'T' | 's' | 'U')
}

fn short_is_known(c: char) -> bool {
    matches!(
        c,
        'a' | 'd' | 'f' | 'h' | 'H' | 'n' | 'w' | 'o' | 't' | 'e' | 'T' | 's' | 'U' | 'V' | 'v'
    ) || c.is_ascii_digit()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ordering {
    Permute,
    RequireOrder,
}

/// One getopt diagnostic, formatted by the caller (which owns `ctx`/`io`).
enum GetoptError {
    InvalidOption(char),
    Unrecognized(String),
    Ambiguous {
        typed: String,
        possibilities: Vec<String>,
    },
    OptionNoArgument(String),
    OptionRequiresArgument(String),
    ShortRequiresArgument(char),
}

/// A port of glibc's `_getopt_internal` limited to this command's
/// optstring/long table — including PERMUTE, because the obsolete `-NUM`
/// shorthand reads its value out of the *permuted* argv
/// (`strings a.bin -5` diagnoses `'.bin'`, not `'5'`; probed).
struct Parser {
    argv: Vec<String>,
    optind: usize,
    /// Byte offset of the next character in `argv[optind]`.
    nextchar: usize,
    first_nonopt: usize,
    last_nonopt: usize,
    ordering: Ordering,
    /// `numeric_opt`: set to `optind` whenever a digit option is seen; the
    /// final `set_string_min(argv[numeric_opt - 1] + 1)` reads it.
    numeric_opt: usize,
}

impl Parser {
    fn new(argv: Vec<String>, posixly_correct: bool) -> Parser {
        Parser {
            argv,
            optind: 1,
            nextchar: 0,
            first_nonopt: 1,
            last_nonopt: 1,
            ordering: if posixly_correct {
                Ordering::RequireOrder
            } else {
                Ordering::Permute
            },
            numeric_opt: 0,
        }
    }

    fn argv_elem(&self, i: usize) -> &str {
        self.argv.get(i).map(String::as_str).unwrap_or("")
    }

    /// glibc `exchange()`: move the skipped non-options behind the options
    /// processed since then, keeping each group's relative order.
    fn exchange(&mut self) {
        let mut bottom = self.first_nonopt;
        let middle = self.last_nonopt;
        let mut top = self.optind;
        while top > middle && middle > bottom {
            if top - middle > middle - bottom {
                let len = middle - bottom;
                for i in 0..len {
                    self.argv.swap(bottom + i, top - len + i);
                }
                top -= len;
            } else {
                let len = top - middle;
                for i in 0..len {
                    self.argv.swap(bottom + i, middle + i);
                }
                bottom += len;
            }
        }
        self.first_nonopt += self.optind - self.last_nonopt;
        self.last_nonopt = self.optind;
    }

    fn nonoption_p(&self) -> bool {
        let a = self.argv_elem(self.optind).as_bytes();
        a.first() != Some(&b'-') || a.len() == 1
    }

    /// Next option, or `None` at end of options. `optind` then indexes the
    /// first operand of the permuted argv.
    fn next(&mut self) -> Result<Option<(char, Option<String>)>, GetoptError> {
        loop {
            if self.nextchar == 0 || self.nextchar >= self.argv_elem(self.optind).len() {
                // Advance to the next ARGV element.
                if self.last_nonopt > self.optind {
                    self.last_nonopt = self.optind;
                }
                if self.first_nonopt > self.optind {
                    self.first_nonopt = self.optind;
                }
                if self.ordering == Ordering::Permute {
                    if self.first_nonopt != self.last_nonopt && self.last_nonopt != self.optind {
                        self.exchange();
                    } else if self.last_nonopt != self.optind {
                        self.first_nonopt = self.optind;
                    }
                    while self.optind < self.argv.len() && self.nonoption_p() {
                        self.optind += 1;
                    }
                    self.last_nonopt = self.optind;
                }
                if self.optind < self.argv.len() && self.argv_elem(self.optind) == "--" {
                    self.optind += 1;
                    if self.first_nonopt != self.last_nonopt && self.last_nonopt != self.optind {
                        self.exchange();
                    } else if self.first_nonopt == self.last_nonopt {
                        self.first_nonopt = self.optind;
                    }
                    self.last_nonopt = self.argv.len();
                    self.optind = self.argv.len();
                }
                if self.optind >= self.argv.len() {
                    if self.first_nonopt != self.last_nonopt {
                        self.optind = self.first_nonopt;
                    }
                    return Ok(None);
                }
                if self.nonoption_p() {
                    if self.ordering == Ordering::RequireOrder {
                        return Ok(None);
                    }
                    self.optind += 1;
                    // RETURN_IN_ORDER is never selected here (optstring has
                    // no leading '-'), so this can only be REQUIRE_ORDER,
                    // handled above. Keep scanning defensively.
                    continue;
                }
                self.nextchar = 1;
                if self.argv_elem(self.optind).as_bytes().get(1) == Some(&b'-') {
                    self.nextchar = 2;
                }
            }

            let elem = self.argv_elem(self.optind).to_string();
            let bytes = elem.as_bytes();
            let is_long = bytes.get(1) == Some(&b'-');
            if is_long && self.nextchar >= 2 {
                // ---- long option ----
                let rest = &elem[self.nextchar..];
                let (name, inline) = match rest.split_once('=') {
                    Some((n, v)) => (n, Some(v.to_string())),
                    None => (rest, None),
                };
                let mut exact: Option<(usize, char)> = None;
                let mut prefix: Vec<(usize, char)> = Vec::new();
                for (idx, (long, ch)) in LONG_OPTIONS.iter().enumerate() {
                    if *long == name {
                        exact = Some((idx, *ch));
                        break;
                    }
                    if long.starts_with(name) {
                        prefix.push((idx, *ch));
                    }
                }
                let (canonical_idx, ch) = if let Some(hit) = exact {
                    hit
                } else {
                    match prefix.len() {
                        0 => {
                            return Err(GetoptError::Unrecognized(format!("--{rest}")));
                        }
                        1 => prefix[0],
                        _ => {
                            let mut possibilities = Vec::new();
                            for (idx, _) in &prefix {
                                possibilities.push(format!("'--{}'", LONG_OPTIONS[*idx].0));
                            }
                            return Err(GetoptError::Ambiguous {
                                typed: format!("--{rest}"),
                                possibilities,
                            });
                        }
                    }
                };
                let canon_name = LONG_OPTIONS[canonical_idx].0.to_string();
                self.optind += 1;
                self.nextchar = 0;
                match (short_takes_value(ch), inline) {
                    (true, Some(v)) => return Ok(Some((ch, Some(v)))),
                    (true, None) => {
                        if self.optind < self.argv.len() {
                            let v = self.argv_elem(self.optind).to_string();
                            self.optind += 1;
                            return Ok(Some((ch, Some(v))));
                        }
                        return Err(GetoptError::OptionRequiresArgument(canon_name));
                    }
                    (false, Some(_)) => {
                        return Err(GetoptError::OptionNoArgument(canon_name));
                    }
                    (false, None) => return Ok(Some((ch, None))),
                }
            }

            // ---- short option cluster ----
            let c = elem[self.nextchar..].chars().next().unwrap_or('\0');
            let after = self.nextchar + c.len_utf8();
            if after >= bytes.len() {
                self.optind += 1;
                self.nextchar = 0;
            } else {
                self.nextchar = after;
            }
            if !short_is_known(c) {
                return Err(GetoptError::InvalidOption(c));
            }
            if short_takes_value(c) {
                // glibc: optarg = nextchar (the rest of THIS token, after
                // the option letter).
                let rest = &elem[after..];
                if !rest.is_empty() {
                    self.optind += 1;
                    self.nextchar = 0;
                    return Ok(Some((c, Some(rest.to_string()))));
                }
                if self.optind >= self.argv.len() {
                    return Err(GetoptError::ShortRequiresArgument(c));
                }
                let v = self.argv_elem(self.optind).to_string();
                self.optind += 1;
                self.nextchar = 0;
                return Ok(Some((c, Some(v))));
            }
            if c.is_ascii_digit() {
                self.numeric_opt = self.optind;
            }
            return Ok(Some((c, None)));
        }
    }

    /// The obsolete `-NUM` value: `argv[numeric_opt - 1] + 1` over the
    /// permuted argv (see the struct note).
    fn numeric_value(&self) -> Option<String> {
        if self.numeric_opt == 0 {
            return None;
        }
        let token = self.argv.get(self.numeric_opt - 1)?;
        let mut chars = token.chars();
        chars.next();
        Some(chars.as_str().to_string())
    }

    /// Operands: `argv[optind..]`.
    fn operands(&self) -> Vec<String> {
        self.argv.get(self.optind..).unwrap_or(&[]).to_vec()
    }
}

// ---------------------------------------------------------------------------
// set_string_min (strtoul base 0 + four diagnostics)
// ---------------------------------------------------------------------------

/// C `isspace` in the C locale.
fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// C `isprint` in the C locale.
fn is_c_print(b: u8) -> bool {
    (0x20..=0x7e).contains(&b)
}

/// `STRT_UL`-shaped `strtoul(s, &end, 0)`: returns the value and where
/// conversion stopped. Overflow saturates at `u64::MAX`, exactly like
/// glibc's `strtoul` with ERANGE (the caller ignores errno).
fn strtoul_base0(s: &str) -> (u64, usize) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    let mut negative = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        negative = b[i] == b'-';
        i += 1;
    }
    let mut base = 10u64;
    let digits_start;
    if i < b.len() && b[i] == b'0' {
        if i + 2 < b.len() && (b[i + 1] == b'x' || b[i + 1] == b'X') && b[i + 2].is_ascii_hexdigit()
        {
            base = 16;
            digits_start = i + 2;
        } else {
            base = 8;
            digits_start = i + 1;
            // "0" alone is a valid octal zero.
            if i + 1 >= b.len() || !b[i + 1].is_ascii_digit() {
                return (0, i + 1);
            }
        }
    } else {
        digits_start = i;
    }
    let mut value: u64 = 0;
    let mut j = digits_start;
    let mut overflow = false;
    while j < b.len() {
        let d = match b[j] {
            c @ b'0'..=b'9' => (c - b'0') as u64,
            c @ b'a'..=b'f' => (c - b'a' + 10) as u64,
            c @ b'A'..=b'F' => (c - b'A' + 10) as u64,
            _ => break,
        };
        if d >= base {
            break;
        }
        match value.checked_mul(base).and_then(|v| v.checked_add(d)) {
            Some(v) => value = v,
            None => overflow = true,
        }
        j += 1;
    }
    if j == digits_start && digits_start == i && base == 10 {
        // no digits at all
        return (0, i);
    }
    if overflow {
        value = u64::MAX;
    }
    if negative {
        value = value.wrapping_neg();
    }
    (value, j)
}

/// `set_string_min`; `Err` is the fatal message (binutils `fatal` prints
/// `<prog>: <msg>` and exits 1 without the usage block).
fn set_string_min(arg: &str, ctx: &Ctx) -> Result<u32, String> {
    let (value, stopped) = strtoul_base0(arg);
    if stopped != arg.len() {
        return Err(tr!(
            ctx,
            "command.strings.error.invalid_integer",
            "invalid integer argument {arg}",
            arg = arg
        ));
    }
    let string_min = value as u32;
    if value != u64::from(string_min) {
        return Err(tr!(
            ctx,
            "command.strings.error.min_too_big",
            "minimum string length is too big: {arg}",
            arg = arg
        ));
    }
    if string_min < 1 {
        return Err(tr!(
            ctx,
            "command.strings.error.min_too_small",
            "minimum string length is too small: {arg}",
            arg = arg
        ));
    }
    // PR 30595: `string_min + 1 == 0` in `unsigned int`.
    if string_min == u32::MAX {
        return Err(tr!(
            ctx,
            "command.strings.error.min_overflow",
            "minimum string length {arg} is too big",
            arg = arg
        ));
    }
    Ok(string_min)
}

// ---------------------------------------------------------------------------
// byte stream + character decoding (get_char / unget_part_char)
// ---------------------------------------------------------------------------

/// A `Read` with the small pushback stack `unget_part_char` needs.
struct ByteStream<'a> {
    inner: &'a mut dyn Read,
    pushback: Vec<u8>,
}

impl<'a> ByteStream<'a> {
    fn new(inner: &'a mut dyn Read) -> Self {
        ByteStream {
            inner,
            pushback: Vec::with_capacity(4),
        }
    }

    fn next_byte(&mut self) -> Option<u8> {
        if let Some(b) = self.pushback.pop() {
            return Some(b);
        }
        let mut one = [0u8; 1];
        match self.inner.read(&mut one) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(one[0]),
        }
    }

    fn unread(&mut self, bytes: &[u8]) {
        // Pushed in reverse so the next `next_byte` returns `bytes[0]`.
        for b in bytes.iter().rev() {
            self.pushback.push(*b);
        }
    }
}

/// `get_char`: accumulate `width` bytes big-endian, then apply the
/// little-endian swap. A short read is EOF (the partial bytes are lost,
/// exactly like the C code).
fn get_char(stream: &mut ByteStream<'_>, address: &mut u64, encoding: Encoding) -> Option<u32> {
    let width = encoding.width();
    let mut r: u32 = 0;
    for _ in 0..width {
        let b = stream.next_byte()?;
        *address = address.wrapping_add(1);
        r = (r << 8) | u32::from(b);
    }
    match encoding {
        Encoding::Le16 => r = ((r & 0xff) << 8) | ((r & 0xff00) >> 8),
        Encoding::Le32 => {
            r = ((r & 0xff) << 24)
                | ((r & 0xff00) << 8)
                | ((r & 0xff0000) >> 8)
                | ((r & 0xff000000) >> 24)
        }
        _ => {}
    }
    Some(r)
}

/// `unget_part_char`: step the address back over the bytes that were not
/// part of this character's first byte and push them back.
fn unget_part_char(stream: &mut ByteStream<'_>, address: &mut u64, encoding: Encoding, c: u32) {
    let width = encoding.width();
    if width <= 1 {
        return;
    }
    *address = address.wrapping_sub((width - 1) as u64);
    match encoding {
        Encoding::Be16 => stream.unread(&[(c & 0xff) as u8]),
        Encoding::Le16 => stream.unread(&[((c >> 8) & 0xff) as u8]),
        Encoding::Be32 => stream.unread(&[
            ((c >> 16) & 0xff) as u8,
            ((c >> 8) & 0xff) as u8,
            (c & 0xff) as u8,
        ]),
        Encoding::Le32 => stream.unread(&[
            ((c >> 8) & 0xff) as u8,
            ((c >> 16) & 0xff) as u8,
            ((c >> 24) & 0xff) as u8,
        ]),
        _ => {}
    }
}

/// `STRING_ISGRAPHIC`.
fn is_graphic(c: u32, cfg: &Config) -> bool {
    if c > 255 {
        return false;
    }
    let b = c as u8;
    b == b'\t'
        || is_c_print(b)
        || (cfg.encoding == Encoding::Ascii8 && c > 127)
        || (cfg.include_all_whitespace && is_c_space(b))
}

// ---------------------------------------------------------------------------
// output
// ---------------------------------------------------------------------------

/// `print_filename_and_address`: `FILE: ` and then `%7llo `/`%7llu `/
/// `%7llx ` (minimum width 7, one trailing space).
fn write_prefix(
    out: &mut dyn Write,
    cfg: &Config,
    filename: &str,
    address: u64,
) -> std::io::Result<()> {
    if cfg.print_filenames {
        write!(out, "{filename}: ")?;
    }
    if !cfg.print_addresses {
        return Ok(());
    }
    match cfg.radix {
        Radix::Octal => write!(out, "{address:>7o} "),
        Radix::Decimal => write!(out, "{address:>7} "),
        Radix::Hex => write!(out, "{address:>7x} "),
        Radix::None => Ok(()),
    }
}

fn write_separator(out: &mut dyn Write, cfg: &Config) -> std::io::Result<()> {
    match &cfg.output_separator {
        Some(sep) => out.write_all(sep),
        None => out.write_all(b"\n"),
    }
}

// ---------------------------------------------------------------------------
// print_strings (the non-unicode scan)
// ---------------------------------------------------------------------------

/// `print_strings`: probe `string_min` characters, then print up to the
/// next non-graphic one.
fn print_strings(
    out: &mut dyn Write,
    stream: &mut ByteStream<'_>,
    cfg: &Config,
    filename: &str,
) -> std::io::Result<()> {
    let mut address: u64 = 0;
    loop {
        let start = address;
        let mut run: Vec<u8> = Vec::with_capacity(cfg.string_min as usize + 16);
        let mut complete = true;
        for _ in 0..cfg.string_min {
            match get_char(stream, &mut address, cfg.encoding) {
                None => return Ok(()),
                Some(c) => {
                    if !is_graphic(c, cfg) {
                        unget_part_char(stream, &mut address, cfg.encoding, c);
                        complete = false;
                        break;
                    }
                    run.push((c & 0xff) as u8);
                }
            }
        }
        if !complete {
            continue; // tryline
        }
        loop {
            match get_char(stream, &mut address, cfg.encoding) {
                None => break,
                Some(c) => {
                    if !is_graphic(c, cfg) {
                        unget_part_char(stream, &mut address, cfg.encoding, c);
                        break;
                    }
                    run.push((c & 0xff) as u8);
                }
            }
        }
        write_prefix(out, cfg, filename, start)?;
        out.write_all(&run)?;
        write_separator(out, cfg)?;
    }
}

// ---------------------------------------------------------------------------
// print_unicode_stream (the -U/--unicode scan)
// ---------------------------------------------------------------------------

/// A `getc`-with-pushback reader that counts *real* stream bytes, like
/// `get_unicode_byte` (`num_read` drives the recursion's address).
struct UnicodeReader<'a> {
    inner: &'a mut dyn Read,
    putback: [u8; 5],
    num_putback: usize,
    num_read: u64,
}

impl<'a> UnicodeReader<'a> {
    fn new(inner: &'a mut dyn Read) -> Self {
        UnicodeReader {
            inner,
            putback: [0; 5],
            num_putback: 0,
            num_read: 0,
        }
    }

    fn get(&mut self) -> Option<u8> {
        if self.num_putback > 0 {
            self.num_putback -= 1;
            return Some(self.putback[self.num_putback]);
        }
        self.num_read += 1;
        let mut one = [0u8; 1];
        match self.inner.read(&mut one) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(one[0]),
        }
    }

    fn unget(&mut self, b: u8) {
        self.putback[self.num_putback] = b;
        self.num_putback += 1;
    }
}

/// `is_valid_utf8`: number of bytes of a valid UTF-8 sequence, or 0.
fn utf8_len(buffer: &[u8]) -> usize {
    if buffer.is_empty() || buffer[0] < 0xc0 {
        return 0;
    }
    if buffer.len() < 2 || (buffer[1] & 0xc0) != 0x80 {
        return 0;
    }
    if (buffer[0] & 0x20) == 0 {
        return 2;
    }
    if buffer.len() < 3 || (buffer[2] & 0xc0) != 0x80 {
        return 0;
    }
    if (buffer[0] & 0x10) == 0 {
        return 3;
    }
    if buffer.len() < 4 || (buffer[3] & 0xc0) != 0x80 {
        return 0;
    }
    4
}

/// `display_utf8_char`: render one valid UTF-8 character per the mode.
fn display_utf8_char(out: &mut dyn Write, buffer: &[u8], mode: Unicode) -> std::io::Result<usize> {
    let len = match buffer[0] & 0x30 {
        0x00 | 0x10 => 2,
        0x20 => 3,
        _ => 4,
    };
    match mode {
        Unicode::Escape | Unicode::Highlight => {
            // highlight's `isatty(1)` colour wrap is omitted (see module
            // doc): captured output is never a terminal.
            //
            // Each field is binutils' `printf ("%02x", field)` over an
            // `unsigned int` expression, so (a) the width is a MINIMUM —
            // the 4-byte form's first field reaches 0x1FF and prints three
            // hex digits (probed: 0xf6 0x96 0x94 0x91 -> "\u1858511") —
            // and (b) the shifts must widen to u32 first, or `6 << 6`
            // overflows a u8 and silently drops the high bit.
            let b = |i: usize| u32::from(buffer[i]);
            match len {
                2 => write!(
                    out,
                    "\\u{:02x}{:02x}",
                    (b(0) & 0x1c) >> 2,
                    ((b(0) & 0x03) << 6) | (b(1) & 0x3f)
                )?,
                3 => write!(
                    out,
                    "\\u{:02x}{:02x}",
                    ((b(0) & 0x0f) << 4) | ((b(1) & 0x3c) >> 2),
                    ((b(1) & 0x03) << 6) | (b(2) & 0x3f)
                )?,
                _ => write!(
                    out,
                    "\\u{:02x}{:02x}{:02x}",
                    ((b(0) & 0x07) << 6) | ((b(1) & 0x3c) >> 2),
                    ((b(1) & 0x03) << 6) | ((b(2) & 0x3c) >> 2),
                    ((b(2) & 0x03) << 6) | (b(3) & 0x3f)
                )?,
            }
        }
        Unicode::Hex => {
            write!(out, "<0x")?;
            for b in &buffer[..len] {
                write!(out, "{b:02x}")?;
            }
            write!(out, ">")?;
        }
        // `printf ("%.1s", buffer)`: the first byte only.
        Unicode::Locale => out.write_all(&buffer[..1])?,
        _ => {}
    }
    Ok(len)
}

/// `print_unicode_stream_body`, transcribed from the C recursion: one
/// pass finds `string_min` characters, then the run is displayed and the
/// unchecked continuation is printed until it stops. The C code recurses
/// on the remainder (`address + num_read`); a loop over the same
/// remainder is equivalent and keeps the address arithmetic in one place.
fn print_unicode_stream(
    out: &mut dyn Write,
    reader: &mut UnicodeReader<'_>,
    cfg: &Config,
    filename: &str,
) -> std::io::Result<()> {
    loop {
        let mut start_point: u64 = 0;
        let mut num_chars: u32 = 0;
        let mut print_buf: Vec<u8> = Vec::with_capacity(cfg.string_min as usize * 4);
        let mut hit_eof = false;

        // ---- find string_min characters ----
        loop {
            if num_chars >= cfg.string_min {
                break;
            }
            let Some(c) = reader.get() else {
                hit_eof = true;
                break;
            };
            if !is_graphic(u32::from(c), cfg) {
                num_chars = 0;
                print_buf.clear();
                continue;
            }
            if num_chars == 0 {
                start_point = reader.num_read - 1;
            }
            if c < 127 {
                print_buf.push(c);
                num_chars += 1;
                continue;
            }
            if c < 0xc0 {
                num_chars = 0;
                print_buf.clear();
                continue;
            }
            // peek the continuation bytes
            let want = if c < 0xe0 {
                2
            } else if c < 0xf0 {
                3
            } else {
                4
            };
            let mut utf8 = [0u8; 4];
            utf8[0] = c;
            let mut complete = true;
            for slot in utf8.iter_mut().take(want).skip(1) {
                match reader.get() {
                    None => {
                        complete = false;
                        hit_eof = true;
                        break;
                    }
                    Some(b) => *slot = b,
                }
            }
            let valid = complete && utf8_len(&utf8[..want]) == want;
            if !valid || cfg.unicode == Unicode::Invalid {
                // get_unicode_byte's putback: push the continuation bytes
                // back so the next get returns the earliest one.
                for b in utf8[1..want].iter().rev() {
                    reader.unget(*b);
                }
                num_chars = 0;
                print_buf.clear();
                continue;
            }
            print_buf.extend_from_slice(&utf8[..want]);
            num_chars += 1;
        }

        if num_chars >= cfg.string_min {
            write_prefix(out, cfg, filename, start_point)?;
            let mut i = 0usize;
            while i < print_buf.len() {
                if print_buf[i] < 127 {
                    out.write_all(&print_buf[i..i + 1])?;
                    i += 1;
                } else {
                    i += display_utf8_char(out, &print_buf[i..], cfg.unicode)?;
                }
            }

            // ---- unchecked continuation ----
            loop {
                let Some(c) = reader.get() else {
                    break;
                };
                if !is_graphic(u32::from(c), cfg) {
                    break;
                }
                if c < 127 {
                    out.write_all(&[c])?;
                    continue;
                }
                if c < 0xc0 {
                    break;
                }
                let want = if c < 0xe0 {
                    2
                } else if c < 0xf0 {
                    3
                } else {
                    4
                };
                let mut utf8 = [0u8; 4];
                utf8[0] = c;
                let mut complete = true;
                for slot in utf8.iter_mut().take(want).skip(1) {
                    match reader.get() {
                        None => {
                            complete = false;
                            break;
                        }
                        Some(b) => *slot = b,
                    }
                }
                let valid = complete && utf8_len(&utf8[..want]) == want;
                if !valid || cfg.unicode == Unicode::Invalid {
                    for b in utf8[1..want].iter().rev() {
                        reader.unget(*b);
                    }
                    break;
                }
                display_utf8_char(out, &utf8[..want], cfg.unicode)?;
            }
            write_separator(out, cfg)?;
        }

        if hit_eof {
            // The probe saw EOF: the C body returns without recursing.
            return Ok(());
        }
    }
}

// ---------------------------------------------------------------------------
// the command
// ---------------------------------------------------------------------------

struct Operation {
    config: Config,
    files: Vec<String>,
}

fn usage_block(out: &mut dyn Write, report_bugs: bool) -> std::io::Result<()> {
    out.write_all(HELP_BODY.as_bytes())?;
    if report_bugs {
        out.write_all(REPORT_BUGS.as_bytes())?;
    }
    Ok(())
}

fn report_getopt_error(io: &mut Io, ctx: &Ctx, err: GetoptError) -> std::io::Result<()> {
    let msg = match err {
        GetoptError::InvalidOption(c) => argopt::invalid_option(ctx, &c.to_string()),
        GetoptError::Unrecognized(tok) => argopt::unrecognized_option(ctx, &tok),
        GetoptError::Ambiguous {
            typed,
            possibilities,
        } => argopt::ambiguous_option(ctx, &typed, &possibilities.join(" ")),
        GetoptError::OptionNoArgument(name) => {
            argopt::option_no_argument(ctx, &format!("--{name}"))
        }
        GetoptError::OptionRequiresArgument(name) => {
            argopt::option_requires_argument(ctx, &format!("--{name}"))
        }
        GetoptError::ShortRequiresArgument(c) => {
            argopt::short_option_requires_argument(ctx, &c.to_string())
        }
    };
    writeln!(io.stderr, "strings: {msg}")
}

/// Parse argv the way `strings.c` main() does. Returns either the parsed
/// operation or the exit status after printing the right surface.
fn parse(args: &[String], io: &mut Io, ctx: &Ctx) -> Result<Operation, u32> {
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    // glibc getopt indexes from argv[0], and strings.c's obsolete `-NUM`
    // reads `argv[numeric_opt - 1] + 1` — so the library's operand slice
    // must be shifted by one behind a synthetic argv[0]. The gate invokes
    // GNU through `env strings`, i.e. argv[0] == "strings", and the same
    // name is what the product uses in its diagnostics, so that is the
    // modelled value: `strings -5f` diagnoses `'trings'` (argv[0]+1),
    // exactly like the oracle.
    let mut argv = Vec::with_capacity(args.len() + 1);
    argv.push("strings".to_string());
    argv.extend_from_slice(args);
    let mut parser = Parser::new(argv, posixly_correct);

    let mut string_min: u32 = 4;
    let mut include_all_whitespace = false;
    let mut print_addresses = false;
    let mut radix = Radix::None;
    let mut print_filenames = false;
    // binutils keeps the raw `encoding` character and validates it in the
    // post-loop `switch`, so an unknown letter survives `-e` and only dies
    // after every later option was parsed.
    let mut encoding_char: char = 's';
    let mut output_separator: Option<Vec<u8>> = None;
    let mut unicode = Unicode::Default;

    loop {
        let item = match parser.next() {
            Ok(Some(item)) => item,
            Ok(None) => break,
            Err(e) => {
                let _ = report_getopt_error(io, ctx, e);
                let _ = usage_block(io.stderr, false);
                return Err(1);
            }
        };
        let (c, value) = item;
        match c {
            'a' | 'd' => { /* -d: see the module doc (no BFD sections) */ }
            'f' => print_filenames = true,
            'h' | 'H' => {
                let _ = usage_block(io.stdout, true);
                return Err(0);
            }
            'n' => {
                let raw = value.unwrap_or_default();
                match set_string_min(&raw, ctx) {
                    Ok(v) => string_min = v,
                    Err(msg) => {
                        let _ = writeln!(io.stderr, "strings: {msg}");
                        return Err(1);
                    }
                }
            }
            'w' => include_all_whitespace = true,
            'o' => {
                print_addresses = true;
                radix = Radix::Octal;
            }
            't' => {
                let raw = value.unwrap_or_default();
                print_addresses = true;
                if raw.chars().count() != 1 {
                    let _ = usage_block(io.stderr, false);
                    return Err(1);
                }
                match raw.chars().next().unwrap_or('\0') {
                    'o' => radix = Radix::Octal,
                    'd' => radix = Radix::Decimal,
                    'x' => radix = Radix::Hex,
                    _ => {
                        let _ = usage_block(io.stderr, false);
                        return Err(1);
                    }
                }
            }
            'T' => { /* accepted and ignored: no BFD target selection */ }
            'e' => {
                let raw = value.unwrap_or_default();
                let mut chars = raw.chars();
                // GNU only checks the LENGTH here (`optarg[1] != '\0'` ->
                // usage); the character itself is validated by the
                // post-loop `switch (encoding)`, which is why `strings -e q
                // --help` prints help but `strings -e q f` fails.
                match (chars.next(), chars.next()) {
                    (Some(ch), None) => encoding_char = ch,
                    _ => {
                        let _ = usage_block(io.stderr, false);
                        return Err(1);
                    }
                }
            }
            's' => output_separator = Some(value.unwrap_or_default().into_bytes()),
            'U' => {
                let raw = value.unwrap_or_default();
                match Unicode::from_arg(&raw) {
                    Some(mode) => unicode = mode,
                    None => {
                        let _ = writeln!(
                            io.stderr,
                            "strings: {}",
                            tr!(
                                ctx,
                                "command.strings.error.invalid_unicode",
                                "invalid argument to -U/--unicode: {arg}",
                                arg = raw
                            )
                        );
                        return Err(1);
                    }
                }
            }
            'V' | 'v' => {
                let _ = io.stdout.write_all(VERSION_BODY.as_bytes());
                return Err(0);
            }
            c if c.is_ascii_digit() => { /* numeric_opt recorded by the parser */ }
            _ => {
                let _ = usage_block(io.stderr, false);
                return Err(1);
            }
        }
    }

    if unicode != Unicode::Default {
        encoding_char = 'S';
    }
    if let Some(raw) = parser.numeric_value() {
        match set_string_min(&raw, ctx) {
            Ok(v) => string_min = v,
            Err(msg) => {
                let _ = writeln!(io.stderr, "strings: {msg}");
                return Err(1);
            }
        }
    }
    // `switch (encoding)`: s/S are 1-byte, b/l 2, B/L 4, anything else is
    // the usage block (probed: `strings -e q f` -> usage on stderr, rc 1).
    let encoding = match Encoding::from_char(encoding_char) {
        Some(e) => e,
        None => {
            let _ = usage_block(io.stderr, false);
            return Err(1);
        }
    };

    let files = parser.operands();
    Ok(Operation {
        config: Config {
            string_min,
            include_all_whitespace,
            print_addresses,
            radix,
            print_filenames,
            encoding,
            output_separator,
            unicode,
        },
        files,
    })
}

/// GNU's `stat(file)` errno class: a path component that names a regular
/// file makes every deeper lookup ENOTDIR (`Not a directory`), which
/// Windows reports as a misleading ERROR_PATH_NOT_FOUND, so walk the
/// operand's own `/`-separated prefixes instead of trusting the kind.
fn operand_hits_a_file(ctx: &Ctx, operand: &str) -> bool {
    let parts: Vec<&str> = operand.split('/').collect();
    if parts.len() < 2 {
        return false;
    }
    let mut prefix = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i + 1 == parts.len() {
            break; // the last component is the operand itself
        }
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        if prefix.is_empty() {
            continue; // leading '/' root
        }
        match std::fs::metadata(fsutil::resolve(ctx, &prefix)) {
            Ok(m) if m.is_file() => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

/// `strings_file`: returns Ok(true) when the file was scanned.
fn strings_file(file: &str, cfg: &Config, io: &mut Io, ctx: &Ctx) -> std::io::Result<bool> {
    let resolved = fsutil::resolve(ctx, file);
    match std::fs::metadata(&resolved) {
        Err(e) => {
            // GNU's stat() surface (strings.c:323-333): ENOENT is
            // "'FILE': No such file", every other errno is the
            // "could not locate" warning with its strerror text.
            if operand_hits_a_file(ctx, file) {
                writeln!(
                    io.stderr,
                    "strings: {}",
                    tr!(
                        ctx,
                        "command.strings.warning.could_not_locate",
                        "Warning: could not locate '{file}'.  reason: {reason}",
                        file = file,
                        reason = "Not a directory"
                    )
                )?;
            } else if e.kind() == std::io::ErrorKind::NotFound
                || e.kind() == std::io::ErrorKind::InvalidInput
            {
                writeln!(
                    io.stderr,
                    "strings: {}",
                    tr!(
                        ctx,
                        "command.strings.error.no_such_file",
                        "'{file}': No such file",
                        file = file
                    )
                )?;
            } else {
                writeln!(
                    io.stderr,
                    "strings: {}",
                    tr!(
                        ctx,
                        "command.strings.warning.could_not_locate",
                        "Warning: could not locate '{file}'.  reason: {reason}",
                        file = file,
                        reason = fsutil::reason(&e)
                    )
                )?;
            }
            return Ok(false);
        }
        Ok(meta) if meta.is_dir() => {
            writeln!(
                io.stderr,
                "strings: {}",
                tr!(
                    ctx,
                    "command.strings.warning.is_a_directory",
                    "Warning: '{file}' is a directory",
                    file = file
                )
            )?;
            return Ok(false);
        }
        Ok(_) => {}
    }

    let mut reader = match fsutil::open_read_operand(ctx, file) {
        Ok(r) => r,
        Err(e) => {
            // GNU strings.c:346-351: `perror(file)` -> "strings: FILE: why"
            // (bare, unquoted operand — unlike the stat diagnostics).
            let reason = fsutil::gnu_open_reason(ctx, file, &e, false);
            writeln!(
                io.stderr,
                "strings: {}",
                tr!(
                    ctx,
                    "command.strings.error.open_failed",
                    "{file}: {reason}",
                    file = file,
                    reason = reason
                )
            )?;
            return Ok(false);
        }
    };

    if cfg.unicode == Unicode::Default {
        let mut stream = ByteStream::new(reader.as_mut());
        print_strings(io.stdout, &mut stream, cfg, file)?;
    } else {
        let mut ureader = UnicodeReader::new(reader.as_mut());
        print_unicode_stream(io.stdout, &mut ureader, cfg, file)?;
    }
    Ok(true)
}

/// `strings_cmd`: the library entry point wired through `winux_cmd::dispatch`.
pub fn strings_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let argv = match expand_argv(argv, ctx) {
        Ok(v) => v,
        Err(msg) => {
            writeln!(io.stderr, "strings: {msg}")?;
            return Ok(1);
        }
    };
    let op = match parse(&argv, io, ctx) {
        Ok(op) => op,
        Err(status) => return Ok(status),
    };
    let cfg = op.config;
    let mut exit_status = 0u32;

    if op.files.is_empty() {
        if cfg.unicode == Unicode::Default {
            let mut stream = ByteStream::new(&mut *io.stdin);
            print_strings(io.stdout, &mut stream, &cfg, "{standard input}")?;
        } else {
            let mut ureader = UnicodeReader::new(&mut *io.stdin);
            print_unicode_stream(io.stdout, &mut ureader, &cfg, "{standard input}")?;
        }
        return Ok(exit_status);
    }

    let mut files_given = false;
    for file in &op.files {
        if file == "-" {
            // A `-` operand only disables -d; it does not read stdin
            // (probed: `printf abc | strings -` prints the usage block).
            continue;
        }
        files_given = true;
        if !strings_file(file, &cfg, io, ctx)? {
            exit_status = 1;
        }
    }
    if !files_given {
        usage_block(io.stderr, false)?;
        return Ok(1);
    }
    Ok(exit_status)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::io::Cursor;

    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_bytes(args: &[&str], stdin: &[u8]) -> (u32, Vec<u8>, String) {
        let mut io = MemIo::new("");
        io.input = Cursor::new(stdin.to_vec());
        let sc = ScratchCtx::new("strings");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let status = super::strings_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (status, io.output.clone(), io.err())
    }

    fn out_str(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    // Probed GNU binutils 2.42: `printf 'abc\0defg\0hi' | strings` ->
    // "defg"; `-n 2` -> "abc\ndefg\nhi"; `-n 1` -> one line per byte.
    #[test]
    fn min_length_default_and_bytes() {
        let (rc, out, _) = run_bytes(&[], b"abc\0defg\0hi");
        assert_eq!(rc, 0);
        assert_eq!(out_str(&out), "defg\n");

        let (rc, out, _) = run_bytes(&["-n", "2"], b"abc\0defg\0hi");
        assert_eq!(rc, 0);
        assert_eq!(out_str(&out), "abc\ndefg\nhi\n");

        let (rc, out, _) = run_bytes(&["-n", "1"], b"a\0b");
        assert_eq!(rc, 0);
        assert_eq!(out_str(&out), "a\nb\n");
    }

    // Probed: `-NUM` is `strtoul(arg + 1, 0)` over the permuted argv, so
    // `strings -5f` diagnoses 'trings' (argv[0] + 1, argv[0] == "strings"),
    // and `strings a.bin -5` diagnoses '.bin' (the permuted neighbour).
    #[test]
    fn numeric_shorthand_quirk() {
        let (rc, _, err) = run_bytes(&["-5"], b"abcd\nefghij");
        assert_eq!(rc, 0);
        assert!(err.is_empty());

        let (rc, _, err) = run_bytes(&["-5", "-f"], b"abcdef");
        assert_eq!(rc, 0, "{err}");

        let (rc, _, err) = run_bytes(&["-5f"], b"abcdef");
        assert_eq!(rc, 1);
        assert_eq!(err, "strings: invalid integer argument trings\n");

        let (rc, _, err) = run_bytes(&["-n", "0"], b"abcd");
        assert_eq!(rc, 1);
        assert_eq!(err, "strings: minimum string length is too small: 0\n");

        let (rc, _, err) = run_bytes(&["-n", "0x8"], b"abcdefgh");
        assert_eq!(rc, 0, "{err}");
        let (rc, _, err) = run_bytes(&["-n", "010"], b"abcdefgh");
        assert_eq!(rc, 0, "{err}");
        let (rc, _, err) = run_bytes(&["-n", "5x"], b"abcdefgh");
        assert_eq!(rc, 1);
        assert_eq!(err, "strings: invalid integer argument 5x\n");
        let (rc, _, err) = run_bytes(&["-n", "4294967295"], b"abcd");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "strings: minimum string length 4294967295 is too big\n"
        );
    }

    // Probed radix column: `strings -t x` on a run at byte 4 prints
    // "      4 abcd" (seven-wide field plus one space); the base changes
    // with -t d / -t o / -o.
    #[test]
    fn radix_offsets() {
        let data = b"\0\0\0\0abcd\0";
        let (_, out, _) = run_bytes(&["-t", "x"], data);
        assert_eq!(out_str(&out), "      4 abcd\n");
        let (_, out, _) = run_bytes(&["-t", "d"], data);
        assert_eq!(out_str(&out), "      4 abcd\n");
        let (_, out, _) = run_bytes(&["-t", "o"], data);
        assert_eq!(out_str(&out), "      4 abcd\n");
        let (_, out, _) = run_bytes(&["-o"], data);
        assert_eq!(out_str(&out), "      4 abcd\n");

        // offset 100: octal 144, decimal 100, hex 64 (probed forms).
        let mut hundred = vec![0u8; 100];
        hundred.extend_from_slice(b"abcd\0");
        let (_, out, _) = run_bytes(&["-t", "o"], &hundred);
        assert_eq!(out_str(&out), "    144 abcd\n");
        let (_, out, _) = run_bytes(&["-t", "d"], &hundred);
        assert_eq!(out_str(&out), "    100 abcd\n");
        let (_, out, _) = run_bytes(&["-t", "x"], &hundred);
        assert_eq!(out_str(&out), "     64 abcd\n");

        // A run at offset 0 gets no column at all without -t.
        let (_, out, _) = run_bytes(&[], b"abcd\0");
        assert_eq!(out_str(&out), "abcd\n");
        // -f prefixes the operand name; stdin is "{standard input}".
        let (_, out, _) = run_bytes(&["-f", "-t", "x"], b"abcd\0");
        assert_eq!(out_str(&out), "{standard input}:       0 abcd\n");
    }

    // Probed encoding family: little-endian 16-bit "abcd" is
    // 61 00 62 00 63 00 64 00; `-e l -n 4` prints "abcd" at offset 0, and
    // the misaligned 61 00 62 63 64 00 65 00 fixture re-aligns to "de" at
    // offset 4 (the get_char/unget_part_char boundary).
    #[test]
    fn encoding_families() {
        let le16 = b"a\0b\0c\0d\0";
        let (rc, out, _) = run_bytes(&["-e", "l", "-n", "4", "-t", "x"], le16);
        assert_eq!(rc, 0);
        assert_eq!(out_str(&out), "      0 abcd\n");

        let be16 = b"\0a\0b\0c\0d";
        let (_, out, _) = run_bytes(&["-e", "b", "-n", "4"], be16);
        assert_eq!(out_str(&out), "abcd\n");

        let be32 = b"\0\0\0a\0\0\0b\0\0\0c\0\0\0d";
        let (_, out, _) = run_bytes(&["-e", "B", "-n", "4"], be32);
        assert_eq!(out_str(&out), "abcd\n");

        let misaligned = [0x61u8, 0x00, 0x62, 0x63, 0x64, 0x00, 0x65, 0x00];
        let (_, out, _) = run_bytes(&["-e", "l", "-n", "2", "-t", "d"], &misaligned);
        assert_eq!(out_str(&out), "      4 de\n");

        // -e S is the only 8-bit mode where high bytes are graphic.
        let (_, out7, _) = run_bytes(&["-n", "2"], b"\0\xe4\xb8\xad\xe6\x96\x87\0");
        assert_eq!(out_str(&out7), "");
        let (_, out8, _) = run_bytes(&["-e", "S", "-n", "2"], b"\0\xe4\xb8\xad\xe6\x96\x87\0");
        assert_eq!(out8, b"\xe4\xb8\xad\xe6\x96\x87\n");
    }

    // Probed: `strings nofile` -> "strings: 'nofile': No such file", rc 1;
    // a directory is a warning, also rc 1; a later good operand still
    // prints (the exit status accumulates).
    #[test]
    fn missing_file_diagnostic() {
        let (rc, out, err) = run_bytes(&["definitely-not-here.bin"], b"");
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert_eq!(err, "strings: 'definitely-not-here.bin': No such file\n");

        let sc = ScratchCtx::new("strings-dir");
        std::fs::create_dir_all(sc.path("d")).unwrap();
        std::fs::write(sc.path("ok.bin"), b"abcd\0").unwrap();
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = vec!["d".into(), "ok.bin".into()];
        let rc = super::strings_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "abcd\n");
        assert_eq!(io.err(), "strings: Warning: 'd' is a directory\n");
    }

    // Probed: a run delimiter can be any non-graphic character; tab and
    // space are graphic by default, every other isspace byte only with -w.
    #[test]
    fn whitespace_classification() {
        let data = b"hello\tworld\0abc def\0a\x0bb\0";
        let (_, out, _) = run_bytes(&["-n", "3"], data);
        assert_eq!(out_str(&out), "hello\tworld\nabc def\n");
        let (_, out, _) = run_bytes(&["-n", "3", "-w"], data);
        assert_eq!(out_str(&out), "hello\tworld\nabc def\na\x0bb\n");
    }

    // Probed: -s replaces the trailing newline, including an empty one.
    #[test]
    fn output_separator() {
        let (_, out, _) = run_bytes(&["-s", "|"], b"abcd\0efgh\0");
        assert_eq!(out_str(&out), "abcd|efgh|");
        let (_, out, _) = run_bytes(&["-s", ""], b"abcd\0efgh\0");
        assert_eq!(out_str(&out), "abcdefgh");
    }

    // Probed: `-U hex` -> <0xe4b8ad>, `-U e` -> \u4e2d, `-U l` prints the
    // first byte of each character, `-U i` treats valid UTF-8 as
    // non-graphic; the usage block goes to stderr with rc 1 for a bad
    // value and `show` is not accepted.
    #[test]
    fn unicode_modes() {
        let data = b"\0\xe4\xb8\xad\xe6\x96\x87\0";
        let (_, out, _) = run_bytes(&["-U", "hex", "-n", "2"], data);
        assert_eq!(out_str(&out), "<0xe4b8ad><0xe69687>\n");
        let (_, out, _) = run_bytes(&["-U", "e", "-n", "2"], data);
        assert_eq!(out_str(&out), "\\u4e2d\\u6587\n");
        let (_, out, _) = run_bytes(&["-U", "l", "-n", "2"], data);
        assert_eq!(out, b"\xe4\xe6\n");

        // Probed: the 4-byte escape's first field is a TWO-DIGIT MINIMUM,
        // not a mask — a lead byte like 0xf6 yields three hex digits
        // ("\\u1858511"), and the shift must widen (6u8 << 6 truncates).
        let four = [0xf6u8, 0x96, 0x94, 0x91];
        let (_, out, _) = run_bytes(&["-U", "e", "-n", "1"], &four);
        assert_eq!(out_str(&out), "\\u1858511\n");
        let (_, out, _) = run_bytes(&["-U", "i", "-n", "2"], data);
        assert_eq!(out_str(&out), "");

        // Probed: the unicode mode still honours -f and the radix column;
        // the address is the run's start (`-t x` on the fixture above
        // prints 1, because the first graphic byte is at index 1).
        let (_, out, _) = run_bytes(&["-U", "hex", "-f", "-t", "x", "-n", "2"], data);
        assert_eq!(
            out_str(&out),
            "{standard input}:       1 <0xe4b8ad><0xe69687>\n"
        );

        let (rc, out, err) = run_bytes(&["-U", "show", "-n", "2"], data);
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert_eq!(err, "strings: invalid argument to -U/--unicode: show\n");
    }

    // Probed: `strings -` prints the usage block on stderr, rc 1 (a lone
    // dash never reads stdin); with a real operand the dash is ignored.
    #[test]
    fn dash_operand_is_not_stdin() {
        let (rc, out, err) = run_bytes(&["-"], b"abcd\n");
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert!(err.starts_with("Usage: strings [option(s)] [file(s)]\n"));

        let sc = ScratchCtx::new("strings-dash");
        std::fs::write(sc.path("f.bin"), b"wxyz\0").unwrap();
        let mut io = MemIo::new("");
        io.input = Cursor::new(b"abcd\n".to_vec());
        let owned: Vec<OsString> = vec!["f.bin".into(), "-".into()];
        let rc = super::strings_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "wxyz\n");
    }

    // Probed: @file fields are whitespace-split with quote/backslash
    // handling, expanded in place and rescanning nested response files.
    #[test]
    fn response_files() {
        let sc = ScratchCtx::new("strings-at");
        std::fs::write(sc.path("f.bin"), b"abc\0defg\0").unwrap();
        std::fs::write(sc.path("opts"), b"-n 2\n").unwrap();
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = vec!["@opts".into(), "f.bin".into()];
        let rc = super::strings_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "err={:?}", io.err());
        assert_eq!(io.out(), "abc\ndefg\n");

        // A missing response file stays an operand.
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = vec!["@no-such-opts".into(), "f.bin".into()];
        let rc = super::strings_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "defg\n");
        assert_eq!(io.err(), "strings: '@no-such-opts': No such file\n");
    }

    // Probed: `strings --help` prints the option table and the bug-report
    // tail on stdout, rc 0; a usage error prints the same table without
    // the tail on stderr, rc 1.
    #[test]
    fn help_and_usage_surface() {
        let (rc, out, err) = run_bytes(&["--help"], b"");
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        let text = out_str(&out);
        assert!(text.starts_with("Usage: strings [option(s)] [file(s)]\n"));
        assert!(text.ends_with("Report bugs to <https://sourceware.org/bugzilla/>\n"));

        let (rc, out, err) = run_bytes(&["-t", "q"], b"abcd");
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert!(err.starts_with("Usage: strings [option(s)] [file(s)]\n"));
        assert!(!err.contains("Report bugs"));

        let (rc, out, _) = run_bytes(&["--version"], b"");
        assert_eq!(rc, 0);
        assert!(out_str(&out).starts_with("GNU strings (GNU Binutils for Ubuntu) 2.42\n"));

        // `-t q --help` fails before --help is reached (probed); the
        // reverse order prints help.
        let (rc, _, _) = run_bytes(&["-t", "q", "--help"], b"");
        assert_eq!(rc, 1);
        let (rc, out, _) = run_bytes(&["--help", "-t", "q"], b"");
        assert_eq!(rc, 0);
        assert!(out_str(&out).starts_with("Usage: strings"));
    }
}
