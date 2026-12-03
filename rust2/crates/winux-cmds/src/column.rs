//! `column` — columnate lists (#1488 port; #1979 util-linux parity).
//!
//! The specification is util-linux 2.39.3 `text-utils/column.c` plus the
//! libsmartcols printer it drives (`libsmartcols/src/calculate.c`,
//! `print.c`, `walk.c`, `column.c`), `lib/mbsalign.c` and `lib/jsonwrt.c`,
//! probed against the WSL oracle (`column from util-linux 2.39.3`, Ubuntu
//! 24.04, C.UTF-8):
//!
//! * Options are one getopt_long run over column.c's longopts table in
//!   argv order: `-h`/`-V`, the value errors (`strtou32_or_err` wording,
//!   with `: Numerical result out of range` for negatives and overflow)
//!   and the mutually exclusive groups fire where getopt returns them;
//!   unknown, ambiguous and missing-argument diagnostics are glibc's, the
//!   ambiguity candidates listed in table order.
//! * The locale (LC_ALL > LC_CTYPE > LANG; unset counts as UTF-8, the ls
//!   rule) selects UTF-8 or C semantics: UTF-8 counts wcwidth cells (CJK 2,
//!   combining marks 0) and re-encodes a line holding an invalid sequence
//!   to `\xNN` (column.c:632-644); C encodes every non-ASCII byte that way
//!   and draws the tree with `|-`/`` `- `` instead of `├─`/`└─`.
//! * Table mode is the libsmartcols algorithm: header/data widths, the
//!   deviation-sorted multi-stage shrink, the auto-NOEXTREMES flag on the
//!   last visible column when `-E` is absent (column.c:499-503), `-m`
//!   maxout, `-W` wrapped continuation lines, `-T` truncation, overflow
//!   newline padding, `-e` header repeat every `LINES` (default 24) rows,
//!   `-r`/`-i`/`-p` trees and the jsonwrt shape of `-J` (tree children
//!   arrays, `-C json=` value types).
//! * Column lists take names, numbers, `0` (all), `-1`/negative ranges
//!   (counted from the last visible column), `N-M` ranges and `-` (the
//!   unnamed columns); a name that matches nothing is `undefined column
//!   name 'X'`, rc 1.
//! * Where 2.39.3 wraps a size_t and then pads forever or loops (a width
//!   reduced below zero, a wrap column narrower than one character, every
//!   column already at its minimum), the result is clamped so the command
//!   terminates with the same visible layout up to that point.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::fs;

use winux_core::{usage_error, CmdResult, Ctx, Io};

use crate::argopt;
use crate::{fsutil, glob};

/// `column --help`, util-linux 2.39.3 (probed byte-for-byte).
const HELP: &str = "
Usage:
 column [options] [<file>...]

Columnate lists.

Options:
 -t, --table                      create a table
 -n, --table-name <name>          table name for JSON output
 -O, --table-order <columns>      specify order of output columns
 -C, --table-column <properties>  define column
 -N, --table-columns <names>      comma separated columns names
 -l, --table-columns-limit <num>  maximal number of input columns
 -E, --table-noextreme <columns>  don't count long text from the columns to column width
 -d, --table-noheadings           don't print header
 -m, --table-maxout               fill all available space
 -e, --table-header-repeat        repeat header for each page
 -H, --table-hide <columns>       don't print the columns
 -R, --table-right <columns>      right align text in these columns
 -T, --table-truncate <columns>   truncate text in the columns when necessary
 -W, --table-wrap <columns>       wrap text in the columns when necessary
 -L, --keep-empty-lines           don't ignore empty lines
 -J, --json                       use JSON output format for table

 -r, --tree <column>              column to use tree-like output for the table
 -i, --tree-id <column>           line ID to specify child-parent relation
 -p, --tree-parent <column>       parent to specify child-parent relation

 -c, --output-width <width>       width of output in number of characters
 -o, --output-separator <string>  columns separator for table output (default is two spaces)
 -s, --separator <string>         possible table delimiters
 -x, --fillrows                   fill rows before columns

 -h, --help                       display this help
 -V, --version                    display version

For more details see column(1).
";

const VERSION: &str = "column from util-linux 2.39.3\n";

// ---------------------------------------------------------------------
// getopt_long
// ---------------------------------------------------------------------

struct LongOpt {
    name: &'static str,
    has_arg: bool,
    val: char,
}

/// column.c:796-826 longopts in table order (glibc lists ambiguity
/// candidates in this order, help/version included where they sit).
const LONGOPTS: &[LongOpt] = &[
    LongOpt {
        name: "columns",
        has_arg: true,
        val: 'c',
    },
    LongOpt {
        name: "fillrows",
        has_arg: false,
        val: 'x',
    },
    LongOpt {
        name: "help",
        has_arg: false,
        val: 'h',
    },
    LongOpt {
        name: "json",
        has_arg: false,
        val: 'J',
    },
    LongOpt {
        name: "keep-empty-lines",
        has_arg: false,
        val: 'L',
    },
    LongOpt {
        name: "output-separator",
        has_arg: true,
        val: 'o',
    },
    LongOpt {
        name: "output-width",
        has_arg: true,
        val: 'c',
    },
    LongOpt {
        name: "separator",
        has_arg: true,
        val: 's',
    },
    LongOpt {
        name: "table",
        has_arg: false,
        val: 't',
    },
    LongOpt {
        name: "table-columns",
        has_arg: true,
        val: 'N',
    },
    LongOpt {
        name: "table-column",
        has_arg: true,
        val: 'C',
    },
    LongOpt {
        name: "table-columns-limit",
        has_arg: true,
        val: 'l',
    },
    LongOpt {
        name: "table-hide",
        has_arg: true,
        val: 'H',
    },
    LongOpt {
        name: "table-name",
        has_arg: true,
        val: 'n',
    },
    LongOpt {
        name: "table-maxout",
        has_arg: false,
        val: 'm',
    },
    LongOpt {
        name: "table-noextreme",
        has_arg: true,
        val: 'E',
    },
    LongOpt {
        name: "table-noheadings",
        has_arg: false,
        val: 'd',
    },
    LongOpt {
        name: "table-order",
        has_arg: true,
        val: 'O',
    },
    LongOpt {
        name: "table-right",
        has_arg: true,
        val: 'R',
    },
    LongOpt {
        name: "table-truncate",
        has_arg: true,
        val: 'T',
    },
    LongOpt {
        name: "table-wrap",
        has_arg: true,
        val: 'W',
    },
    LongOpt {
        name: "table-empty-lines",
        has_arg: false,
        val: 'L',
    },
    LongOpt {
        name: "table-header-repeat",
        has_arg: false,
        val: 'e',
    },
    LongOpt {
        name: "tree",
        has_arg: true,
        val: 'r',
    },
    LongOpt {
        name: "tree-id",
        has_arg: true,
        val: 'i',
    },
    LongOpt {
        name: "tree-parent",
        has_arg: true,
        val: 'p',
    },
    LongOpt {
        name: "version",
        has_arg: false,
        val: 'V',
    },
];

/// column.c:843 optstring.
const SHORTOPTS: &str = "C:c:dE:eH:hi:Jl:LN:n:mO:o:p:R:r:s:T:tVW:x";

/// column.c:827-832 mutually exclusive groups (rows in ASCII order).
const EXCL: [[char; 2]; 3] = [['C', 'N'], ['J', 'x'], ['t', 'x']];

/// `Some(takes_argument)` for a short option of the optstring.
fn short_takes_arg(c: char) -> Option<bool> {
    if c == ':' {
        return None;
    }
    let b = SHORTOPTS.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let has = b.get(i + 1) == Some(&b':');
        if b[i] as char == c {
            return Some(has);
        }
        i += if has { 2 } else { 1 };
    }
    None
}

/// optutils.h option_to_longopt: the first long name with that value.
fn longopt_name(val: char) -> &'static str {
    LONGOPTS
        .iter()
        .find(|o| o.val == val)
        .map_or("", |o| o.name)
}

/// optutils.h err_exclusive_options for option `c`; `Some(" --a --b")`
/// when `c` conflicts with an earlier member of its group.
fn exclusive_violation(c: char, status: &mut [Option<char>; 3]) -> Option<String> {
    for (e, group) in EXCL.iter().enumerate() {
        if group[0] > c {
            break;
        }
        for &op in group {
            if op > c {
                break;
            }
            if op != c {
                continue;
            }
            match status[e] {
                None => status[e] = Some(c),
                Some(s) if s != c => {
                    return Some(
                        group
                            .iter()
                            .map(|&o| format!(" --{}", longopt_name(o)))
                            .collect(),
                    );
                }
                Some(_) => {}
            }
            break;
        }
    }
    None
}

/// glibc getopt_long with permutation: options are returned in argv
/// order, operands collect in `operands`, `--` ends option parsing.
struct Getopt<'a> {
    args: &'a [OsString],
    next: usize,
    cluster: Vec<char>,
    cpos: usize,
    operands: Vec<OsString>,
}

impl<'a> Getopt<'a> {
    fn new(args: &'a [OsString]) -> Self {
        Getopt {
            args,
            next: 0,
            cluster: Vec::new(),
            cpos: 0,
            operands: Vec::new(),
        }
    }

    fn take_next_arg(&mut self) -> Option<String> {
        let args = self.args;
        let v = args.get(self.next)?.to_string_lossy().into_owned();
        self.next += 1;
        Some(v)
    }

    /// The next option, `Ok(None)` once argv is exhausted; `Err` is the
    /// getopt diagnostic (without the program prefix).
    fn next_opt(&mut self, ctx: &Ctx) -> Result<Option<(char, Option<String>)>, String> {
        let args = self.args;
        loop {
            if self.cpos < self.cluster.len() {
                let c = self.cluster[self.cpos];
                self.cpos += 1;
                return match short_takes_arg(c) {
                    None => Err(argopt::invalid_option(ctx, &c.to_string())),
                    Some(false) => Ok(Some((c, None))),
                    Some(true) => {
                        if self.cpos < self.cluster.len() {
                            let v: String = self.cluster[self.cpos..].iter().collect();
                            self.cpos = self.cluster.len();
                            Ok(Some((c, Some(v))))
                        } else if let Some(v) = self.take_next_arg() {
                            Ok(Some((c, Some(v))))
                        } else {
                            Err(argopt::short_option_requires_argument(ctx, &c.to_string()))
                        }
                    }
                };
            }
            let Some(arg) = args.get(self.next) else {
                return Ok(None);
            };
            self.next += 1;
            let s = arg.to_string_lossy();
            if s == "--" {
                self.operands.extend(args[self.next..].iter().cloned());
                self.next = args.len();
                return Ok(None);
            }
            if let Some(rest) = s.strip_prefix("--") {
                return self.long_opt(rest, ctx).map(Some);
            }
            if s.len() > 1 && s.starts_with('-') {
                self.cluster = s[1..].chars().collect();
                self.cpos = 0;
                continue;
            }
            self.operands.push(arg.clone());
        }
    }

    /// glibc process_long_option: exact match, else a unique prefix;
    /// prefixes of options that differ in (has_arg, val) are ambiguous.
    fn long_opt(&mut self, rest: &str, ctx: &Ctx) -> Result<(char, Option<String>), String> {
        let (name, inline) = match rest.find('=') {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        let idx = match LONGOPTS.iter().position(|o| o.name == name) {
            Some(i) => i,
            None => {
                let mut first: Option<usize> = None;
                let mut ambig: Vec<usize> = Vec::new();
                for (i, o) in LONGOPTS.iter().enumerate() {
                    if !o.name.starts_with(name) {
                        continue;
                    }
                    match first {
                        None => first = Some(i),
                        Some(f) => {
                            let p = &LONGOPTS[f];
                            if p.has_arg != o.has_arg || p.val != o.val {
                                if ambig.is_empty() {
                                    ambig.push(f);
                                }
                                ambig.push(i);
                            }
                        }
                    }
                }
                if !ambig.is_empty() {
                    let list: Vec<String> = ambig
                        .iter()
                        .map(|&i| format!("'--{}'", LONGOPTS[i].name))
                        .collect();
                    return Err(argopt::ambiguous_option(
                        ctx,
                        &format!("--{rest}"),
                        &list.join(" "),
                    ));
                }
                match first {
                    Some(f) => f,
                    None => return Err(argopt::unrecognized_option(ctx, &format!("--{rest}"))),
                }
            }
        };
        let o = &LONGOPTS[idx];
        if o.has_arg {
            if let Some(v) = inline {
                return Ok((o.val, Some(v.to_string())));
            }
            return match self.take_next_arg() {
                Some(v) => Ok((o.val, Some(v))),
                None => Err(argopt::option_requires_argument(
                    ctx,
                    &format!("--{}", o.name),
                )),
            };
        }
        if inline.is_some() {
            return Err(argopt::option_no_argument(ctx, &format!("--{}", o.name)));
        }
        Ok((o.val, None))
    }
}

// ---------------------------------------------------------------------
// numbers and lists
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumErr {
    Invalid,
    Range,
}

fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// strutils.c ul_strtou64 + the UINT32_MAX bound of strtou32_or_err:
/// leading whitespace and a sign are accepted; any negative number is
/// ERANGE (checked before trailing garbage), as is overflow.
fn strtou32(s: &str) -> Result<u32, NumErr> {
    let b = s.as_bytes();
    if b.is_empty() {
        return Err(NumErr::Invalid);
    }
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    let neg = b.get(i) == Some(&b'-');
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let digits = i;
    let mut val: u128 = 0;
    let mut overflow = false;
    while i < b.len() && b[i].is_ascii_digit() {
        if !overflow {
            val = val * 10 + u128::from(b[i] - b'0');
            if val > u128::from(u64::MAX) {
                overflow = true;
            }
        }
        i += 1;
    }
    if i == digits {
        return Err(NumErr::Invalid);
    }
    if neg && (val != 0 || overflow) {
        return Err(NumErr::Range);
    }
    if overflow {
        return Err(NumErr::Range);
    }
    if i != b.len() {
        return Err(NumErr::Invalid);
    }
    if val > u128::from(u32::MAX) {
        return Err(NumErr::Range);
    }
    Ok(val as u32)
}

/// `errmsg: 'arg'` plus strerror(ERANGE) for range errors (err() vs
/// errx() in strutils.c str2unum_or_err).
fn num_error_text(errmsg: &str, arg: &str, e: NumErr) -> String {
    match e {
        NumErr::Invalid => format!("{errmsg}: '{arg}'"),
        NumErr::Range => format!("{errmsg}: '{arg}': Numerical result out of range"),
    }
}

/// glibc strtol base 10 over `s`: the value and the byte offset where
/// parsing stopped; None when no digit was converted or on overflow.
fn strtol(s: &str) -> Option<(i64, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    let neg = b.get(i) == Some(&b'-');
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let digits = i;
    let mut val: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        let d = i64::from(b[i] - b'0');
        val = val.checked_mul(10)?;
        val = if neg {
            val.checked_sub(d)?
        } else {
            val.checked_add(d)?
        };
        i += 1;
    }
    if i == digits {
        return None;
    }
    Some((val, i))
}

/// strutils.c parse_range(str, &lower, &upper, 0) with `int` bounds;
/// None is its -1.
fn parse_range(s: &str) -> Option<(i64, i64)> {
    let int = |v: i64| i64::from(v as i32);
    if let Some(rest) = s.strip_prefix(':') {
        let (v, end) = strtol(rest)?;
        if end != rest.len() {
            return None;
        }
        return Some((0, int(v)));
    }
    let (lo, end) = strtol(s)?;
    let lower = int(lo);
    let rest = &s[end..];
    if rest == ":" {
        return Some((lower, 0));
    }
    if let Some(r) = rest.strip_prefix('-').or_else(|| rest.strip_prefix(':')) {
        let (hi, end2) = strtol(r)?;
        if end2 != r.len() {
            return None;
        }
        return Some((lower, int(hi)));
    }
    Some((lower, lower))
}

/// strv_split(list, ","): empty items are dropped.
fn strv_split(s: &str) -> Vec<String> {
    s.split(',')
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// column.c has_unnamed: `-` alone, or `-` among comma-separated items.
fn has_unnamed(list: &str) -> bool {
    if list == "-" {
        return true;
    }
    if !list.contains(',') {
        return false;
    }
    strv_split(list).iter().any(|t| t == "-")
}

/// ttyutils.c get_env_int: a positive int that is the whole value.
fn env_int(ctx: &Ctx, key: &str) -> Option<usize> {
    let v = ctx.env.get(key)?.to_string_lossy().into_owned();
    let (x, end) = strtol(&v)?;
    if end != v.len() || x <= 0 || x > i64::from(i32::MAX) {
        return None;
    }
    Some(x as usize)
}

/// Effective LC_CTYPE codeset: the first non-empty of LC_ALL, LC_CTYPE,
/// LANG names UTF-8; nothing set counts as UTF-8 on Windows, where the
/// operands and console text are UTF-8 (the ls #1883 rule).
fn utf8_locale(ctx: &Ctx) -> bool {
    let pick = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|k| {
        ctx.env
            .get(k)
            .map(|v| v.to_string_lossy().into_owned())
            .filter(|v| !v.is_empty())
    });
    match pick {
        Some(v) => {
            let v = v.to_ascii_lowercase();
            v.contains("utf-8") || v.contains("utf8")
        }
        None => cfg!(windows),
    }
}

// ---------------------------------------------------------------------
// display width
// ---------------------------------------------------------------------

/// Zero-width code points (combining marks, format characters, Hangul
/// jungseong/jongseong), glibc 2.39 wcwidth.
const ZERO_WIDTH: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x0300, 0x036F),
    (0x0483, 0x0489),
    (0x0591, 0x05BD),
    (0x05BF, 0x05BF),
    (0x05C1, 0x05C2),
    (0x05C4, 0x05C5),
    (0x05C7, 0x05C7),
    (0x0600, 0x0605),
    (0x0610, 0x061A),
    (0x061C, 0x061C),
    (0x064B, 0x065F),
    (0x0670, 0x0670),
    (0x06D6, 0x06DD),
    (0x06DF, 0x06E4),
    (0x06E7, 0x06E8),
    (0x06EA, 0x06ED),
    (0x070F, 0x070F),
    (0x0711, 0x0711),
    (0x0730, 0x074A),
    (0x07A6, 0x07B0),
    (0x07EB, 0x07F3),
    (0x07FD, 0x07FD),
    (0x0816, 0x0819),
    (0x081B, 0x0823),
    (0x0825, 0x0827),
    (0x0829, 0x082D),
    (0x0859, 0x085B),
    (0x0890, 0x0891),
    (0x0898, 0x089F),
    (0x08CA, 0x0902),
    (0x093A, 0x093A),
    (0x093C, 0x093C),
    (0x0941, 0x0948),
    (0x094D, 0x094D),
    (0x0951, 0x0957),
    (0x0962, 0x0963),
    (0x0981, 0x0981),
    (0x09BC, 0x09BC),
    (0x09C1, 0x09C4),
    (0x09CD, 0x09CD),
    (0x09E2, 0x09E3),
    (0x09FE, 0x09FE),
    (0x0A01, 0x0A02),
    (0x0A3C, 0x0A3C),
    (0x0A41, 0x0A42),
    (0x0A47, 0x0A48),
    (0x0A4B, 0x0A4D),
    (0x0A51, 0x0A51),
    (0x0A70, 0x0A71),
    (0x0A75, 0x0A75),
    (0x0A81, 0x0A82),
    (0x0ABC, 0x0ABC),
    (0x0AC1, 0x0AC5),
    (0x0AC7, 0x0AC8),
    (0x0ACD, 0x0ACD),
    (0x0AE2, 0x0AE3),
    (0x0AFA, 0x0AFF),
    (0x0B01, 0x0B01),
    (0x0B3C, 0x0B3C),
    (0x0B3F, 0x0B3F),
    (0x0B41, 0x0B44),
    (0x0B4D, 0x0B4D),
    (0x0B55, 0x0B56),
    (0x0B62, 0x0B63),
    (0x0B82, 0x0B82),
    (0x0BC0, 0x0BC0),
    (0x0BCD, 0x0BCD),
    (0x0C00, 0x0C00),
    (0x0C04, 0x0C04),
    (0x0C3C, 0x0C3C),
    (0x0C3E, 0x0C40),
    (0x0C46, 0x0C48),
    (0x0C4A, 0x0C4D),
    (0x0C55, 0x0C56),
    (0x0C62, 0x0C63),
    (0x0C81, 0x0C81),
    (0x0CBC, 0x0CBC),
    (0x0CBF, 0x0CBF),
    (0x0CC6, 0x0CC6),
    (0x0CCC, 0x0CCD),
    (0x0CE2, 0x0CE3),
    (0x0D00, 0x0D01),
    (0x0D3B, 0x0D3C),
    (0x0D41, 0x0D44),
    (0x0D4D, 0x0D4D),
    (0x0D62, 0x0D63),
    (0x0D81, 0x0D81),
    (0x0DCA, 0x0DCA),
    (0x0DD2, 0x0DD4),
    (0x0DD6, 0x0DD6),
    (0x0E31, 0x0E31),
    (0x0E34, 0x0E3A),
    (0x0E47, 0x0E4E),
    (0x0EB1, 0x0EB1),
    (0x0EB4, 0x0EBC),
    (0x0EC8, 0x0ECE),
    (0x0F18, 0x0F19),
    (0x0F35, 0x0F35),
    (0x0F37, 0x0F37),
    (0x0F39, 0x0F39),
    (0x0F71, 0x0F7E),
    (0x0F80, 0x0F84),
    (0x0F86, 0x0F87),
    (0x0F8D, 0x0F97),
    (0x0F99, 0x0FBC),
    (0x0FC6, 0x0FC6),
    (0x102D, 0x1030),
    (0x1032, 0x1037),
    (0x1039, 0x103A),
    (0x103D, 0x103E),
    (0x1058, 0x1059),
    (0x105E, 0x1060),
    (0x1071, 0x1074),
    (0x1082, 0x1082),
    (0x1085, 0x1086),
    (0x108D, 0x108D),
    (0x109D, 0x109D),
    (0x1160, 0x11FF),
    (0x135D, 0x135F),
    (0x1712, 0x1714),
    (0x1732, 0x1733),
    (0x1752, 0x1753),
    (0x1772, 0x1773),
    (0x17B4, 0x17B5),
    (0x17B7, 0x17BD),
    (0x17C6, 0x17C6),
    (0x17C9, 0x17D3),
    (0x17DD, 0x17DD),
    (0x180B, 0x180F),
    (0x1885, 0x1886),
    (0x18A9, 0x18A9),
    (0x1920, 0x1922),
    (0x1927, 0x1928),
    (0x1932, 0x1932),
    (0x1939, 0x193B),
    (0x1A17, 0x1A18),
    (0x1A1B, 0x1A1B),
    (0x1A56, 0x1A56),
    (0x1A58, 0x1A5E),
    (0x1A60, 0x1A60),
    (0x1A62, 0x1A62),
    (0x1A65, 0x1A6C),
    (0x1A73, 0x1A7C),
    (0x1A7F, 0x1A7F),
    (0x1AB0, 0x1ACE),
    (0x1B00, 0x1B03),
    (0x1B34, 0x1B34),
    (0x1B36, 0x1B3A),
    (0x1B3C, 0x1B3C),
    (0x1B42, 0x1B42),
    (0x1B6B, 0x1B73),
    (0x1B80, 0x1B81),
    (0x1BA2, 0x1BA5),
    (0x1BA8, 0x1BA9),
    (0x1BAB, 0x1BAD),
    (0x1BE6, 0x1BE6),
    (0x1BE8, 0x1BE9),
    (0x1BED, 0x1BED),
    (0x1BEF, 0x1BF1),
    (0x1C2C, 0x1C33),
    (0x1C36, 0x1C37),
    (0x1CD0, 0x1CD2),
    (0x1CD4, 0x1CE0),
    (0x1CE2, 0x1CE8),
    (0x1CED, 0x1CED),
    (0x1CF4, 0x1CF4),
    (0x1CF8, 0x1CF9),
    (0x1DC0, 0x1DFF),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0x20D0, 0x20F0),
    (0x2CEF, 0x2CF1),
    (0x2D7F, 0x2D7F),
    (0x2DE0, 0x2DFF),
    (0x302A, 0x302D),
    (0x3099, 0x309A),
    (0xA66F, 0xA672),
    (0xA674, 0xA67D),
    (0xA69E, 0xA69F),
    (0xA6F0, 0xA6F1),
    (0xA802, 0xA802),
    (0xA806, 0xA806),
    (0xA80B, 0xA80B),
    (0xA825, 0xA826),
    (0xA82C, 0xA82C),
    (0xA8C4, 0xA8C5),
    (0xA8E0, 0xA8F1),
    (0xA8FF, 0xA8FF),
    (0xA926, 0xA92D),
    (0xA947, 0xA951),
    (0xA980, 0xA982),
    (0xA9B3, 0xA9B3),
    (0xA9B6, 0xA9B9),
    (0xA9BC, 0xA9BD),
    (0xA9E5, 0xA9E5),
    (0xAA29, 0xAA2E),
    (0xAA31, 0xAA32),
    (0xAA35, 0xAA36),
    (0xAA43, 0xAA43),
    (0xAA4C, 0xAA4C),
    (0xAA7C, 0xAA7C),
    (0xAAB0, 0xAAB0),
    (0xAAB2, 0xAAB4),
    (0xAAB7, 0xAAB8),
    (0xAABE, 0xAABF),
    (0xAAC1, 0xAAC1),
    (0xAAEC, 0xAAED),
    (0xAAF6, 0xAAF6),
    (0xABE5, 0xABE5),
    (0xABE8, 0xABE8),
    (0xABED, 0xABED),
    (0xD7B0, 0xD7FF),
    (0xFB1E, 0xFB1E),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x101FD, 0x101FD),
    (0x102E0, 0x102E0),
    (0x10376, 0x1037A),
    (0x10A01, 0x10A03),
    (0x10A05, 0x10A06),
    (0x10A0C, 0x10A0F),
    (0x10A38, 0x10A3A),
    (0x10A3F, 0x10A3F),
    (0x10AE5, 0x10AE6),
    (0x10D24, 0x10D27),
    (0x10EAB, 0x10EAC),
    (0x10F46, 0x10F50),
    (0x11001, 0x11001),
    (0x11038, 0x11046),
    (0x1107F, 0x11081),
    (0x110B3, 0x110B6),
    (0x110B9, 0x110BA),
    (0x110BD, 0x110BD),
    (0x11100, 0x11102),
    (0x11127, 0x1112B),
    (0x1112D, 0x11134),
    (0x11173, 0x11173),
    (0x11180, 0x11181),
    (0x111B6, 0x111BE),
    (0x1D167, 0x1D169),
    (0x1D173, 0x1D182),
    (0x1D185, 0x1D18B),
    (0x1D1AA, 0x1D1AD),
    (0x1D242, 0x1D244),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
    (0xE0100, 0xE01EF),
];

/// East Asian Wide and Fullwidth code points (two cells), Unicode 15.
const WIDE: &[(u32, u32)] = &[
    (0x1100, 0x115F),
    (0x231A, 0x231B),
    (0x2329, 0x232A),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x2E80, 0x2E99),
    (0x2E9B, 0x2EF3),
    (0x2F00, 0x2FD5),
    (0x2FF0, 0x2FFB),
    (0x3000, 0x3029),
    (0x302E, 0x303E),
    (0x3041, 0x3096),
    (0x309B, 0x30FF),
    (0x3105, 0x312F),
    (0x3131, 0x318E),
    (0x3190, 0x31E3),
    (0x31F0, 0x321E),
    (0x3220, 0x3247),
    (0x3250, 0x4DBF),
    (0x4E00, 0xA48C),
    (0xA490, 0xA4C6),
    (0xA960, 0xA97C),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE10, 0xFE19),
    (0xFE30, 0xFE52),
    (0xFE54, 0xFE66),
    (0xFE68, 0xFE6B),
    (0xFF01, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x16FE0, 0x16FE4),
    (0x16FF0, 0x16FF1),
    (0x17000, 0x187F7),
    (0x18800, 0x18CD5),
    (0x18D00, 0x18D08),
    (0x1AFF0, 0x1AFF3),
    (0x1AFF5, 0x1AFFB),
    (0x1AFFD, 0x1AFFE),
    (0x1B000, 0x1B122),
    (0x1B132, 0x1B132),
    (0x1B150, 0x1B152),
    (0x1B155, 0x1B155),
    (0x1B164, 0x1B167),
    (0x1B170, 0x1B2FB),
    (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF),
    (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A),
    (0x1F200, 0x1F202),
    (0x1F210, 0x1F23B),
    (0x1F240, 0x1F248),
    (0x1F250, 0x1F251),
    (0x1F260, 0x1F265),
    (0x1F300, 0x1F320),
    (0x1F32D, 0x1F335),
    (0x1F337, 0x1F37C),
    (0x1F37E, 0x1F393),
    (0x1F3A0, 0x1F3CA),
    (0x1F3CF, 0x1F3D3),
    (0x1F3E0, 0x1F3F0),
    (0x1F3F4, 0x1F3F4),
    (0x1F3F8, 0x1F43E),
    (0x1F440, 0x1F440),
    (0x1F442, 0x1F4FC),
    (0x1F4FF, 0x1F53D),
    (0x1F54B, 0x1F54E),
    (0x1F550, 0x1F567),
    (0x1F57A, 0x1F57A),
    (0x1F595, 0x1F596),
    (0x1F5A4, 0x1F5A4),
    (0x1F5FB, 0x1F64F),
    (0x1F680, 0x1F6C5),
    (0x1F6CC, 0x1F6CC),
    (0x1F6D0, 0x1F6D2),
    (0x1F6D5, 0x1F6D7),
    (0x1F6DC, 0x1F6DF),
    (0x1F6EB, 0x1F6EC),
    (0x1F6F4, 0x1F6FC),
    (0x1F7E0, 0x1F7EB),
    (0x1F7F0, 0x1F7F0),
    (0x1F90C, 0x1F93A),
    (0x1F93C, 0x1F945),
    (0x1F947, 0x1F9FF),
    (0x1FA70, 0x1FA7C),
    (0x1FA80, 0x1FA88),
    (0x1FA90, 0x1FABD),
    (0x1FABF, 0x1FAC5),
    (0x1FACE, 0x1FADB),
    (0x1FAE0, 0x1FAE8),
    (0x1FAF0, 0x1FAF8),
    (0x20000, 0x2FFFD),
    (0x30000, 0x3FFFD),
];

fn in_ranges(table: &[(u32, u32)], u: u32) -> bool {
    table
        .binary_search_by(|&(lo, hi)| {
            if hi < u {
                Ordering::Less
            } else if lo > u {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        })
        .is_ok()
}

/// wcwidth(3) under the effective codeset: -1 for non-printables (C0/C1
/// controls, line/paragraph separators, noncharacters; every non-ASCII
/// character under C), 0 for combining/format characters, 2 for wide.
fn wcwidth(c: char, utf8: bool) -> i32 {
    let u = c as u32;
    if u == 0 {
        return 0;
    }
    if u < 0x20 || u == 0x7f {
        return -1;
    }
    if u < 0x7f {
        return 1;
    }
    if !utf8 || u < 0xa0 {
        return -1;
    }
    if u == 0x2028 || u == 0x2029 || (0xfdd0..=0xfdef).contains(&u) || (u & 0xfffe) == 0xfffe {
        return -1;
    }
    if in_ranges(ZERO_WIDTH, u) {
        return 0;
    }
    if in_ranges(WIDE, u) {
        return 2;
    }
    1
}

/// column.c width(): the sum of the positive wcwidths (fill modes).
fn fill_width(s: &str, utf8: bool) -> usize {
    s.chars().map(|c| wcwidth(c, utf8).max(0) as usize).sum()
}

/// mbsalign.c mbs_nwidth: control bytes count nothing and an
/// `ESC[...m` color sequence is skipped whole (the table modes).
fn mbs_width(s: &str, utf8: bool) -> usize {
    let b = s.as_bytes();
    let last = b.len().saturating_sub(1);
    let mut p = 0;
    let mut w = 0;
    while p < b.len() {
        let c = b[p];
        if c < 0x20 || c == 0x7f {
            p += 1;
            if p < b.len() && b[p] == b'[' {
                let mut e = p;
                while e < b.len() && e < last && b[e] != b'm' {
                    e += 1;
                }
                if b.get(e) == Some(&b'm') {
                    p = e + 1;
                }
            }
            continue;
        }
        let Some(ch) = s[p..].chars().next() else {
            break;
        };
        w += wcwidth(ch, utf8).max(0) as usize;
        p += ch.len_utf8();
    }
    w
}

/// mbsalign.c mbs_truncate: keep whole characters within `width` cells;
/// non-printables turn into U+FFFD (one cell) on the way. A string the
/// codeset cannot convert stays whole and reports `width`; None is the
/// wcstombs failure of a kept U+FFFD under C.
fn mbs_truncate(s: &str, width: usize, utf8: bool) -> Option<(String, usize)> {
    if !utf8 && !s.is_ascii() {
        return Some((s.to_string(), width));
    }
    let mut out = String::new();
    let mut cells = 0;
    for ch in s.chars() {
        let (c, w) = match wcwidth(ch, utf8) {
            -1 => ('\u{FFFD}', 1),
            w => (ch, w as usize),
        };
        if cells + w > width {
            break;
        }
        if c == '\u{FFFD}' && ch != c && !utf8 {
            return None;
        }
        cells += w;
        out.push(c);
    }
    Some((out, cells))
}

/// Length of the valid character starting at `p` (mbrtowc), None for an
/// invalid or truncated sequence.
fn char_len_at(raw: &[u8], p: usize, utf8: bool) -> Option<usize> {
    if raw[p] < 0x80 {
        return Some(1);
    }
    if !utf8 {
        return None;
    }
    let end = (p + 4).min(raw.len());
    let ok = match std::str::from_utf8(&raw[p..end]) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&raw[p..p + e.valid_up_to()]).ok()?,
    };
    ok.chars().next().map(char::len_utf8)
}

/// column.c read_input conversion: a line the codeset decodes passes
/// through; otherwise mbs_invalid_encode turns every undecodable byte
/// into `\xNN` and a literal `\x` into `\x5c` + `x`.
fn decode_line(raw: &[u8], utf8: bool) -> String {
    let valid = if utf8 {
        std::str::from_utf8(raw).is_ok()
    } else {
        raw.is_ascii()
    };
    if valid {
        return String::from_utf8_lossy(raw).into_owned();
    }
    let mut out = String::new();
    let mut p = 0;
    while p < raw.len() {
        match char_len_at(raw, p, utf8) {
            None => {
                out.push_str(&format!("\\x{:02x}", raw[p]));
                p += 1;
            }
            Some(_) if raw[p] == b'\\' && raw.get(p + 1) == Some(&b'x') => {
                out.push_str("\\x5c");
                p += 1;
            }
            Some(l) => {
                out.push_str(&String::from_utf8_lossy(&raw[p..p + l]));
                p += l;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------
// table model (libsmartcols)
// ---------------------------------------------------------------------

const FL_TRUNC: u32 = 1;
const FL_TREE: u32 = 1 << 1;
const FL_RIGHT: u32 = 1 << 2;
const FL_STRICTWIDTH: u32 = 1 << 3;
const FL_NOEXTREMES: u32 = 1 << 4;
const FL_HIDDEN: u32 = 1 << 5;
const FL_WRAP: u32 = 1 << 6;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum JsonType {
    #[default]
    Str,
    Number,
    ArrayString,
    ArrayNumber,
    Boolean,
}

#[derive(Clone, Default)]
struct WStat {
    width_min: usize,
    width_max: usize,
    width_avg: f64,
    width_deviation: f64,
}

#[derive(Clone, Default)]
struct TabCol {
    name: Option<String>,
    flags: u32,
    json_type: JsonType,
    /// Index of this column's cell in every line (creation order; the
    /// display order is the position in `Table::cols`).
    data: usize,
    width: usize,
    width_treeart: usize,
    st: WStat,
    cell_widths: Vec<usize>,
    pending: Option<Vec<u8>>,
}

impl TabCol {
    fn has(&self, f: u32) -> bool {
        self.flags & f != 0
    }
}

#[derive(Default)]
struct TabLine {
    cells: Vec<Option<String>>,
    parent: Option<usize>,
    children: Vec<usize>,
}

#[derive(Clone, Copy)]
enum JsonKind {
    Object,
    Array,
    Value,
}

/// lib/jsonwrt.c writer state.
#[derive(Default)]
struct JsonWrt {
    indent: usize,
    after_close: bool,
}

fn json_quoted(out: &mut Vec<u8>, s: &str, lower: bool) {
    out.push(b'"');
    for &c in s.as_bytes() {
        match c {
            b'"' | b'\\' => {
                out.push(b'\\');
                out.push(c);
            }
            0x08 => out.extend_from_slice(b"\\b"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\n' => out.extend_from_slice(b"\\n"),
            0x0c => out.extend_from_slice(b"\\f"),
            b'\r' => out.extend_from_slice(b"\\r"),
            c if c < 0x20 => out.extend_from_slice(format!("\\u00{c:02x}").as_bytes()),
            c if lower => out.push(c.to_ascii_lowercase()),
            c => out.push(c),
        }
    }
    out.push(b'"');
}

impl JsonWrt {
    fn put_indent(&self, out: &mut Vec<u8>) {
        for _ in 0..self.indent {
            out.extend_from_slice(b"   ");
        }
    }

    fn open(&mut self, out: &mut Vec<u8>, name: Option<&str>, kind: JsonKind) {
        match name {
            Some(n) => {
                if self.after_close {
                    out.extend_from_slice(b",\n");
                }
                self.put_indent(out);
                json_quoted(out, n, true);
            }
            None => {
                if self.after_close {
                    out.push(b',');
                } else {
                    self.put_indent(out);
                }
            }
        }
        let named = name.is_some();
        match kind {
            JsonKind::Object => {
                out.extend_from_slice(if named { b": {\n" } else { b"{\n" });
                self.indent += 1;
            }
            JsonKind::Array => {
                out.extend_from_slice(if named { b": [\n" } else { b"[\n" });
                self.indent += 1;
            }
            JsonKind::Value => out.extend_from_slice(if named { b": " } else { b" " }),
        }
        self.after_close = false;
    }

    fn close(&mut self, out: &mut Vec<u8>, kind: JsonKind) {
        if self.indent == 1 {
            out.extend_from_slice(b"\n}\n");
            self.indent -= 1;
            self.after_close = true;
            return;
        }
        match kind {
            JsonKind::Object | JsonKind::Array => {
                self.indent = self.indent.saturating_sub(1);
                out.push(b'\n');
                self.put_indent(out);
                out.push(if matches!(kind, JsonKind::Object) {
                    b'}'
                } else {
                    b']'
                });
            }
            JsonKind::Value => {}
        }
        self.after_close = true;
    }

    fn value_s(&mut self, out: &mut Vec<u8>, name: Option<&str>, data: &str) {
        self.open(out, name, JsonKind::Value);
        if data.is_empty() {
            out.extend_from_slice(b"null");
        } else {
            json_quoted(out, data, false);
        }
        self.close(out, JsonKind::Value);
    }

    fn value_raw(&mut self, out: &mut Vec<u8>, name: Option<&str>, data: &str) {
        self.open(out, name, JsonKind::Value);
        out.extend_from_slice(if data.is_empty() {
            b"null"
        } else {
            data.as_bytes()
        });
        self.close(out, JsonKind::Value);
    }

    fn value_bool(&mut self, out: &mut Vec<u8>, name: Option<&str>, v: bool) {
        self.open(out, name, JsonKind::Value);
        out.extend_from_slice(if v { b"true" } else { b"false" });
        self.close(out, JsonKind::Value);
    }
}

/// libsmartcols column.c scols_column_set_properties for one `-C` list
/// (ul_optstr_next items, names matched as prefixes like strncmp).
fn set_properties(col: &mut TabCol, opts: &str) {
    let b = opts.as_bytes();
    let mut pos = 0;
    let mut flags = 0u32;
    loop {
        while pos < b.len() && b[pos] == b',' {
            pos += 1;
        }
        let start = pos;
        let mut sep = None;
        let mut stop = None;
        let mut open_quote = false;
        let mut p = start;
        while p < b.len() {
            if b[p] == b'"' {
                open_quote = !open_quote;
            }
            if !open_quote {
                if sep.is_none() && p > start && b[p] == b'=' {
                    sep = Some(p);
                }
                if b[p] == b',' && (p == start || b[p - 1] != b'\\') {
                    stop = Some(p);
                } else if p + 1 == b.len() {
                    stop = Some(p + 1);
                }
                if stop.is_some() {
                    break;
                }
            }
            p += 1;
        }
        let Some(stop) = stop else {
            break;
        };
        let name = &opts[start..sep.unwrap_or(stop)];
        let value = sep.map(|s| &opts[s + 1..stop]);
        pos = if stop < b.len() { stop + 1 } else { stop };
        let is = |full: &str| full.starts_with(name);
        if is("trunc") {
            flags |= FL_TRUNC;
        } else if is("tree") {
            flags |= FL_TREE;
        } else if is("right") {
            flags |= FL_RIGHT;
        } else if is("strictwidth") {
            flags |= FL_STRICTWIDTH;
        } else if is("noextremes") {
            // 2.39.3 maps the noextremes property to STRICTWIDTH.
            flags |= FL_STRICTWIDTH;
        } else if is("hidden") {
            flags |= FL_HIDDEN;
        } else if is("wrap") {
            flags |= FL_WRAP;
        } else if let (Some(v), true) = (value, is("json")) {
            let vis = |full: &str| full.starts_with(v);
            if vis("string") {
                col.json_type = JsonType::Str;
            } else if vis("number") {
                col.json_type = JsonType::Number;
            } else if vis("array-string") {
                col.json_type = JsonType::ArrayString;
            } else if vis("array-number") {
                col.json_type = JsonType::ArrayNumber;
            } else if vis("boolean") {
                col.json_type = JsonType::Boolean;
            }
        } else if value.is_some() && is("width") {
            // strtod's end pointer is compared with the item cursor and a
            // stale errno (the tty probe's ENOTTY) is tested: 2.39.3
            // returns -EINVAL here, so the property list stops and the
            // flags gathered so far are never applied.
            return;
        } else if value.is_some() && is("color") {
            // column never enables colors
        } else if let (Some(v), true) = (value, is("name")) {
            col.name = Some(v.to_string());
        }
    }
    if flags != 0 {
        col.flags = flags;
    }
}

struct Table {
    cols: Vec<TabCol>,
    lines: Vec<TabLine>,
    colsep: String,
    json: bool,
    name: String,
    noheadings: bool,
    header_repeat: bool,
    maxout: bool,
    is_term: bool,
    termwidth: usize,
    termheight: usize,
    utf8: bool,
    out: Vec<u8>,
    termlines_used: usize,
    header_next: usize,
    header_printed: bool,
    jw: JsonWrt,
    last_root: Option<usize>,
    walk_last_done: bool,
}

/// column.c sqrtroot (Newton iteration; bounded here).
fn sqrtroot(num: f64) -> f64 {
    let mut tmp = 0.0;
    let mut sq = num / 2.0;
    let mut guard = 0;
    while sq != tmp && guard < 1000 {
        tmp = sq;
        sq = (num / tmp + tmp) / 2.0;
        guard += 1;
    }
    sq
}

/// calculate.c reduce_to_68.
fn reduce_to_68(col: &mut TabCol, wanted: usize) {
    if col.st.width_deviation < 1.0 {
        return;
    }
    let mut new = (col.st.width_avg + col.st.width_deviation) as usize;
    if new < col.st.width_min {
        new = col.st.width_min;
    }
    if col.width.wrapping_sub(new) > wanted {
        // 2.39.3 subtracts `wanted` even past zero (a size_t wrap that
        // then pads forever); stop at zero, which hides the column.
        col.width = col.width.saturating_sub(wanted);
    } else {
        col.width = new;
    }
}

impl Table {
    fn new(ctl: &Control, utf8: bool, termwidth: usize, termheight: usize) -> Table {
        let mut tb = Table {
            cols: Vec::new(),
            lines: Vec::new(),
            colsep: ctl.output_separator.clone(),
            json: ctl.json,
            name: ctl.tab_name.clone().unwrap_or_else(|| "table".to_string()),
            noheadings: false,
            header_repeat: false,
            maxout: ctl.maxout,
            is_term: false,
            termwidth,
            termheight,
            utf8,
            out: Vec::new(),
            termlines_used: 0,
            header_next: 0,
            header_printed: false,
            jw: JsonWrt::default(),
            last_root: None,
            walk_last_done: false,
        };
        // column.c init_table
        if !ctl.tab_columns.is_empty() {
            for props in &ctl.tab_columns {
                let ci = tb.new_column(None, 0);
                set_properties(&mut tb.cols[ci], props);
            }
        } else if let Some(names) = &ctl.tab_colnames {
            for n in names {
                tb.new_column(Some(n.clone()), 0);
            }
        } else {
            tb.noheadings = true;
        }
        if ctl.tab_colnames.is_some() || !ctl.tab_columns.is_empty() {
            tb.header_repeat = ctl.header_repeat;
            tb.noheadings = ctl.tab_noheadings;
        }
        tb
    }

    fn new_column(&mut self, name: Option<String>, flags: u32) -> usize {
        let data = self.cols.len();
        self.cols.push(TabCol {
            name,
            flags,
            data,
            ..TabCol::default()
        });
        data
    }

    fn hidden(&self, ci: usize) -> bool {
        self.cols[ci].has(FL_HIDDEN)
    }

    /// smartcolsP.h is_last_column: every later column is hidden.
    fn is_last_column(&self, ci: usize) -> bool {
        self.cols[ci + 1..].iter().all(|c| c.has(FL_HIDDEN))
    }

    fn is_tree(&self) -> bool {
        self.cols.iter().any(|c| c.has(FL_TREE))
    }

    fn cell(&self, ln: usize, ci: usize) -> Option<&str> {
        self.lines[ln]
            .cells
            .get(self.cols[ci].data)
            .and_then(|c| c.as_deref())
    }

    /// (branch, vertical, right) tree symbols for the codeset.
    fn symbols(&self) -> (&'static str, &'static str, &'static str) {
        if self.utf8 {
            ("\u{251c}\u{2500}", "\u{2502} ", "\u{2514}\u{2500}")
        } else {
            ("|-", "| ", "`-")
        }
    }

    fn is_last_child(&self, ln: usize) -> bool {
        match self.lines[ln].parent {
            Some(p) => self.lines[p].children.last() == Some(&ln),
            None => false,
        }
    }

    /// print.c tree_ascii_art_to_buffer(ln): the continuation art of every
    /// level from the first non-root ancestor down to `ln` itself.
    fn ancestors_art(&self, ln: usize) -> String {
        let (_, vertical, _) = self.symbols();
        let mut parts = Vec::new();
        let mut cur = ln;
        while let Some(p) = self.lines[cur].parent {
            parts.push(if self.is_last_child(cur) {
                "  "
            } else {
                vertical
            });
            cur = p;
        }
        parts.reverse();
        parts.concat()
    }

    /// print.c __cell_to_buffer: tree art + data for the tree column, and
    /// the art length (SCOLS_BUFPTR_TREEEND).
    fn cell_text(&self, ln: usize, ci: usize) -> (String, usize) {
        let data = self.cell(ln, ci).unwrap_or("");
        if !self.cols[ci].has(FL_TREE) || self.json {
            return (data.to_string(), 0);
        }
        let mut s = String::new();
        if let Some(p) = self.lines[ln].parent {
            let (branch, _, right) = self.symbols();
            s.push_str(&self.ancestors_art(p));
            s.push_str(if self.is_last_child(ln) {
                right
            } else {
                branch
            });
        }
        let art = s.len();
        s.push_str(data);
        (s, art)
    }

    /// The n-th visible column counted from the end (column.c
    /// get_last_visible_column).
    fn last_visible(&self, n: usize) -> Option<usize> {
        (0..self.cols.len())
            .rev()
            .filter(|&ci| !self.hidden(ci))
            .nth(n)
    }

    /// scols_line_is_ancestor(ln, start): `ln` is `start` or one of its
    /// ancestors.
    fn is_ancestor(&self, ln: usize, start: usize) -> bool {
        let mut cur = Some(start);
        while let Some(c) = cur {
            if c == ln {
                return true;
            }
            cur = self.lines[c].parent;
        }
        false
    }

    fn add_child(&mut self, parent: usize, child: usize) {
        if let Some(old) = self.lines[child].parent {
            self.lines[old].children.retain(|&c| c != child);
        }
        self.lines[parent].children.push(child);
        self.lines[child].parent = Some(parent);
    }

    /// scols_table_move_column(pre, cl) by data ids.
    fn move_column(&mut self, pre: Option<usize>, cl: usize) {
        let pos = |t: &Table, d: usize| t.cols.iter().position(|c| c.data == d);
        let Some(cpos) = pos(self, cl) else {
            return;
        };
        match pre {
            // 2.39.3 unlinks the column when it is moved behind itself
            // (a repeated -O entry); keep it where it is.
            Some(p) if p == cl => {}
            Some(p) => {
                let Some(ppos) = pos(self, p) else {
                    return;
                };
                if ppos + 1 == cpos {
                    return;
                }
                let col = self.cols.remove(cpos);
                let ppos = pos(self, p).unwrap_or(0);
                self.cols.insert(ppos + 1, col);
            }
            None => {
                if cpos == 0 {
                    return;
                }
                let col = self.cols.remove(cpos);
                self.cols.insert(0, col);
            }
        }
    }

    /// scols_walk_tree's last root: the last line that is not a child.
    fn compute_last_root(&mut self) {
        self.last_root = None;
        for ln in 0..self.lines.len() {
            if self.last_root.is_none() {
                self.last_root = Some(ln);
            }
            if self.lines[ln].parent.is_some() {
                continue;
            }
            self.last_root = Some(ln);
        }
    }

    /// scols_walk_tree order (roots in line order, children depth first)
    /// and the walk position of the last root.
    fn walk_order(&self) -> (Vec<usize>, Option<usize>) {
        let mut order = Vec::with_capacity(self.lines.len());
        let mut last_pos = None;
        for (ln, l) in self.lines.iter().enumerate() {
            if l.parent.is_some() {
                continue;
            }
            if self.last_root == Some(ln) {
                last_pos = Some(order.len());
            }
            let mut stack = vec![ln];
            while let Some(x) = stack.pop() {
                order.push(x);
                for &c in self.lines[x].children.iter().rev() {
                    stack.push(c);
                }
            }
        }
        (order, last_pos)
    }

    // ---- calculate.c ------------------------------------------------

    fn count_column_width(&mut self, ci: usize, order: &[usize]) {
        let utf8 = self.utf8;
        let mut st = WStat::default();
        let no_header = match &self.cols[ci].name {
            Some(n) => {
                st.width_min = mbs_width(n, utf8);
                false
            }
            None => true,
        };
        if st.width_min == 0 {
            st.width_min = 1;
        }
        let is_tree_col = self.cols[ci].has(FL_TREE);
        let mut widths = vec![0usize; self.lines.len()];
        let mut treeart = 0usize;
        for &ln in order {
            let (text, art) = self.cell_text(ln, ci);
            let len = mbs_width(&text, utf8);
            widths[ln] = len;
            st.width_max = st.width_max.max(len);
            if is_tree_col {
                treeart = treeart.max(mbs_width(&text[..art], utf8));
            }
        }
        let col = &mut self.cols[ci];
        let mut width = st.width_max;
        if width < st.width_min && !col.has(FL_STRICTWIDTH) {
            width = st.width_min;
        }
        if st.width_max == 0 && no_header && st.width_min == 1 && width <= 1 {
            width = 0;
            st.width_min = 0;
        }
        col.width = width;
        col.width_treeart = treeart;
        col.st = st;
        col.cell_widths = widths;
    }

    fn count_column_deviation(&mut self, ci: usize) {
        let n = self.lines.len();
        let widths = &self.cols[ci].cell_widths;
        let w = |ln: usize| widths.get(ln).copied().unwrap_or(0);
        let sum: usize = (0..n).map(w).sum();
        // integer division, as calculate.c assigns size_t sum / n
        let avg = sum.checked_div(n).unwrap_or(0) as f64;
        let dev = if n > 1 {
            let sqr: f64 = (0..n)
                .map(|ln| {
                    let d = w(ln) as f64 - avg;
                    d * d
                })
                .sum();
            sqrtroot(sqr / (n - 1) as f64)
        } else {
            0.0
        };
        let col = &mut self.cols[ci];
        col.st.width_avg = avg;
        col.st.width_deviation = dev;
    }

    fn deviation_key(&self, ci: usize) -> f64 {
        let st = &self.cols[ci].st;
        st.width_avg + 3.0 * st.width_deviation
    }

    fn sort_by_deviation(&self, order: &mut [usize]) {
        order.sort_by(|&a, &b| {
            self.deviation_key(a)
                .partial_cmp(&self.deviation_key(b))
                .unwrap_or(Ordering::Equal)
        });
    }

    /// calculate.c reduce_column: 1 = fits, 0 = continue, -1 = no stage.
    fn reduce_column(&mut self, ci: usize, width: &mut usize, stage: u32, nth: usize) -> i32 {
        if self.termwidth >= *width {
            return 1;
        }
        let termwidth = self.termwidth;
        let col = &mut self.cols[ci];
        if col.has(FL_HIDDEN) || col.width == col.st.width_min || col.width == 0 {
            return 0;
        }
        if col.has(FL_TREE) && *width <= col.width_treeart {
            return 0;
        }
        let org = col.width;
        let wanted = *width - termwidth;
        let is_trunc = col.has(FL_TRUNC) || col.has(FL_WRAP);
        let noext = col.has(FL_NOEXTREMES);
        let (avg, dev) = (col.st.width_avg, col.st.width_deviation);
        match stage {
            0 => {
                if (is_trunc || noext) && nth == 0 {
                    reduce_to_68(col, wanted);
                }
            }
            1 | 2 => {
                if !(stage == 1 && dev < avg / 2.0) && noext {
                    reduce_to_68(col, wanted);
                }
            }
            // relative width hints never reach a column table (see
            // set_properties), so the hint stages reduce nothing
            3 | 4 => {}
            5 | 6 => {
                if !(stage == 5 && dev < avg / 2.2) && (is_trunc || noext) {
                    let mut reduce = if nth == 0 { 3 } else { 1 };
                    if col.width < reduce || col.width - reduce < col.st.width_min {
                        reduce = col.width.saturating_sub(col.st.width_min);
                    }
                    col.width -= reduce;
                }
            }
            _ => return -1,
        }
        if col.width == 0 {
            col.flags |= FL_HIDDEN;
        }
        *width -= org - col.width;
        0
    }

    /// calculate.c __scols_calculate.
    fn calculate(&mut self) {
        let colsepsz = mbs_width(&self.colsep, self.utf8);
        let ncols = self.cols.len();
        let line_order: Vec<usize> = if self.is_tree() {
            self.compute_last_root();
            self.walk_order().0
        } else {
            (0..self.lines.len()).collect()
        };
        let mut width = 0usize;
        let mut width_min = 0usize;
        for ci in 0..ncols {
            if self.hidden(ci) {
                continue;
            }
            self.count_column_width(ci, &line_order);
            let sep = if self.is_last_column(ci) { 0 } else { colsepsz };
            width += self.cols[ci].width + sep;
            width_min += self.cols[ci].st.width_min + sep;
        }
        if !self.is_term {
            return;
        }
        let termwidth = self.termwidth;
        if width_min > termwidth && self.maxout {
            for ci in 0..ncols {
                if width_min <= termwidth {
                    break;
                }
                if self.hidden(ci) {
                    continue;
                }
                width_min -= 1;
                self.cols[ci].st.width_min = self.cols[ci].st.width_min.saturating_sub(1);
            }
        }
        let mut ignore_extremes = 0;
        for ci in 0..ncols {
            self.count_column_deviation(ci);
            if self.cols[ci].has(FL_NOEXTREMES) {
                ignore_extremes += 1;
            }
        }
        let last_cl = ncols - 1;
        let mut order: Vec<usize> = (0..ncols).collect();
        let mut sorted = false;
        let mut stage = 0u32;
        while width > termwidth {
            let org_width = width;
            if !sorted {
                self.sort_by_deviation(&mut order);
                sorted = true;
            }
            let mut rc = 0;
            for (n, &ci) in order.iter().rev().enumerate() {
                if !(width > termwidth && rc == 0) {
                    break;
                }
                rc = self.reduce_column(ci, &mut width, stage, n);
            }
            if rc != 0 {
                break;
            }
            if org_width == width {
                stage += 1;
                if stage > 6 {
                    // every column refused before reaching the switch:
                    // 2.39.3 loops forever here
                    break;
                }
            }
        }
        if width < termwidth {
            if ignore_extremes > 0 {
                if !sorted {
                    self.sort_by_deviation(&mut order);
                    sorted = true;
                }
                for &ci in order.iter().rev() {
                    let col = &mut self.cols[ci];
                    if !col.has(FL_NOEXTREMES) || col.has(FL_HIDDEN) {
                        continue;
                    }
                    if col.st.width_min == 0 && col.width == 0 {
                        continue;
                    }
                    let mut add = termwidth.wrapping_sub(width);
                    if add != 0
                        && col.st.width_max != 0
                        && col.width.wrapping_add(add) > col.st.width_max
                    {
                        // may wrap and shrink the column to its data width
                        add = col.st.width_max.wrapping_sub(col.width);
                    }
                    if add == 0 {
                        continue;
                    }
                    col.width = col.width.wrapping_add(add);
                    width = width.wrapping_add(add);
                    if width == termwidth {
                        break;
                    }
                }
            }
            let any_visible = (0..ncols).any(|ci| !self.hidden(ci));
            if width < termwidth && self.maxout {
                while width < termwidth && any_visible {
                    for &ci in order.iter().rev() {
                        if self.hidden(ci) {
                            continue;
                        }
                        self.cols[ci].width += 1;
                        width += 1;
                        if width == termwidth {
                            break;
                        }
                    }
                }
            } else if width < termwidth && !self.cols[last_cl].has(FL_RIGHT) {
                self.cols[last_cl].width += termwidth - width;
            }
        }
        let _ = sorted;
    }

    // ---- print.c ------------------------------------------------------

    fn pad(&mut self, n: usize) {
        self.out.extend(std::iter::repeat_n(b' ', n));
    }

    fn put_colsep(&mut self) {
        let sep = std::mem::take(&mut self.colsep);
        self.out.extend_from_slice(sep.as_bytes());
        self.colsep = sep;
    }

    fn has_pending_data(&self) -> bool {
        self.cols
            .iter()
            .any(|c| !c.has(FL_HIDDEN) && c.pending.is_some())
    }

    /// print.c step_pending_data: drop the bytes just printed.
    fn step_pending(&mut self, ci: usize, bytes: usize) {
        let col = &mut self.cols[ci];
        let exhausted = match &mut col.pending {
            Some(p) if bytes < p.len() => {
                p.drain(..bytes);
                false
            }
            Some(_) => true,
            None => false,
        };
        if exhausted {
            col.pending = None;
        }
    }

    fn print_json_data(&mut self, ci: usize, data: &str) {
        let name = self.cols[ci].name.clone();
        let name = name.as_deref();
        let jt = self.cols[ci].json_type;
        let (jw, out) = (&mut self.jw, &mut self.out);
        match jt {
            JsonType::Str => jw.value_s(out, name, data),
            JsonType::Number => jw.value_raw(out, name, data),
            JsonType::Boolean => {
                let v = !matches!(
                    data.bytes().next(),
                    None | Some(b'0') | Some(b'N') | Some(b'n')
                );
                jw.value_bool(out, name, v);
            }
            JsonType::ArrayString | JsonType::ArrayNumber => {
                jw.open(out, name, JsonKind::Array);
                jw.value_s(out, None, data);
                jw.close(out, JsonKind::Array);
            }
        }
    }

    /// print.c print_data (human output).
    fn print_data(&mut self, ci: usize, ln: Option<usize>, data: String) {
        if self.json {
            self.print_json_data(ci, &data);
            return;
        }
        let utf8 = self.utf8;
        let mut text = data;
        let mut len = mbs_width(&text, utf8);
        let mut width = self.cols[ci].width;
        let is_last = self.is_last_column(ci);
        let right = self.cols[ci].has(FL_RIGHT);
        let trunc = self.cols[ci].has(FL_TRUNC);
        if is_last && len < width && !self.maxout && !right {
            width = len;
        }
        let mut ok = true;
        if len > width && trunc {
            match mbs_truncate(&text, width, utf8) {
                Some((t, l)) => {
                    text = t;
                    len = l;
                }
                None => ok = false,
            }
        }
        if ok && len > width && self.cols[ci].has(FL_WRAP) {
            self.cols[ci].pending = (!text.is_empty()).then(|| text.clone().into_bytes());
            match mbs_truncate(&text, width, utf8) {
                Some((t, l)) => {
                    if !t.is_empty() {
                        self.step_pending(ci, t.len());
                    }
                    text = t;
                    len = l;
                }
                None => ok = false,
            }
        }
        if !ok {
            text.clear();
            len = 0;
        }
        if !text.is_empty() {
            if right {
                if len < width {
                    self.pad(width - len);
                }
                len = width;
            }
            self.out.extend_from_slice(text.as_bytes());
        }
        if !self.maxout && is_last {
            return;
        }
        if len < width {
            self.pad(width - len);
        }
        if len > width && !trunc {
            self.print_newline_padding(ci, ln);
        } else if !is_last {
            self.put_colsep();
        }
    }

    /// print.c print_empty_cell: padding, or the tree art of the line.
    fn print_empty_cell(&mut self, ci: usize, ln: Option<usize>) {
        let mut len_pad = 0;
        if let Some(ln) = ln {
            if self.cols[ci].has(FL_TREE) {
                let mut art = self.ancestors_art(ln);
                if !self.lines[ln].children.is_empty() && self.has_pending_data() {
                    art.push_str(self.symbols().1);
                }
                len_pad = mbs_width(&art, self.utf8);
                if len_pad > 0 {
                    self.out.extend_from_slice(art.as_bytes());
                }
            }
        }
        let is_last = self.is_last_column(ci);
        if !self.maxout && is_last {
            return;
        }
        let w = self.cols[ci].width;
        if len_pad < w {
            self.pad(w - len_pad);
        }
        if !is_last {
            self.put_colsep();
        }
    }

    /// print.c print_newline_padding: the next column starts on a new
    /// line under its own position.
    fn print_newline_padding(&mut self, ci: usize, ln: Option<usize>) {
        self.out.push(b'\n');
        self.termlines_used += 1;
        for i in 0..=ci {
            self.print_empty_cell(i, ln);
        }
    }

    /// print.c print_pending_data: the next chunk of a wrapped cell.
    fn print_pending_data(&mut self, ci: usize) {
        let width = self.cols[ci].width;
        let Some(data) = self.cols[ci].pending.clone() else {
            return;
        };
        if width == 0 {
            self.cols[ci].pending = None;
            return;
        }
        let utf8 = self.utf8;
        let (mut text, mut len, mut bytes) = match std::str::from_utf8(&data) {
            Ok(s) => match mbs_truncate(s, width, utf8) {
                Some((t, l)) => {
                    let n = t.len();
                    (t.into_bytes(), l, n)
                }
                None => {
                    self.cols[ci].pending = None;
                    return;
                }
            },
            Err(_) => (data.clone(), width, data.len()),
        };
        if bytes == 0 {
            // a character wider than the column: 2.39.3 never advances
            // and prints blank lines forever; emit it overflowing instead
            let s = String::from_utf8_lossy(&data);
            if let Some(ch) = s.chars().next() {
                text = ch.to_string().into_bytes();
                len = wcwidth(ch, utf8).max(0) as usize;
                bytes = ch.len_utf8();
            } else {
                bytes = data.len();
            }
        }
        self.step_pending(ci, bytes);
        self.out.extend_from_slice(&text);
        let is_last = self.is_last_column(ci);
        if !self.maxout && is_last {
            return;
        }
        if len < width {
            self.pad(width - len);
        }
        if !is_last {
            self.put_colsep();
        }
    }

    /// print.c print_line, wrapped-cell continuation lines included.
    fn print_line(&mut self, ln: usize) {
        let mut pending = false;
        for ci in 0..self.cols.len() {
            if self.hidden(ci) {
                continue;
            }
            let (text, _) = self.cell_text(ln, ci);
            self.print_data(ci, Some(ln), text);
            if self.cols[ci].pending.is_some() {
                pending = true;
            }
        }
        while pending {
            pending = false;
            self.out.push(b'\n');
            self.termlines_used += 1;
            for ci in 0..self.cols.len() {
                if self.hidden(ci) {
                    continue;
                }
                if self.cols[ci].pending.is_some() {
                    self.print_pending_data(ci);
                    if self.cols[ci].pending.is_some() {
                        pending = true;
                    }
                } else {
                    self.print_empty_cell(ci, Some(ln));
                }
            }
        }
    }

    fn print_header(&mut self) {
        if (self.header_printed && !self.header_repeat)
            || self.noheadings
            || self.json
            || self.lines.is_empty()
        {
            return;
        }
        for ci in 0..self.cols.len() {
            if self.hidden(ci) {
                continue;
            }
            let name = self.cols[ci].name.clone().unwrap_or_default();
            self.print_data(ci, None, name);
        }
        self.out.push(b'\n');
        self.termlines_used += 1;
        self.header_printed = true;
        self.header_next = self.termlines_used + self.termheight;
    }

    fn print_range(&mut self) {
        let n = self.lines.len();
        for ln in 0..n {
            let last = ln + 1 == n;
            if self.json {
                self.jw.open(&mut self.out, None, JsonKind::Object);
            }
            self.print_line(ln);
            if self.json {
                self.jw.close(&mut self.out, JsonKind::Object);
            } else if !last {
                self.out.push(b'\n');
                self.termlines_used += 1;
            }
            if !last && (!self.header_repeat || self.header_next <= self.termlines_used) {
                self.print_header();
            }
        }
    }

    /// walk.c scols_walk_is_last.
    fn walk_is_last(&self, ln: usize) -> bool {
        if !self.walk_last_done || !self.lines[ln].children.is_empty() {
            return false;
        }
        let Some(mut parent) = self.lines[ln].parent else {
            return self.last_root == Some(ln);
        };
        if !self.is_last_child(ln) {
            return false;
        }
        loop {
            if self.lines[parent].parent.is_some() && !self.is_last_child(parent) {
                return false;
            }
            match self.lines[parent].parent {
                Some(p) => parent = p,
                None => break,
            }
        }
        self.last_root == Some(parent)
    }

    /// print.c print_tree_line.
    fn print_tree_line(&mut self, ln: usize) {
        if self.json {
            self.jw.open(&mut self.out, None, JsonKind::Object);
        }
        self.print_line(ln);
        if !self.lines[ln].children.is_empty() {
            if self.json {
                self.jw
                    .open(&mut self.out, Some("children"), JsonKind::Array);
            } else {
                self.out.push(b'\n');
                self.termlines_used += 1;
            }
            return;
        }
        if self.json {
            let mut cur = Some(ln);
            while let Some(c) = cur {
                let is_child = self.lines[c].parent.is_some();
                let last = if is_child {
                    self.is_last_child(c)
                } else {
                    self.last_root == Some(c)
                };
                self.jw.close(&mut self.out, JsonKind::Object);
                if last && is_child {
                    self.jw.close(&mut self.out, JsonKind::Array);
                }
                if !last {
                    break;
                }
                cur = self.lines[c].parent;
            }
        } else if !self.walk_is_last(ln) {
            self.out.push(b'\n');
            self.termlines_used += 1;
        }
    }

    fn print_tree(&mut self) {
        self.compute_last_root();
        let (order, last_pos) = self.walk_order();
        self.walk_last_done = false;
        for (k, &ln) in order.iter().enumerate() {
            if Some(k) == last_pos {
                self.walk_last_done = true;
            }
            self.print_tree_line(ln);
        }
        self.walk_last_done = false;
    }

    /// print-api.c scols_print_table; false is -EINVAL (no columns).
    fn print(&mut self) -> bool {
        if self.cols.is_empty() {
            return false;
        }
        self.header_printed = false;
        if !self.is_term || self.json || self.is_tree() {
            self.header_repeat = false;
        }
        if !self.json {
            self.calculate();
        }
        if self.json {
            let name = self.name.clone();
            self.jw.open(&mut self.out, None, JsonKind::Object);
            self.jw.open(&mut self.out, Some(&name), JsonKind::Array);
        }
        self.print_header();
        if self.is_tree() {
            self.print_tree();
        } else {
            self.print_range();
        }
        if self.json {
            self.jw.close(&mut self.out, JsonKind::Array);
            self.jw.close(&mut self.out, JsonKind::Object);
        } else {
            self.out.push(b'\n');
        }
        true
    }
}

// ---------------------------------------------------------------------
// column.c
// ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    FillCols,
    FillRows,
    Table,
    Simple,
}

struct Control {
    mode: Mode,
    termwidth: Option<usize>,
    tab_colnames: Option<Vec<String>>,
    tab_name: Option<String>,
    tab_order: Option<String>,
    tab_columns: Vec<String>,
    colright: Option<String>,
    coltrunc: Option<String>,
    colnoextrem: Option<String>,
    colwrap: Option<String>,
    colhide: Option<String>,
    tree: Option<String>,
    tree_id: Option<String>,
    tree_parent: Option<String>,
    input_separator: Vec<char>,
    output_separator: String,
    maxncols: usize,
    greedy: bool,
    json: bool,
    header_repeat: bool,
    hide_unnamed: bool,
    maxout: bool,
    keep_empty_lines: bool,
    tab_noheadings: bool,
}

impl Default for Control {
    fn default() -> Self {
        Control {
            mode: Mode::FillCols,
            termwidth: None,
            tab_colnames: None,
            tab_name: None,
            tab_order: None,
            tab_columns: Vec::new(),
            colright: None,
            coltrunc: None,
            colnoextrem: None,
            colwrap: None,
            colhide: None,
            tree: None,
            tree_id: None,
            tree_parent: None,
            input_separator: vec!['\t', ' '],
            output_separator: "  ".to_string(),
            maxncols: 0,
            greedy: true,
            json: false,
            header_repeat: false,
            hide_unnamed: false,
            maxout: false,
            keep_empty_lines: false,
            tab_noheadings: false,
        }
    }
}

/// column.c local_wcstok over a whole line: greedy (wcstok on the
/// default "\t ") collapses delimiter runs; `-s` splits on every
/// delimiter and keeps empty cells. With `-l N` the N-th cell is the
/// rest of the line from its start.
fn split_tokens(line: &str, ctl: &Control) -> Vec<String> {
    let sep = &ctl.input_separator;
    let is_sep = |c: char| sep.contains(&c);
    let maxn = ctl.maxncols;
    let mut out = Vec::new();
    if ctl.greedy {
        let mut pos = 0;
        while let Some(rel) = line[pos..].find(|c: char| !is_sep(c)) {
            let start = pos + rel;
            if maxn > 0 && out.len() + 1 == maxn {
                out.push(line[start..].to_string());
                break;
            }
            let end = line[start..].find(is_sep).map_or(line.len(), |i| start + i);
            out.push(line[start..end].to_string());
            if maxn > 0 && out.len() == maxn {
                break;
            }
            pos = end;
        }
        return out;
    }
    let mut start = 0;
    loop {
        if maxn > 0 && out.len() + 1 == maxn {
            out.push(line[start..].to_string());
            break;
        }
        match line[start..].find(is_sep) {
            None => {
                out.push(line[start..].to_string());
                break;
            }
            Some(i) => {
                let end = start + i;
                out.push(line[start..end].to_string());
                start = end + line[end..].chars().next().map_or(1, char::len_utf8);
            }
        }
        if maxn > 0 && out.len() == maxn {
            break;
        }
    }
    out
}

/// Everything read_input accumulates.
struct Input {
    tab: Option<Table>,
    ents: Vec<String>,
    maxlength: usize,
    utf8: bool,
    termwidth: usize,
    termheight: usize,
}

impl Input {
    fn table(&mut self, ctl: &Control) -> &mut Table {
        let (utf8, termwidth, termheight) = (self.utf8, self.termwidth, self.termheight);
        self.tab
            .get_or_insert_with(|| Table::new(ctl, utf8, termwidth, termheight))
    }

    /// column.c add_line_to_table.
    fn add_line_to_table(&mut self, ctl: &Control, line: &str) -> Result<(), String> {
        let toks = split_tokens(line, ctl);
        let tb = self.table(ctl);
        let mut ln: Option<usize> = None;
        for (n, tok) in toks.into_iter().enumerate() {
            if tb.cols.len() < n + 1 {
                if tb.json && !ctl.hide_unnamed {
                    return Err(format!(
                        "line {}: for JSON the name of the column {} is required",
                        tb.lines.len() + 1,
                        n + 1
                    ));
                }
                tb.new_column(None, if ctl.hide_unnamed { FL_HIDDEN } else { 0 });
            }
            let li = match ln {
                Some(li) => li,
                None => {
                    tb.lines.push(TabLine::default());
                    ln = Some(tb.lines.len() - 1);
                    tb.lines.len() - 1
                }
            };
            let cells = &mut tb.lines[li].cells;
            if cells.len() < n + 1 {
                cells.resize(n + 1, None);
            }
            cells[n] = Some(tok);
        }
        Ok(())
    }

    /// One input line (column.c read_input loop body).
    fn add_raw_line(&mut self, ctl: &Control, raw: &[u8]) -> Result<(), String> {
        let line = match raw.iter().position(|&b| b == 0) {
            Some(i) => &raw[..i],
            None => raw,
        };
        if line.iter().all(|&b| is_c_space(b)) {
            if ctl.keep_empty_lines {
                if ctl.mode == Mode::Table {
                    self.table(ctl).lines.push(TabLine::default());
                } else {
                    self.ents.push(String::new());
                }
            }
            return Ok(());
        }
        let text = decode_line(line, self.utf8);
        match ctl.mode {
            Mode::Table => self.add_line_to_table(ctl, &text)?,
            Mode::FillCols | Mode::FillRows => {
                self.maxlength = self.maxlength.max(fill_width(&text, self.utf8));
                self.ents.push(text);
            }
            Mode::Simple => {}
        }
        Ok(())
    }

    fn read(&mut self, ctl: &Control, content: &[u8]) -> Result<(), String> {
        let mut start = 0;
        while start < content.len() {
            let end = content[start..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(content.len(), |i| start + i);
            self.add_raw_line(ctl, &content[start..end])?;
            start = end + 1;
        }
        Ok(())
    }
}

/// column.c string_to_column.
fn string_to_column(tb: &Table, s: &str) -> Result<usize, String> {
    let ci = if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        let n = strtou32(s).map_err(|e| num_error_text("failed to parse column", s, e))?;
        let idx = n.wrapping_sub(1) as usize;
        (idx < tb.cols.len()).then_some(idx)
    } else if s == "-1" {
        tb.last_visible(0)
    } else {
        tb.cols.iter().position(|c| c.name.as_deref() == Some(s))
    };
    ci.ok_or_else(|| format!("undefined column name '{s}'"))
}

/// column.c apply_columnflag_from_list.
fn apply_columnflag_from_list(tb: &mut Table, list: &str, flag: u32) -> Result<(), String> {
    if list == "0" {
        for c in &mut tb.cols {
            c.flags |= flag;
        }
        return Ok(());
    }
    let mut unnamed = false;
    for one in strv_split(list) {
        if one == "-" {
            unnamed = true;
            continue;
        }
        if one.contains('-') {
            if let Some((low, up)) = parse_range(&one) {
                let ncols = tb.cols.len() as i64;
                // beyond these bounds every lookup is NULL anyway
                let mut low = low.max(-(ncols + 1));
                let up = up.min(ncols);
                while low <= up {
                    let ci = if low < 0 {
                        tb.last_visible((-low - 1) as usize)
                    } else if low >= 1 {
                        Some((low - 1) as usize)
                    } else {
                        None
                    };
                    if let Some(ci) = ci {
                        tb.cols[ci].flags |= flag;
                    }
                    low += 1;
                }
                continue;
            }
        }
        let ci = string_to_column(tb, &one)?;
        tb.cols[ci].flags |= flag;
    }
    if unnamed {
        for c in &mut tb.cols {
            if c.name.is_none() {
                c.flags |= flag;
            }
        }
    }
    Ok(())
}

/// column.c create_tree.
fn create_tree(ctl: &Control, tb: &mut Table) -> Result<(), String> {
    let cl_tree = string_to_column(tb, ctl.tree.as_deref().unwrap_or(""))?;
    let cl_p = string_to_column(tb, ctl.tree_parent.as_deref().unwrap_or(""))?;
    let cl_i = string_to_column(tb, ctl.tree_id.as_deref().unwrap_or(""))?;
    tb.cols[cl_tree].flags |= FL_TREE;
    let n = tb.lines.len();
    for li in 0..n {
        let Some(id) = tb.cell(li, cl_i).map(str::to_string) else {
            continue;
        };
        for ln in 0..n {
            match tb.cell(ln, cl_p) {
                Some(parent) if parent == id => {}
                _ => continue,
            }
            if tb.is_ancestor(ln, li) {
                continue;
            }
            tb.add_child(li, ln);
        }
    }
    Ok(())
}

/// column.c modify_table.
fn modify_table(ctl: &Control, tb: &mut Table, termwidth: usize) -> Result<(), String> {
    if termwidth > 0 {
        tb.termwidth = termwidth;
        tb.is_term = true;
    }
    let lists = [
        (&ctl.colhide, FL_HIDDEN),
        (&ctl.colright, FL_RIGHT),
        (&ctl.coltrunc, FL_TRUNC),
        (&ctl.colnoextrem, FL_NOEXTREMES),
        (&ctl.colwrap, FL_WRAP),
    ];
    for (list, flag) in lists {
        if let Some(l) = list {
            apply_columnflag_from_list(tb, l, flag)?;
        }
    }
    if ctl.colnoextrem.is_none() {
        if let Some(ci) = tb.last_visible(0) {
            tb.cols[ci].flags |= FL_NOEXTREMES;
        }
    }
    if ctl.tree.is_some() {
        create_tree(ctl, tb)?;
    }
    if let Some(order) = &ctl.tab_order {
        let mut wanted = Vec::new();
        for one in strv_split(order) {
            wanted.push(tb.cols[string_to_column(tb, &one)?].data);
        }
        let mut last: Option<usize> = None;
        for w in wanted {
            tb.move_column(last, w);
            last = Some(w);
        }
    }
    Ok(())
}

/// column.c columnate_fillcols / columnate_fillrows / simple_print.
fn print_fill(
    mode: Mode,
    termwidth: usize,
    ents: &[String],
    maxlength: usize,
    utf8: bool,
) -> Vec<u8> {
    let mut out = String::new();
    let nents = ents.len();
    let tab_stop = |n: usize| (n + 8) & !7usize;
    match mode {
        Mode::Simple | Mode::Table => {
            for e in ents {
                out.push_str(e);
                out.push('\n');
            }
        }
        Mode::FillCols => {
            let pitch = tab_stop(maxlength);
            let numcols = (termwidth / pitch).max(1);
            let numrows = nents.div_ceil(numcols);
            for row in 0..numrows {
                let mut endcol = pitch;
                let mut chcnt = 0usize;
                let mut base = row;
                for _ in 0..numcols {
                    out.push_str(&ents[base]);
                    chcnt += fill_width(&ents[base], utf8);
                    base += numrows;
                    if base >= nents {
                        break;
                    }
                    while tab_stop(chcnt) <= endcol {
                        out.push('\t');
                        chcnt = tab_stop(chcnt);
                    }
                    endcol += pitch;
                }
                out.push('\n');
            }
        }
        Mode::FillRows => {
            // no clamp to one column here (column.c:675): a pitch wider
            // than the output keeps every entry on one line
            let pitch = tab_stop(maxlength);
            let numcols = termwidth / pitch;
            let mut endcol = pitch;
            let mut chcnt = 0usize;
            let mut col = 0usize;
            for (idx, ent) in ents.iter().enumerate() {
                out.push_str(ent);
                chcnt += fill_width(ent, utf8);
                if idx + 1 == nents {
                    break;
                }
                col += 1;
                if col == numcols {
                    chcnt = 0;
                    col = 0;
                    endcol = pitch;
                    out.push('\n');
                } else {
                    while tab_stop(chcnt) <= endcol {
                        out.push('\t');
                        chcnt = tab_stop(chcnt);
                    }
                    endcol += pitch;
                }
            }
            if chcnt > 0 {
                out.push('\n');
            }
        }
    }
    out.into_bytes()
}

pub fn column_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut ctl = Control::default();
    let mut g = Getopt::new(args);
    let mut excl = [None; 3];
    let utf8 = utf8_locale(ctx);
    loop {
        let (c, optarg) = match g.next_opt(ctx) {
            Ok(Some(o)) => o,
            Ok(None) => break,
            Err(msg) => {
                usage_error(ctx, io, "column", &msg)?;
                return Ok(1);
            }
        };
        if let Some(list) = exclusive_violation(c, &mut excl) {
            writeln!(io.stderr, "column: mutually exclusive arguments:{list}")?;
            return Ok(1);
        }
        let arg = optarg.unwrap_or_default();
        match c {
            'C' => ctl.tab_columns.push(arg),
            'c' => {
                if arg == "unlimited" {
                    ctl.termwidth = Some(0);
                } else {
                    match strtou32(&arg) {
                        Ok(v) => ctl.termwidth = Some(v as usize),
                        Err(e) => {
                            let msg = num_error_text("invalid columns argument", &arg, e);
                            writeln!(io.stderr, "column: {msg}")?;
                            return Ok(1);
                        }
                    }
                }
            }
            'd' => ctl.tab_noheadings = true,
            'E' => ctl.colnoextrem = Some(arg),
            'e' => ctl.header_repeat = true,
            'H' => {
                ctl.hide_unnamed = has_unnamed(&arg);
                ctl.colhide = Some(arg);
            }
            'i' => ctl.tree_id = Some(arg),
            'J' => {
                ctl.json = true;
                ctl.mode = Mode::Table;
            }
            'L' => ctl.keep_empty_lines = true,
            'l' => match strtou32(&arg) {
                Ok(0) => {
                    writeln!(io.stderr, "column: columns limit must be greater than zero")?;
                    return Ok(1);
                }
                Ok(v) => ctl.maxncols = v as usize,
                Err(e) => {
                    let msg = num_error_text("invalid columns limit argument", &arg, e);
                    writeln!(io.stderr, "column: {msg}")?;
                    return Ok(1);
                }
            },
            'N' => ctl.tab_colnames = Some(strv_split(&arg)),
            'n' => ctl.tab_name = Some(arg),
            'm' => ctl.maxout = true,
            'O' => ctl.tab_order = Some(arg),
            'o' => ctl.output_separator = arg,
            'p' => ctl.tree_parent = Some(arg),
            'R' => ctl.colright = Some(arg),
            'r' => ctl.tree = Some(arg),
            's' => {
                if !utf8 && !arg.is_ascii() {
                    writeln!(
                        io.stderr,
                        "column: failed to use input separator: Invalid or incomplete multibyte or wide character"
                    )?;
                    return Ok(1);
                }
                ctl.input_separator = arg.chars().collect();
                ctl.greedy = false;
            }
            'T' => ctl.coltrunc = Some(arg),
            't' => ctl.mode = Mode::Table,
            'W' => ctl.colwrap = Some(arg),
            'x' => ctl.mode = Mode::FillRows,
            'h' => {
                io.stdout.write_all(HELP.as_bytes())?;
                return Ok(0);
            }
            'V' => {
                io.stdout.write_all(VERSION.as_bytes())?;
                return Ok(0);
            }
            _ => return Ok(1),
        }
    }
    let operands = std::mem::take(&mut g.operands);

    // get_terminal_width(80): COLUMNS, else 80 (the library never sees a
    // terminal); termheight likewise from LINES, else 24
    let default_width = env_int(ctx, "COLUMNS").unwrap_or(80);
    let termwidth = ctl.termwidth.unwrap_or(default_width);
    let termheight = env_int(ctx, "LINES").unwrap_or(24);

    if ctl.tree.is_some() {
        ctl.mode = Mode::Table;
        if ctl.tree_parent.is_none() || ctl.tree_id.is_none() {
            writeln!(
                io.stderr,
                "column: options --tree-id and --tree-parent are required for tree formatting"
            )?;
            return Ok(1);
        }
    }
    let any_table_option = ctl.tab_order.is_some()
        || ctl.tab_name.is_some()
        || ctl.colwrap.is_some()
        || ctl.colhide.is_some()
        || ctl.coltrunc.is_some()
        || ctl.colnoextrem.is_some()
        || ctl.colright.is_some()
        || ctl.tab_colnames.is_some()
        || !ctl.tab_columns.is_empty();
    if ctl.mode != Mode::Table && any_table_option {
        writeln!(
            io.stderr,
            "column: option --table required for all --table-*"
        )?;
        return Ok(1);
    }
    if ctl.tab_colnames.is_none() && ctl.tab_columns.is_empty() && ctl.json {
        writeln!(
            io.stderr,
            "column: option --table-columns or --table-column required for --json"
        )?;
        return Ok(1);
    }

    let mut input = Input {
        tab: None,
        ents: Vec::new(),
        maxlength: 0,
        utf8,
        termwidth: default_width,
        termheight,
    };
    let mut eval = 0u32;
    if operands.is_empty() {
        let mut buf = Vec::new();
        io.stdin.read_to_end(&mut buf)?;
        if let Err(msg) = input.read(&ctl, &buf) {
            writeln!(io.stderr, "column: {msg}")?;
            return Ok(1);
        }
    } else {
        let mut files: Vec<String> = Vec::new();
        for op in &operands {
            let arg = op.to_string_lossy().into_owned();
            if glob::contains_wildcard(&arg) {
                if let Some(found) = glob::glob_expand_in(ctx, &arg) {
                    if !found.is_empty() {
                        files.extend(found);
                        continue;
                    }
                }
            }
            files.push(arg);
        }
        for file in &files {
            let resolved = fsutil::resolve(ctx, file);
            if !file.is_empty() && fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
                // the oracle opens a directory and fails at getline()
                writeln!(io.stderr, "column: read failed: Is a directory")?;
                return Ok(1);
            }
            let data = if file.is_empty() {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            } else {
                fs::read(&resolved)
            };
            match data {
                Ok(buf) => {
                    if let Err(msg) = input.read(&ctl, &buf) {
                        writeln!(io.stderr, "column: {msg}")?;
                        return Ok(1);
                    }
                }
                Err(e) => {
                    let reason = fsutil::gnu_open_reason(ctx, file, &e, false);
                    writeln!(io.stderr, "column: {file}: {reason}")?;
                    eval += 1;
                }
            }
        }
    }

    if ctl.mode == Mode::Table {
        if let Some(mut tb) = input.tab.take() {
            if !tb.lines.is_empty() {
                if let Err(msg) = modify_table(&ctl, &mut tb, termwidth) {
                    writeln!(io.stderr, "column: {msg}")?;
                    return Ok(1);
                }
                // column.c:986: eval is replaced by the print status
                eval = if tb.print() { 0 } else { 1 };
                io.stdout.write_all(&tb.out)?;
            }
        }
        return Ok(u32::from(eval != 0));
    }
    if input.ents.is_empty() {
        // column.c:976-977 exit(eval): the count of failed operands
        return Ok(eval & 0xff);
    }
    let mode = if input.maxlength >= termwidth {
        Mode::Simple
    } else {
        ctl.mode
    };
    let out = print_fill(mode, termwidth, &input.ents, input.maxlength, utf8);
    io.stdout.write_all(&out)?;
    Ok(u32::from(eval != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_env(env: &[(&str, &str)], args: &[&str], stdin: &[u8]) -> (u32, String, String) {
        let mut sc = ScratchCtx::new("column");
        for (k, v) in env {
            sc.env.set(k, v);
        }
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        io.input = std::io::Cursor::new(stdin.to_vec());
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = column_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
        run_env(&[], args, stdin.as_bytes())
    }

    const T1: &str = "a 1 x\nbb 22 yy\nccc 333 zzz\n";

    #[test]
    fn help_and_version_are_util_linux_text() {
        let (rc, out, err) = run(&["--help"], "");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, HELP);
        assert!(out.starts_with("\nUsage:\n column [options] [<file>...]\n"));
        assert!(out.ends_with("\nFor more details see column(1).\n"));
        assert_eq!(run(&["-h"], "").1, HELP);
        assert_eq!(run(&["-V"], ""), (0, VERSION.to_string(), String::new()));
        assert_eq!(run(&["--version"], "").1, "column from util-linux 2.39.3\n");
        // getopt order: a cluster's -V, and the first of help/error wins
        assert_eq!(run(&["-tV"], "").1, VERSION);
        assert_eq!(run(&["-h", "--bogus"], "").1, HELP);
        let (rc, out, err) = run(&["--bogus", "-h"], "");
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(
            err,
            "column: unrecognized option '--bogus'\nTry 'column --help' for more information.\n"
        );
    }

    #[test]
    fn getopt_diagnostics_match_glibc() {
        let (rc, _, err) = run(&["--table-c", "X"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "column: option '--table-c' is ambiguous; possibilities: '--table-columns' \
             '--table-column' '--table-columns-limit'\nTry 'column --help' for more information.\n"
        );
        let (_, _, err) = run(&["--table-c=X"], "");
        assert!(err.starts_with("column: option '--table-c=X' is ambiguous;"));
        let (_, _, err) = run(&["--tree-", "x"], "");
        assert!(err.contains("possibilities: '--tree-id' '--tree-parent'\n"));
        let (_, _, err) = run(&["--o", "x"], "");
        assert!(err.contains("possibilities: '--output-separator' '--output-width'\n"));
        // unique abbreviations resolve
        assert_eq!(run(&["--co", "20"], T1).0, 0);
        assert_eq!(run(&["--output-w=3"], "a 1\n").1, "a 1\n");
        let (_, _, err) = run(&["-c"], "");
        assert!(err.starts_with("column: option requires an argument -- 'c'\n"));
        let (_, _, err) = run(&["--output-width"], "");
        assert!(err.starts_with("column: option '--output-width' requires an argument\n"));
        let (_, _, err) = run(&["--table=1"], "");
        assert!(err.starts_with("column: option '--table' doesn't allow an argument\n"));
        let (_, _, err) = run(&["-Z"], "");
        assert!(err.starts_with("column: invalid option -- 'Z'\n"));
    }

    #[test]
    fn width_arguments_follow_strtou32_or_err() {
        // leading whitespace and '+' are accepted
        assert_eq!(
            run(&["-c", " 20"], T1),
            (0, "a 1 x\nbb 22 yy\nccc 333 zzz\n".into(), String::new())
        );
        assert_eq!(run(&["-c", "\t7"], "a\n").0, 0);
        assert_eq!(run(&["-c", "+20"], T1).0, 0);
        assert_eq!(run(&["-c", "-0"], "a 1\n").0, 0);
        let bad = |v: &str| run(&["-c", v], T1).2;
        assert_eq!(
            bad("-5"),
            "column: invalid columns argument: '-5': Numerical result out of range\n"
        );
        assert_eq!(
            bad("-5x"),
            "column: invalid columns argument: '-5x': Numerical result out of range\n"
        );
        assert_eq!(
            bad("99999999999"),
            "column: invalid columns argument: '99999999999': Numerical result out of range\n"
        );
        assert_eq!(
            bad("4294967296"),
            "column: invalid columns argument: '4294967296': Numerical result out of range\n"
        );
        assert_eq!(bad("abc"), "column: invalid columns argument: 'abc'\n");
        assert_eq!(bad(""), "column: invalid columns argument: ''\n");
        assert_eq!(bad("20x"), "column: invalid columns argument: '20x'\n");
        assert_eq!(bad("5 "), "column: invalid columns argument: '5 '\n");
        assert_eq!(bad("0x10"), "column: invalid columns argument: '0x10'\n");
        assert_eq!(
            run(&["-c", "4294967295"], T1).1,
            "a 1 x\t\tbb 22 yy\tccc 333 zzz\n"
        );
        assert_eq!(
            run(&["-t", "-l", "-1"], T1).2,
            "column: invalid columns limit argument: '-1': Numerical result out of range\n"
        );
        assert_eq!(
            run(&["-t", "-l", "0"], T1).2,
            "column: columns limit must be greater than zero\n"
        );
        assert_eq!(
            run(&["-t", "-l", " 2"], T1).1,
            "a    1 x\nbb   22 yy\nccc  333 zzz\n"
        );
    }

    #[test]
    fn exclusive_options_and_errors_in_argv_order() {
        assert_eq!(
            run(&["-c", "abc", "-x", "-t"], "").2,
            "column: invalid columns argument: 'abc'\n"
        );
        assert_eq!(
            run(&["-t", "-x", "-c", "abc"], "").2,
            "column: mutually exclusive arguments: --table --fillrows\n"
        );
        assert_eq!(
            run(&["-N", "a", "-C", "name=b"], "").2,
            "column: mutually exclusive arguments: --table-column --table-columns\n"
        );
        assert_eq!(
            run(&["-J", "-x"], "").2,
            "column: mutually exclusive arguments: --json --fillrows\n"
        );
        assert_eq!(
            run(&["-t", "-t", "-J"], "").2,
            "column: option --table-columns or --table-column required for --json\n"
        );
    }

    #[test]
    fn empty_separators() {
        // -o "": the columns touch; -s "": the whole line is one cell
        assert_eq!(
            run(&["-t", "-o", ""], T1).1,
            "a  1  x\nbb 22 yy\nccc333zzz\n"
        );
        assert_eq!(
            run(&["-t", "-s", ""], T1).1,
            "a 1 x\nbb 22 yy\nccc 333 zzz\n"
        );
        assert_eq!(
            run(&["-t", "-s", "", "-N", "A"], T1).1,
            "A\na 1 x\nbb 22 yy\nccc 333 zzz\n"
        );
        assert_eq!(run(&["-t", "-o", "|"], "a 1\nbb 22\n").1, "a |1\nbb|22\n");
    }

    #[test]
    fn undefined_column_names_fail() {
        for opt in ["-R", "-O", "-H", "-T", "-W", "-E"] {
            let (rc, out, err) = run(&["-t", "-N", "A,B,C", opt, "foo"], T1);
            assert_eq!((rc, out.as_str()), (1, ""), "{opt}");
            assert_eq!(err, "column: undefined column name 'foo'\n", "{opt}");
        }
        assert_eq!(
            run(&["-t", "-N", "A,B,C", "-R", "7"], T1).2,
            "column: undefined column name '7'\n"
        );
        assert_eq!(
            run(&["-t", "-N", "A,B,C", "-R", "0,1"], T1).2,
            "column: undefined column name '0'\n"
        );
        assert_eq!(
            run(&["-t", "-R", "2-"], T1).2,
            "column: undefined column name '2-'\n"
        );
        assert_eq!(
            run(&["-t", "-N", "A,B,C", "-O", "2-3"], T1).2,
            "column: undefined column name '2-3'\n"
        );
        // no input lines: the table is never modified, so no error
        assert_eq!(
            run(&["-t", "-R", "foo"], ""),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn column_lists_take_all_last_and_ranges() {
        assert_eq!(
            run(&["-t", "-R", "0"], T1).1,
            "  a    1    x\n bb   22   yy\nccc  333  zzz\n"
        );
        assert_eq!(
            run(&["-t", "-R", "-1"], T1).1,
            "a    1      x\nbb   22    yy\nccc  333  zzz\n"
        );
        assert_eq!(
            run(&["-t", "-R", "-2"], T1).1,
            "a      1  x\nbb    22  yy\nccc  333  zzz\n"
        );
        assert_eq!(
            run(&["-t", "-R", "-3--1"], T1).1,
            run(&["-t", "-R", "0"], T1).1
        );
        assert_eq!(
            run(&["-t", "-R", "0-1"], T1).1,
            "  a  1    x\n bb  22   yy\nccc  333  zzz\n"
        );
        assert_eq!(
            run(&["-t", "-R", "2-9"], T1).1,
            "a      1    x\nbb    22   yy\nccc  333  zzz\n"
        );
        assert_eq!(
            run(&["-t", "-N", "A,B,C", "-H", "C", "-R", "-1"], T1).1,
            "A      B\na      1\nbb    22\nccc  333\n"
        );
        assert_eq!(
            run(&["-t", "-N", "A,B,C", "-R", "A,C"], T1).1,
            "  A  B      C\n  a  1      x\n bb  22    yy\nccc  333  zzz\n"
        );
        assert_eq!(run(&["-t", "-N", "A,B,C", "-H", "0"], T1).1, "\n\n\n\n");
        assert_eq!(run(&["-t", "-H", "-"], T1).1, "\n\n\n");
        assert_eq!(
            run(&["-t", "-N", "A", "-R", "-,A"], T1).1,
            "  A       \n  a    1    x\n bb   22   yy\nccc  333  zzz\n"
        );
        assert_eq!(
            run(&["-t", "-N", "A,B,C", "-O", "C,A"], T1).1,
            "C    A    B\nx    a    1\nyy   bb   22\nzzz  ccc  333\n"
        );
    }

    const TREE: &str = "1 0 root\n2 1 child1\n3 1 child2\n4 2 grandchild\n5 0 other\n";

    #[test]
    fn tree_mode_draws_the_tree() {
        let (rc, out, _) = run(
            &[
                "-t",
                "-N",
                "ID,PARENT,NAME",
                "-r",
                "NAME",
                "-i",
                "ID",
                "-p",
                "PARENT",
            ],
            TREE,
        );
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "ID  PARENT  NAME\n1   0       root\n2   1       \u{251c}\u{2500}child1\n\
             4   2       \u{2502} \u{2514}\u{2500}grandchild\n3   1       \u{2514}\u{2500}child2\n\
             5   0       other\n"
        );
        // -r alone implies the table; numbers name the columns
        assert_eq!(
            run(&["-r", "3", "-i", "1", "-p", "2"], TREE).1,
            "1  0  root\n2  1  \u{251c}\u{2500}child1\n4  2  \u{2502} \u{2514}\u{2500}grandchild\n\
             3  1  \u{2514}\u{2500}child2\n5  0  other\n"
        );
        // C locale: ASCII art
        let (_, out, _) = run_env(
            &[("LC_ALL", "C")],
            &["-t", "-N", "ID,P,N", "-r", "N", "-i", "ID", "-p", "P"],
            b"1 0 a\n2 1 b\n3 2 c\n4 1 d\n",
        );
        assert_eq!(
            out,
            "ID  P  N\n1   0  a\n2   1  |-b\n3   2  | `-c\n4   1  `-d\n"
        );
        // self-parent and cycles are ignored
        let args = [
            "-t",
            "-N",
            "ID,PARENT,NAME",
            "-r",
            "NAME",
            "-i",
            "ID",
            "-p",
            "PARENT",
        ];
        assert_eq!(
            run(&args, "1 1 a\n2 1 b\n").1,
            "ID  PARENT  NAME\n1   1       a\n2   1       \u{2514}\u{2500}b\n"
        );
        assert_eq!(
            run(&args, "1 2 a\n2 1 b\n").1,
            "ID  PARENT  NAME\n1   2       a\n2   1       \u{2514}\u{2500}b\n"
        );
        assert_eq!(
            run(
                &[
                    "-t",
                    "-N",
                    "ID,PARENT,NAME",
                    "-r",
                    "FOO",
                    "-i",
                    "ID",
                    "-p",
                    "PARENT"
                ],
                TREE
            )
            .2,
            "column: undefined column name 'FOO'\n"
        );
        assert_eq!(
            run(
                &["-t", "-N", "ID,PARENT,NAME", "-r", "NAME", "-p", "PARENT"],
                TREE
            )
            .2,
            "column: options --tree-id and --tree-parent are required for tree formatting\n"
        );
    }

    #[test]
    fn tree_json_nests_children() {
        let (_, out, _) = run(
            &[
                "-J",
                "-N",
                "ID,PARENT,NAME",
                "-r",
                "NAME",
                "-i",
                "ID",
                "-p",
                "PARENT",
            ],
            TREE,
        );
        assert_eq!(
            out,
            "{\n   \"table\": [\n      {\n         \"id\": \"1\",\n         \"parent\": \"0\",\n\
             \x20        \"name\": \"root\",\n         \"children\": [\n            {\n\
             \x20              \"id\": \"2\",\n               \"parent\": \"1\",\n\
             \x20              \"name\": \"child1\",\n               \"children\": [\n\
             \x20                 {\n                     \"id\": \"4\",\n\
             \x20                    \"parent\": \"2\",\n                     \"name\": \"grandchild\"\n\
             \x20                 }\n               ]\n            },{\n\
             \x20              \"id\": \"3\",\n               \"parent\": \"1\",\n\
             \x20              \"name\": \"child2\"\n            }\n         ]\n      },{\n\
             \x20        \"id\": \"5\",\n         \"parent\": \"0\",\n         \"name\": \"other\"\n\
             \x20     }\n   ]\n}\n"
        );
    }

    const W1: &str = "aaaa bbbbbbbbbbbbbbbbbbbb cc\ndd eeeeeeee ffff\n";

    #[test]
    fn wrap_and_truncate_by_display_width() {
        assert_eq!(
            run(&["-t", "-W", "2", "-c", "20"], W1).1,
            "aaaa  bbbbbbbb  cc\n      bbbbbbbb  \n      bbbb      \ndd    eeeeeeee  ffff\n"
        );
        assert_eq!(
            run(&["-t", "-N", "A,B,C", "-W", "B", "-c", "20"], W1).1,
            "A     B         C\naaaa  bbbbbbbb  cc\n      bbbbbbbb  \n      bbbb      \ndd    eeeeeeee  ffff\n"
        );
        // the deviation stage reduces a wrap column to zero: it disappears
        assert_eq!(
            run(&["-t", "-W", "0", "-c", "12"], W1).1,
            "aaaa  cc\ndd    ffff\n"
        );
        assert_eq!(
            run(&["-t", "-W", "3", "-c", "15"], W1).1,
            "aaaa  bbbbbbbbbbbbbbbbbbbb  c\n                            c\n\
             dd    eeeeeeee              f\n                            f\n\
             \x20                           f\n                            f\n"
        );
        let cjk = "x \u{4e2d}\u{6587}\u{4e2d}\u{6587}\u{4e2d}\u{6587}\u{4e2d}\u{6587}\u{4e2d}\u{6587} y\n";
        assert_eq!(
            run(&["-t", "-W", "2", "-c", "14"], cjk).1,
            "x  \u{4e2d}\u{6587}\u{4e2d}\u{6587}  y\n   \u{4e2d}\u{6587}\u{4e2d}\u{6587}  \n   \u{4e2d}\u{6587}      \n"
        );
        assert_eq!(
            run(&["-t", "-T", "2", "-c", "20"], W1).1,
            "aaaa  bbbbbbbb  cc\ndd    eeeeeeee  ffff\n"
        );
        assert_eq!(
            run(&["-t", "-T", "2", "-c", "13"], cjk).1,
            "x  \u{4e2d}\u{6587}   y\n"
        );
        // a wrapped tree line keeps the vertical art on continuation lines
        assert_eq!(
            run(
                &[
                    "-t",
                    "-N",
                    "ID,P,NAME,DATA",
                    "-r",
                    "NAME",
                    "-i",
                    "ID",
                    "-p",
                    "P",
                    "-W",
                    "DATA",
                    "-c",
                    "30"
                ],
                "1 0 root aaaaaaaaaaaaaaaaaaaa\n2 1 child bb\n3 2 gc cc\n4 1 c2 dd\n"
            )
            .1,
            "ID  P  NAME     DATA\n1   0  root     aaaaaaaaaaaaaa\n       \u{2502}        aaaaaa\n\
             2   1  \u{251c}\u{2500}child  bb\n3   2  \u{2502} \u{2514}\u{2500}gc   cc\n\
             4   1  \u{2514}\u{2500}c2     dd\n"
        );
    }

    #[test]
    fn maxout_fills_the_width() {
        assert_eq!(
            run(&["-t", "-m", "-c", "40"], W1).1,
            "aaaa    bbbbbbbbbbbbbbbbbbbb     cc     \ndd      eeeeeeee                 ffff   \n"
        );
        assert_eq!(
            run(&["-t", "-m", "-c", "40", "-R", "1"], W1).1,
            "  aaaa  bbbbbbbbbbbbbbbbbbbb     cc     \n    dd  eeeeeeee                 ffff   \n"
        );
        // an overflowing cell pushes the rest of the row to a padded line
        assert_eq!(
            run(&["-t", "-m", "-c", "10"], W1).1,
            format!(
                "aaaa  bbbbbbbbbbbbbbbbbbbb  cc\n{0}\ndd    eeeeeeee              ffff\n{0}\n",
                " ".repeat(29)
            )
        );
    }

    #[test]
    fn header_repeats_every_page() {
        let input: String = (1..=30).map(|i| format!("{i} x\n")).collect();
        let (_, out, _) = run(&["-t", "-e", "-N", "A,B"], &input);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 32);
        assert_eq!(lines[0], "A   B");
        assert_eq!(lines[24], "24  x");
        assert_eq!(lines[25], "A   B");
        assert_eq!(lines[26], "25  x");
        let (_, out, _) = run_env(
            &[("LINES", "5")],
            &["-t", "-e", "-N", "A,B"],
            input.as_bytes(),
        );
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            &lines[..8],
            &["A   B", "1   x", "2   x", "3   x", "4   x", "5   x", "A   B", "6   x"]
        );
        // no names, no header; unlimited width: no repeat
        assert!(!run(&["-t", "-e"], &input).1.contains('A'));
        assert_eq!(
            run(&["-t", "-e", "-N", "A,B", "-c", "unlimited"], &input)
                .1
                .matches("A   B")
                .count(),
            1
        );
    }

    #[test]
    fn wide_characters_and_invalid_sequences() {
        assert_eq!(
            run(&["-t"], "\u{4e2d}\u{6587} a\nab b\n").1,
            "\u{4e2d}\u{6587}  a\nab    b\n"
        );
        // combining acute counts zero cells
        assert_eq!(
            run(&["-t"], "e\u{301}x 1\nab 2\n").1,
            "e\u{301}x  1\nab  2\n"
        );
        // CJK pitch: 8 cells round up to a 16-column stop, one per row
        assert_eq!(
            run(
                &["-c", "30"],
                "\u{4e2d}\u{6587}\nab\nabcdef\n\u{6f22}\u{5b57}\u{6f22}\u{5b57}\n"
            )
            .1,
            "\u{4e2d}\u{6587}\nab\nabcdef\n\u{6f22}\u{5b57}\u{6f22}\u{5b57}\n"
        );
        let (_, out, _) = run_env(&[], &["-t"], b"a\xffb c\nd e\n");
        assert_eq!(out, "a\\xffb  c\nd       e\n");
        let (_, out, _) = run_env(&[], &["-c", "30"], b"a\xffb c\nd e\n");
        assert_eq!(out, "a\\xffb c\nd e\n");
        // a literal \x is only re-encoded on lines that needed encoding
        assert_eq!(run(&["-t"], "a\\xb c\nd e\n").1, "a\\xb  c\nd     e\n");
        let (_, out, _) = run_env(&[], &["-t"], b"a\xffb\\xq c\n");
        assert_eq!(out, "a\\xffb\\x5cxq  c\n");
        // C locale: every non-ASCII byte is encoded
        let (_, out, _) = run_env(
            &[("LC_ALL", "C")],
            &["-t"],
            "\u{4e2d}\u{6587} a\n1 0 x\n".as_bytes(),
        );
        assert_eq!(
            out,
            "\\xe4\\xb8\\xad\\xe6\\x96\\x87  a  \n1                         0  x\n"
        );
        // control bytes count nothing, ANSI colors are skipped whole
        assert_eq!(run(&["-t", "-s", " "], "a\tb\x01c d\n").1, "a\tb\x01c  d\n");
        assert_eq!(
            run(&["-t"], "\x1b[31mred\x1b[0m x\nab y\n").1,
            "\x1b[31mred\x1b[0m  x\nab   y\n"
        );
    }

    #[test]
    fn libsmartcols_shrink_and_enlarge() {
        // the noextreme column shrinks but the last column never truncates
        assert_eq!(
            run(
                &["-t", "-c", "12", "-E", "2"],
                "name value\nshort averyverylongvalue\n"
            )
            .1,
            "name   value\nshort  averyverylongvalue\n"
        );
        assert_eq!(
            run(&["-t", "-o", " | ", "-c", "6"], "a 1\nbb 22\n").1,
            "a  | 1\nbb | 22\n"
        );
        // an empty noextreme column is enlarged to the whole width
        let (_, out, _) = run(&["-t", "-N", "A,B,C", "-O", "C", "-H", "A"], "a 1\nbb 22\n");
        assert_eq!(
            out,
            format!("C{0}B\n{1}1\n{1}22\n", " ".repeat(77), " ".repeat(78))
        );
        // -E shrinks a column below its header: the header overflows
        assert_eq!(
            run(&["-t", "-N", "LONGNAME,B", "-E", "1"], "a 1\nbb 22\n").1,
            "LONGNAME\n    B\na   1\nbb  22\n"
        );
        // a column narrower than a wide character still terminates
        assert_eq!(run(&["-t", "-W", "2", "-c", "6"], "x \u{4e2d} y\n").0, 0);
        assert_eq!(run(&["-t", "-c", "2"], "a b c\n").1, "a  b  c\n");
        assert_eq!(run(&["-t", "-m", "-H", "0", "-c", "20"], "a 1\n").0, 0);
    }

    #[test]
    fn json_output_shapes() {
        assert_eq!(
            run(&["-J", "-N", "A,B", "-n", "MyTab"], "a 1\nbb 22\n").1,
            "{\n   \"mytab\": [\n      {\n         \"a\": \"a\",\n         \"b\": \"1\"\n      },{\n\
             \x20        \"a\": \"bb\",\n         \"b\": \"22\"\n      }\n   ]\n}\n"
        );
        assert_eq!(
            run(&["-J", "-L", "-N", "X,Y"], "a b\n\nc d\n").1,
            "{\n   \"table\": [\n      {\n         \"x\": \"a\",\n         \"y\": \"b\"\n      },{\n\
             \x20        \"x\": null,\n         \"y\": null\n      },{\n         \"x\": \"c\",\n\
             \x20        \"y\": \"d\"\n      }\n   ]\n}\n"
        );
        assert_eq!(
            run(
                &[
                    "-J",
                    "-C",
                    "name=A,json=array-string",
                    "-C",
                    "name=B,json=boolean"
                ],
                "a 1\n"
            )
            .1,
            "{\n   \"table\": [\n      {\n         \"a\": [\n             \"a\"\n         ],\n\
             \x20        \"b\": true\n      }\n   ]\n}\n"
        );
        assert_eq!(
            run(&["-J", "-C", "name=A,json=boolean", "-C", "name=B,json=number"], "0 n\n").1,
            "{\n   \"table\": [\n      {\n         \"a\": false,\n         \"b\": n\n      }\n   ]\n}\n"
        );
        assert_eq!(
            run(&["-J", "-C", "right", "-C", "name=B"], "a 1\n").1,
            "{\n   \"table\": [\n      {\n          \"a\",\n         \"b\": \"1\"\n      }\n   ]\n}\n"
        );
        // the line number counts the line being built
        assert_eq!(
            run(&["-J", "-N", "A,B,C,D", "-s", " "], "a \"q\" \\ \t x\n").2,
            "column: line 2: for JSON the name of the column 5 is required\n"
        );
        assert_eq!(
            run(&["-J", "-N", ""], "a 1\n").2,
            "column: line 1: for JSON the name of the column 1 is required\n"
        );
        assert_eq!(
            run(&["-J", "-N", "A,B"], ""),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn column_properties_and_names() {
        assert_eq!(
            run(
                &["-t", "-C", "name=A,right", "-C", "name=B"],
                "a 1\nbb 22\n"
            )
            .1,
            " A  B\n a  1\nbb  22\n"
        );
        assert_eq!(
            run(&["-t", "-C", "name=A,r", "-C", "name=B,t"], "a 1\nbb 22\n").1,
            " A  B\n a  1\nbb  22\n"
        );
        assert_eq!(
            run(&["-t", "-C", "foo=bar"], "a 1\nbb 22\n").1,
            "    \na   1\nbb  22\n"
        );
        assert_eq!(
            run(
                &["-t", "-C", "name=A,width=10", "-C", "name=B"],
                "a 1\nbb 22\n"
            )
            .1,
            "A   B\na   1\nbb  22\n"
        );
        assert_eq!(
            run(&["-t", "-C", "name=\"a,b\"", "-C", "name=B"], "a 1\n").1,
            "\"a,b\"  B\na      1\n"
        );
        // -N drops empty names; an empty list still prints a header line
        assert_eq!(
            run(&["-t", "-N", "A,,C"], "a 1\nbb 22\n").1,
            "A   C\na   1\nbb  22\n"
        );
        assert_eq!(
            run(&["-t", "-N", ""], "a 1\nbb 22\n").1,
            "    \na   1\nbb  22\n"
        );
        assert_eq!(
            run(&["-t", "-N", "A,B,C"], "a 1\nbb 22\n").1,
            "A   B   C\na   1   \nbb  22  \n"
        );
    }

    #[test]
    fn empty_lines_inputs_and_status() {
        assert_eq!(
            run(&["-t", "-L"], "a b\n\nc d\n   \ne f\n").1,
            "a  b\n   \nc  d\n   \ne  f\n"
        );
        assert_eq!(
            run(&["-L", "-c", "20"], "a b\n\nc d\n   \ne f\n").1,
            "a b\t\n\te f\nc d\n"
        );
        // empty lines only and no columns: no output, rc 1
        assert_eq!(
            run(&["-t", "-L"], "\n\n"),
            (1, String::new(), String::new())
        );
        assert_eq!(run(&["-t", "-L", "-N", "A"], "\n\n").1, "A\n\n\n");
        let sc = ScratchCtx::new("column-files");
        std::fs::write(sc.path("t2"), "x y\n").unwrap();
        let ctx = sc.ctx();
        let run_files = |args: &[&str]| {
            let mut io = MemIo::new("");
            let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
            let rc = column_cmd(&owned, &mut io.split(), &ctx).unwrap();
            (rc, io.out(), io.err())
        };
        // fill mode with nothing read exits with the failure count
        let (rc, _, err) = run_files(&["nosuch1", "nosuch2"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "column: nosuch1: No such file or directory\ncolumn: nosuch2: No such file or directory\n"
        );
        assert_eq!(run_files(&["-t", "nosuch1", "nosuch2"]).0, 1);
        assert_eq!(run_files(&["nosuch1", "t2"]).0, 1);
        // a printed table replaces the status
        assert_eq!(
            run_files(&["-t", "nosuch1", "t2"]),
            (
                0,
                "x  y\n".into(),
                "column: nosuch1: No such file or directory\n".into()
            )
        );
        let (rc, _, err) = run_files(&[""]);
        assert_eq!(
            (rc, err.as_str()),
            (1, "column: : No such file or directory\n")
        );
        let (rc, _, err) = run_files(&["-t", "."]);
        assert_eq!(
            (rc, err.as_str()),
            (1, "column: read failed: Is a directory\n")
        );
    }

    #[test]
    fn fill_modes() {
        let seven = "a\nb\nc\nd\ne\nf\ng\n";
        assert_eq!(run(&["-c", "20"], seven).1, "a\te\nb\tf\nc\tg\nd\n");
        assert_eq!(run(&["-x", "-c", "20"], seven).1, "a\tb\nc\td\ne\tf\ng\n");
        assert_eq!(run(&["-c", "0"], seven).1, seven);
        assert_eq!(run(&["-c", "unlimited"], seven).1, seven);
        assert_eq!(run(&["-x"], "a 1\nbb 22\n").1, "a 1\tbb 22\n");
        // a 24-column pitch on 23 columns: fillrows never wraps
        let long = "aaaaaaaaaaaaaaaaaaaaaa\nb\nc\n";
        assert_eq!(
            run(&["-x", "-c", "23"], long).1,
            "aaaaaaaaaaaaaaaaaaaaaa\tb\t\t\tc\n"
        );
        assert_eq!(run(&["-c", "23"], long).1, long);
        assert_eq!(
            run_env(&[("COLUMNS", "10")], &[], b"1 0 a\n2 1 b\n").1,
            "1 0 a\n2 1 b\n"
        );
    }
}
