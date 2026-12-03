//! `tree` — list contents of directories in a tree-like format (#1488 port;
//! #1952 tree 2.x parity).
//!
//! The specification is Steve Baker's tree 2.1.1 (`tree.c`, `list.c`,
//! `unix.c`, `json.c`, `xml.c`, `color.c`) with glibc's strverscmp, as
//! shipped by the gate's WSL oracle (Ubuntu 24.04, `tree v2.1.1`); the
//! 2.3.2 sources #1952 cites carry the same listing, patmatch and sorts.
//!
//! * Options are tree's own loop: short clusters, value options (-L -P -I
//!   -o -T -H) take the NEXT argument, long options match exactly and the
//!   valued ones as a prefix (`--opt=value` or `--opt value`); an unknown
//!   one prints ``Invalid argument `X'.`` and the short usage, rc 1.
//! * Every operand is echoed as given; several operands are listed one
//!   after another with one combined report; an operand that is not a
//!   readable directory prints `NAME  [error opening dir]` on the listing
//!   (rc 2 when it does not exist; a plain file is counted as a file).
//! * Line art: `├── `/`└── `/`│` + two NBSP under a UTF-8 codeset, `|-- `
//!   otherwise; `--charset`, TREE_CHARSET, `-S` (CP437), `-A` (VT100).
//! * Sorting: byte order (strcoll under C/C.UTF-8), -v glibc strverscmp,
//!   -t/-c oldest first, `--sort size` largest first, -r reverses, -U
//!   keeps the directory order, --dirsfirst/--filesfirst on top.
//! * -P/-I use tree's patmatch: `|` alternation, `[^...]` negation (`!`
//!   is literal), backslash escapes inside classes, a malformed class such
//!   as `[a-]` is a syntax error that counts as a match, `*` stops at `/`;
//!   --ignore-case, --matchdirs, --prune.
//! * -s `[%11lld]`, -h/--si, --du, -D/--timefmt, -p, -u/-g, -F, -Q/-q/-N,
//!   --metafirst, -i, -C/-n colors from TREE_COLORS/LS_COLORS (or tree's
//!   built-in table) honouring NO_COLOR/CLICOLOR/CLICOLOR_FORCE, -J/-X,
//!   --noreport, --filelimit, -o.
//!
//! Windows adaptations: hidden means a leading dot (tree's own rule);
//! permissions are emulated from the attributes (directories 0755, files
//! 0644, read-only drops the w bits, `.exe/.com/.bat/.cmd` are
//! executable); a directory's size is what NTFS reports (0, not ext4's
//! 4096); ctime is the modification time; -x is a no-op; an unset TERM
//! does not switch -C off. WINUX_SHELL_GLOB=native expands wildcard
//! operands (#1374). The HTML output (-H, -R with -L, --nolinks,
//! --hintro, --houtro), --gitignore/--gitfile, --info/--infofile,
//! --fromfile/--fromtabfile/--fflinks and --inodes/--device report
//! "not supported" (rc 1).

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use winux_core::{CmdResult, Ctx, Io};

use crate::fsutil;

const USAGE_SHORT: &str =
    "usage: tree [-acdfghilnpqrstuvxACDFJQNSUX] [-L level [-R]] [-H  baseHREF]
\t[-T title] [-o filename] [-P pattern] [-I pattern] [--gitignore]
\t[--gitfile[=]file] [--matchdirs] [--metafirst] [--ignore-case]
\t[--nolinks] [--hintro[=]file] [--houtro[=]file] [--inodes] [--device]
\t[--sort[=]<name>] [--dirsfirst] [--filesfirst] [--filelimit #] [--si]
\t[--du] [--prune] [--charset[=]X] [--timefmt[=]format] [--fromfile]
\t[--fromtabfile] [--fflinks] [--info] [--infofile[=]file] [--noreport]
\t[--version] [--help] [--] [directory ...]
";

const USAGE_LONG: &str = "  ------- Listing options -------
  -a            All files are listed.
  -d            List directories only.
  -l            Follow symbolic links like directories.
  -f            Print the full path prefix for each file.
  -x            Stay on current filesystem only.
  -L level      Descend only level directories deep.
  -R            Rerun tree when max dir level reached.
  -P pattern    List only those files that match the pattern given.
  -I pattern    Do not list files that match the given pattern.
  --gitignore   Filter by using .gitignore files.
  --gitfile X   Explicitly read gitignore file.
  --ignore-case Ignore case when pattern matching.
  --matchdirs   Include directory names in -P pattern matching.
  --metafirst   Print meta-data at the beginning of each line.
  --prune       Prune empty directories from the output.
  --info        Print information about files found in .info files.
  --infofile X  Explicitly read info file.
  --noreport    Turn off file/directory count at end of tree listing.
  --charset X   Use charset X for terminal/HTML and indentation line output.
  --filelimit # Do not descend dirs with more than # files in them.
  -o filename   Output to file instead of stdout.
  ------- File options -------
  -q            Print non-printable characters as '?'.
  -N            Print non-printable characters as is.
  -Q            Quote filenames with double quotes.
  -p            Print the protections for each file.
  -u            Displays file owner or UID number.
  -g            Displays file group owner or GID number.
  -s            Print the size in bytes of each file.
  -h            Print the size in a more human readable way.
  --si          Like -h, but use in SI units (powers of 1000).
  --du          Compute size of directories by their contents.
  -D            Print the date of last modification or (-c) status change.
  --timefmt <f> Print and format time according to the format <f>.
  -F            Appends '/', '=', '*', '@', '|' or '>' as per ls -F.
  --inodes      Print inode number of each file.
  --device      Print device ID number to which each file belongs.
  ------- Sorting options -------
  -v            Sort files alphanumerically by version.
  -t            Sort files by last modification time.
  -c            Sort files by last status change time.
  -U            Leave files unsorted.
  -r            Reverse the order of the sort.
  --dirsfirst   List directories before files (-U disables).
  --filesfirst  List files before directories (-U disables).
  --sort X      Select sort: name,version,size,mtime,ctime.
  ------- Graphics options -------
  -i            Don't print indentation lines.
  -A            Print ANSI lines graphic indentation lines.
  -S            Print with CP437 (console) graphics indentation lines.
  -n            Turn colorization off always (-C overrides).
  -C            Turn colorization on always.
  ------- XML/HTML/JSON options -------
  -X            Prints out an XML representation of the tree.
  -J            Prints out an JSON representation of the tree.
  -H baseHREF   Prints out HTML format with baseHREF as top directory.
  -T string     Replace the default HTML title and H1 header with string.
  --nolinks     Turn off hyperlinks in HTML output.
  --hintro X    Use file X as the HTML intro.
  --houtro X    Use file X as the HTML outro.
  ------- Input options -------
  --fromfile    Reads paths from files (.=stdin)
  --fromtabfile Reads trees from tab indented files (.=stdin)
  --fflinks     Process link information when using --fromfile.
  ------- Miscellaneous options -------
  --version     Print version and exit.
  --help        Print usage and this help message and exit.
  --            Options processing terminator.
";

/// color.c's table when TREE_COLORS/LS_COLORS is unset or empty and
/// colors are forced (-C, CLICOLOR_FORCE) or CLICOLOR is set.
const DEFAULT_COLORS: &str = ":no=00:rs=0:fi=00:di=01;34:ln=01;36:pi=40;33:so=01;35:bd=40;33;01:cd=40;33;01:or=40;31;01:ex=01;32:*.bat=01;32:*.BAT=01;32:*.btm=01;32:*.BTM=01;32:*.cmd=01;32:*.CMD=01;32:*.com=01;32:*.COM=01;32:*.dll=01;32:*.DLL=01;32:*.exe=01;32:*.EXE=01;32:*.arj=01;31:*.bz2=01;31:*.deb=01;31:*.gz=01;31:*.lzh=01;31:*.rpm=01;31:*.tar=01;31:*.taz=01;31:*.tb2=01;31:*.tbz2=01;31:*.tbz=01;31:*.tgz=01;31:*.tz2=01;31:*.z=01;31:*.Z=01;31:*.zip=01;31:*.ZIP=01;31:*.zoo=01;31:*.asf=01;35:*.ASF=01;35:*.avi=01;35:*.AVI=01;35:*.bmp=01;35:*.BMP=01;35:*.flac=01;35:*.FLAC=01;35:*.gif=01;35:*.GIF=01;35:*.jpg=01;35:*.JPG=01;35:*.jpeg=01;35:*.JPEG=01;35:*.m2a=01;35:*.M2a=01;35:*.m2v=01;35:*.M2V=01;35:*.mov=01;35:*.MOV=01;35:*.mp3=01;35:*.MP3=01;35:*.mpeg=01;35:*.MPEG=01;35:*.mpg=01;35:*.MPG=01;35:*.ogg=01;35:*.OGG=01;35:*.ppm=01;35:*.rm=01;35:*.RM=01;35:*.tga=01;35:*.TGA=01;35:*.tif=01;35:*.TIF=01;35:*.wav=01;35:*.WAV=01;35:*.wmv=01;35:*.WMV=01;35:*.xbm=01;35:*.xpm=01;35:";

/// Output is flushed to the sink in chunks of this size.
const FLUSH_AT: usize = 1 << 16;

// ---------------------------------------------------------------------
// line drawing (color.c initlinedraw)
// ---------------------------------------------------------------------

struct LineDraw {
    names: &'static [&'static str],
    vert: &'static [u8],
    vert_left: &'static [u8],
    corner: &'static [u8],
    copy: &'static [u8],
}

const LINEDRAWS: &[LineDraw] = &[
    LineDraw {
        names: &[
            "ISO-8859-1",
            "ISO-8859-1:1987",
            "ISO_8859-1",
            "latin1",
            "l1",
            "IBM819",
            "CP819",
            "csISOLatin1",
            "ISO-8859-3",
            "ISO_8859-3:1988",
            "ISO_8859-3",
            "latin3",
            "ls",
            "csISOLatin3",
        ],
        vert: b"|  ",
        vert_left: b"|--",
        corner: b"&middot;--",
        copy: b"&copy;",
    },
    LineDraw {
        names: &[
            "ISO-8859-7",
            "ISO_8859-7:1987",
            "ISO_8859-7",
            "ELOT_928",
            "ECMA-118",
            "greek",
            "greek8",
            "csISOLatinGreek",
            "ISO-8859-8",
            "ISO_8859-8:1988",
            "iso-ir-138",
            "ISO_8859-8",
            "hebrew",
            "csISOLatinHebrew",
            "ISO-8859-9",
            "ISO_8859-9:1989",
            "iso-ir-148",
            "ISO_8859-9",
            "latin5",
            "l5",
            "csISOLatin5",
        ],
        vert: b"|  ",
        vert_left: b"|--",
        corner: b"&middot;--",
        copy: b"(c)",
    },
    LineDraw {
        names: &["Shift_JIS", "MS_Kanji", "csShiftJIS"],
        vert: b"\x84\xa0 ",
        vert_left: b"\x84\xa5",
        corner: b"\x84\xa4",
        copy: b"(c)",
    },
    LineDraw {
        names: &[
            "EUC-JP",
            "Extended_UNIX_Code_Packed_Format_for_Japanese",
            "csEUCPkdFmtJapanese",
        ],
        vert: b"\xa8\xa2 ",
        vert_left: b"\xa8\xa7",
        corner: b"\xa8\xa6",
        copy: b"(c)",
    },
    LineDraw {
        names: &["EUC-KR", "csEUCKR"],
        vert: b"\xa6\xa2 ",
        vert_left: b"\xa6\xa7",
        corner: b"\xa6\xa6",
        copy: b"(c)",
    },
    LineDraw {
        names: &[
            "ISO-2022-JP",
            "csISO2022JP",
            "ISO-2022-JP-2",
            "csISO2022JP2",
        ],
        vert: b"\x1b$B(\"\x1b(B ",
        vert_left: b"\x1b$B('\x1b(B",
        corner: b"\x1b$B(&\x1b(B",
        copy: b"(c)",
    },
    LineDraw {
        names: &[
            "IBM437",
            "cp437",
            "437",
            "csPC8CodePage437",
            "IBM852",
            "cp852",
            "852",
            "csPCp852",
            "IBM863",
            "cp863",
            "863",
            "csIBM863",
            "IBM855",
            "cp855",
            "855",
            "csIBM855",
            "IBM865",
            "cp865",
            "865",
            "csIBM865",
            "IBM866",
            "cp866",
            "866",
            "csIBM866",
        ],
        vert: b"\xb3  ",
        vert_left: b"\xc3\xc4\xc4",
        corner: b"\xc0\xc4\xc4",
        copy: b"(c)",
    },
    LineDraw {
        names: &[
            "IBM850",
            "cp850",
            "850",
            "csPC850Multilingual",
            "IBM00858",
            "CCSID00858",
            "CP00858",
            "PC-Multilingual-850+euro",
        ],
        vert: b"\xb3  ",
        vert_left: b"\xc3\xc4\xc4",
        corner: b"\xc0\xc4\xc4",
        copy: b"\x97",
    },
    LineDraw {
        names: &["IBM869", "cp869", "869", "cp-gr", "csIBM869"],
        vert: b"\xb3  ",
        vert_left: b"\xc3\xc4\xc4",
        corner: b"\xc0\xc4\xc4",
        copy: b"\xb8",
    },
    LineDraw {
        names: &["GB2312", "csGB2312"],
        vert: b"\xa9\xa6 ",
        vert_left: b"\xa9\xc0",
        corner: b"\xa9\xb8",
        copy: b"(c)",
    },
    LineDraw {
        names: &["UTF-8", "utf8"],
        vert: "\u{2502}\u{a0}\u{a0}".as_bytes(),
        vert_left: "\u{251c}\u{2500}\u{2500}".as_bytes(),
        corner: "\u{2514}\u{2500}\u{2500}".as_bytes(),
        copy: "\u{a9}".as_bytes(),
    },
    LineDraw {
        names: &["Big5", "csBig5"],
        vert: b"\xa2x ",
        vert_left: b"\xa2u",
        corner: b"\xa2|",
        copy: b"(c)",
    },
    LineDraw {
        names: &["VISCII", "csVISCII"],
        vert: b"|  ",
        vert_left: b"|--",
        corner: b"`--",
        copy: b"\xf9",
    },
    LineDraw {
        names: &["KOI8-R", "csKOI8R", "KOI8-U"],
        vert: b"\x81  ",
        vert_left: b"\x86\x80\x80",
        corner: b"\x84\x80\x80",
        copy: b"\xbf",
    },
    LineDraw {
        names: &[
            "ISO-8859-1-Windows-3.1-Latin-1",
            "csWindows31Latin1",
            "ISO-8859-2-Windows-Latin-2",
            "csWindows31Latin2",
            "windows-1250",
            "windows-1251",
            "windows-1253",
            "windows-1254",
            "windows-1255",
            "windows-1256",
            "windows-1256",
            "windows-1257",
        ],
        vert: b"|  ",
        vert_left: b"|--",
        corner: b"`--",
        copy: b"\xa9",
    },
];

/// The table's terminating entry (`{ NULL, "|  ", "|--", "`--", "(c)" }`).
const ASCII_LINEDRAW: LineDraw = LineDraw {
    names: &[],
    vert: b"|  ",
    vert_left: b"|--",
    corner: b"`--",
    copy: b"(c)",
};

fn linedraw_for(charset: Option<&str>) -> &'static LineDraw {
    if let Some(cs) = charset {
        for ld in LINEDRAWS {
            if ld.names.iter().any(|n| n.eq_ignore_ascii_case(cs)) {
                return ld;
            }
        }
    }
    &ASCII_LINEDRAW
}

// ---------------------------------------------------------------------
// options
// ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Version,
    Size,
    Mtime,
    Ctime,
    /// -U (tree's `basesort = NULL`)
    None,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Top {
    Base,
    DirsFirst,
    FilesFirst,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Unix,
    Json,
    Xml,
}

struct Opts {
    aflag: bool,
    dflag: bool,
    lflag: bool,
    fflag: bool,
    pflag: bool,
    sflag: bool,
    hflag: bool,
    siflag: bool,
    uflag: bool,
    gflag: bool,
    big_d: bool,
    cflag: bool,
    big_f: bool,
    qflag: bool,
    big_n: bool,
    big_q: bool,
    rflag: bool,
    noindent: bool,
    force_color: bool,
    nocolor: bool,
    ansilines: bool,
    noreport: bool,
    ignorecase: bool,
    matchdirs: bool,
    prune: bool,
    du: bool,
    metafirst: bool,
    reverse: bool,
    /// tree's `Level`: the -L value minus one; -1 means unlimited.
    level: i64,
    flimit: i64,
    patterns: Vec<Vec<u8>>,
    ipatterns: Vec<Vec<u8>>,
    timefmt: Option<String>,
    sort: Sort,
    top: Top,
    format: Format,
    charset: Option<String>,
    /// MB_CUR_MAX > 1: the effective LC_CTYPE is UTF-8.
    utf8: bool,
}

impl Opts {
    fn new(utf8: bool, charset: Option<String>) -> Self {
        Opts {
            aflag: false,
            dflag: false,
            lflag: false,
            fflag: false,
            pflag: false,
            sflag: false,
            hflag: false,
            siflag: false,
            uflag: false,
            gflag: false,
            big_d: false,
            cflag: false,
            big_f: false,
            qflag: false,
            big_n: false,
            big_q: false,
            rflag: false,
            noindent: false,
            force_color: false,
            nocolor: false,
            ansilines: false,
            noreport: false,
            ignorecase: false,
            matchdirs: false,
            prune: false,
            du: false,
            metafirst: false,
            reverse: false,
            level: -1,
            flimit: 0,
            patterns: Vec::new(),
            ipatterns: Vec::new(),
            timefmt: None,
            sort: Sort::Name,
            top: Top::Base,
            format: Format::Unix,
            charset,
            utf8,
        }
    }
}

fn env_str(ctx: &Ctx, key: &str) -> Option<String> {
    ctx.env.get(key).map(|v| v.to_string_lossy().into_owned())
}

/// Effective LC_CTYPE codeset: the first non-empty of LC_ALL, LC_CTYPE,
/// LANG names UTF-8; nothing set counts as UTF-8 on Windows (ls #1883).
fn utf8_locale(ctx: &Ctx) -> bool {
    let pick = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|k| env_str(ctx, k).filter(|v| !v.is_empty()));
    match pick {
        Some(v) => {
            let v = v.to_ascii_lowercase();
            v.contains("utf-8") || v.contains("utf8")
        }
        None => cfg!(windows),
    }
}

/// strtoul(s, NULL, 0) as tree's -L reads it: base prefix, stops at the
/// first invalid digit, a minus sign negates modulo 2^64, overflow is
/// ULONG_MAX.
fn strtoul0(s: &str) -> u64 {
    let b = s
        .trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r'])
        .as_bytes();
    let (neg, mut i) = match b.first() {
        Some(b'-') => (true, 1),
        Some(b'+') => (false, 1),
        _ => (false, 0),
    };
    let mut base = 10u64;
    if b.get(i) == Some(&b'0') {
        if matches!(b.get(i + 1), Some(b'x') | Some(b'X'))
            && b.get(i + 2).is_some_and(|c| c.is_ascii_hexdigit())
        {
            base = 16;
            i += 2;
        } else {
            base = 8;
        }
    }
    let mut v: u64 = 0;
    let mut overflow = false;
    while let Some(&c) = b.get(i) {
        let d = match c {
            b'0'..=b'9' => u64::from(c - b'0'),
            b'a'..=b'z' => u64::from(c - b'a' + 10),
            b'A'..=b'Z' => u64::from(c - b'A' + 10),
            _ => break,
        };
        if d >= base {
            break;
        }
        match v.checked_mul(base).and_then(|x| x.checked_add(d)) {
            Some(x) => v = x,
            None => overflow = true,
        }
        i += 1;
    }
    if overflow {
        u64::MAX
    } else if neg {
        v.wrapping_neg()
    } else {
        v
    }
}

/// atoi: leading blanks, optional sign, digits; 0 otherwise.
fn atoi(s: &str) -> i64 {
    let t = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let mut v: i64 = 0;
    for c in digits.bytes() {
        if !c.is_ascii_digit() {
            break;
        }
        v = v.saturating_mul(10).saturating_add(i64::from(c - b'0'));
    }
    if neg {
        -v
    } else {
        v
    }
}

// ---------------------------------------------------------------------
// patterns and sorting
// ---------------------------------------------------------------------

/// tree.c patmatch: 1 match, 0 mismatch, -1 syntax error (which callers
/// treat as a match). Class ranges compare as C's signed `char`.
fn patmatch(buf: &[u8], pat: &[u8], isdir: bool, icase: bool) -> i32 {
    if let Some(bar) = pat.iter().position(|&c| c == b'|') {
        if bar == 0 || bar + 1 == pat.len() {
            return -1;
        }
        let m = patmatch(buf, &pat[..bar], isdir, icase);
        if m == 0 {
            return patmatch(buf, &pat[bar + 1..], isdir, icase);
        }
        return m;
    }
    let lower = |c: u8| -> i8 {
        let c = if icase { c.to_ascii_lowercase() } else { c };
        c as i8
    };
    let p = |i: usize| pat.get(i).copied().unwrap_or(0);
    let b = |j: usize| buf.get(j).copied().unwrap_or(0);
    let mut i = 0usize;
    let mut j = 0usize;
    let mut matched: i32 = 1;
    let mut pprev = 0u8;
    while p(i) != 0 && matched != 0 {
        match p(i) {
            b'[' => {
                i += 1;
                let n;
                if p(i) != b'^' {
                    n = 1;
                    matched = 0;
                } else {
                    i += 1;
                    n = 0;
                }
                while p(i) != b']' {
                    if p(i) == b'\\' {
                        i += 1;
                    }
                    if p(i) == 0 {
                        return -1;
                    }
                    if p(i + 1) == b'-' {
                        let m = p(i);
                        i += 2;
                        if p(i) == b'\\' {
                            i += 1;
                        }
                        if lower(b(j)) >= lower(m) && lower(b(j)) <= lower(p(i)) {
                            matched = n;
                        }
                        if p(i) == 0 {
                            i -= 1;
                        }
                    } else if lower(b(j)) == lower(p(i)) {
                        matched = n;
                    }
                    i += 1;
                }
                j += 1;
            }
            b'*' => {
                i += 1;
                if p(i) == 0 {
                    return i32::from(!buf[j.min(buf.len())..].contains(&b'/'));
                }
                matched = 0;
                if p(i) == b'*' {
                    i += 1;
                    if p(i) == 0 {
                        return 1;
                    }
                    while b(j) != 0 {
                        matched = patmatch(&buf[j..], &pat[i..], isdir, icase);
                        if matched != 0 {
                            break;
                        }
                        // `**` between two slashes may match a null `/`
                        if pprev == b'/' && p(i) == b'/' && p(i + 1) != 0 {
                            let m2 = patmatch(&buf[j..], &pat[i + 1..], isdir, icase);
                            if m2 != 0 {
                                return m2;
                            }
                        }
                        j += 1;
                        while b(j) != 0 && b(j) != b'/' {
                            j += 1;
                        }
                    }
                } else {
                    while b(j) != 0 {
                        matched = patmatch(&buf[j..], &pat[i..], isdir, icase);
                        j += 1;
                        if matched != 0 || b(j) == b'/' {
                            break;
                        }
                    }
                }
                if matched == 0 && (b(j) == 0 || b(j) == b'/') {
                    matched = patmatch(&buf[j.min(buf.len())..], &pat[i..], isdir, icase);
                }
                return matched;
            }
            b'?' => {
                if b(j) == 0 {
                    return 0;
                }
                j += 1;
            }
            b'/' => {
                if p(i + 1) == 0 && b(j) == 0 {
                    return i32::from(isdir);
                }
                matched = i32::from(b(j) == p(i));
                j += 1;
            }
            c => {
                if c == b'\\' {
                    i += 1;
                }
                matched = i32::from(lower(b(j)) == lower(p(i)));
                j += 1;
            }
        }
        pprev = p(i);
        i += 1;
        if matched < 1 {
            return matched;
        }
    }
    if b(j) == 0 {
        matched
    } else {
        0
    }
}

fn patinclude(o: &Opts, name: &[u8], isdir: bool) -> bool {
    o.patterns
        .iter()
        .any(|p| patmatch(name, p, isdir, o.ignorecase) != 0)
}

fn patignore(o: &Opts, name: &[u8], isdir: bool) -> bool {
    o.ipatterns
        .iter()
        .any(|p| patmatch(name, p, isdir, o.ignorecase) != 0)
}

/// glibc strverscmp (tree's -v / --sort version).
fn strverscmp(s1: &[u8], s2: &[u8]) -> Ordering {
    const S_N: usize = 0;
    const S_I: usize = 3;
    const S_F: usize = 6;
    const S_Z: usize = 9;
    const CMP: i8 = 2;
    const LEN: i8 = 3;
    const NEXT_STATE: [usize; 12] = [
        S_N, S_I, S_Z, // S_N
        S_N, S_I, S_I, // S_I
        S_N, S_F, S_F, // S_F
        S_N, S_F, S_Z, // S_Z
    ];
    #[rustfmt::skip]
    const RESULT_TYPE: [i8; 36] = [
        CMP, CMP, CMP, CMP, LEN, CMP, CMP, CMP, CMP, // S_N
        CMP, -1, -1, 1, LEN, LEN, 1, LEN, LEN,       // S_I
        CMP, CMP, CMP, CMP, CMP, CMP, CMP, CMP, CMP, // S_F
        CMP, 1, 1, -1, CMP, CMP, -1, CMP, CMP,       // S_Z
    ];
    let at = |s: &[u8], k: usize| s.get(k).copied().unwrap_or(0);
    let class = |c: u8| usize::from(c == b'0') + usize::from(c.is_ascii_digit());
    let (mut i1, mut i2) = (1usize, 1usize);
    let mut c1 = at(s1, 0);
    let mut c2 = at(s2, 0);
    let mut state = S_N + class(c1);
    let diff = loop {
        let diff = i32::from(c1) - i32::from(c2);
        if diff != 0 {
            break diff;
        }
        if c1 == 0 {
            return Ordering::Equal;
        }
        state = NEXT_STATE[state];
        c1 = at(s1, i1);
        c2 = at(s2, i2);
        i1 += 1;
        i2 += 1;
        state += class(c1);
    };
    let r = match RESULT_TYPE[state * 3 + class(c2)] {
        CMP => diff,
        LEN => {
            loop {
                let d1 = at(s1, i1).is_ascii_digit();
                i1 += 1;
                if !d1 {
                    break;
                }
                let d2 = at(s2, i2).is_ascii_digit();
                i2 += 1;
                if !d2 {
                    return Ordering::Greater;
                }
            }
            if at(s2, i2).is_ascii_digit() {
                -1
            } else {
                diff
            }
        }
        v => i32::from(v),
    };
    r.cmp(&0)
}

// ---------------------------------------------------------------------
// entries
// ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    File,
    Dir,
    Link,
    Other,
}

struct Entry {
    name: String,
    native: PathBuf,
    /// lstat type (a symbolic link or junction is Link)
    kind: Kind,
    /// stat type: a link's target, Other when it dangles
    target_kind: Kind,
    isdir: bool,
    /// the x bits of the stat mode (the target's for a link)
    exec: bool,
    readonly: bool,
    lnk: Option<String>,
    orphan: bool,
    size: u64,
    mtime: i64,
    ctime: i64,
    err: Option<String>,
    child: Option<Vec<Entry>>,
}

fn epoch_secs(t: std::io::Result<SystemTime>) -> i64 {
    match t {
        Ok(t) => match t.duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_secs() as i64,
            Err(e) => -(e.duration().as_secs() as i64),
        },
        Err(_) => 0,
    }
}

fn kind_of(ft: fs::FileType) -> Kind {
    if ft.is_symlink() {
        Kind::Link
    } else if ft.is_dir() {
        Kind::Dir
    } else if ft.is_file() {
        Kind::File
    } else {
        Kind::Other
    }
}

/// The x bits as tree reads them: the mode on Unix, the program
/// extensions on Windows (`name` is the file, or a link's target).
fn is_exec(name: &str, meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = name;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| {
                ["exe", "com", "bat", "cmd"]
                    .iter()
                    .any(|x| e.eq_ignore_ascii_case(x))
            })
    }
}

/// tree.c getinfo with the -P/-I/-d filters; `lst` is the entry's own
/// (non-following) metadata. None when the entry is filtered out.
fn getinfo(
    o: &Opts,
    name: &str,
    native: &Path,
    lst: fs::Metadata,
    use_patterns: bool,
) -> Option<Entry> {
    let kind = kind_of(lst.file_type());
    let (st, orphan) = if kind == Kind::Link {
        match fs::metadata(native) {
            Ok(m) => (Some(m), false),
            Err(_) => (None, true),
        }
    } else {
        (None, false)
    };
    let target_kind = match (&st, kind) {
        (Some(m), Kind::Link) => kind_of(m.file_type()),
        (None, Kind::Link) => Kind::Other,
        _ => kind,
    };
    let isdir = target_kind == Kind::Dir;
    if use_patterns
        && kind != Kind::Dir
        && !(o.lflag && isdir)
        && !o.patterns.is_empty()
        && !patinclude(o, name.as_bytes(), isdir)
    {
        return None;
    }
    if !o.ipatterns.is_empty() && patignore(o, name.as_bytes(), isdir) {
        return None;
    }
    if o.dflag && !isdir {
        return None;
    }
    let lnk = if kind == Kind::Link {
        Some(match fs::read_link(native) {
            Ok(t) => t.to_string_lossy().into_owned(),
            Err(_) => "[Error reading symbolic link information]".to_string(),
        })
    } else {
        None
    };
    let exec = match (&st, &lnk) {
        (Some(m), Some(t)) => is_exec(t, m),
        (None, Some(_)) => false,
        _ => is_exec(name, &lst),
    };
    let mtime = epoch_secs(lst.modified());
    Some(Entry {
        name: name.to_string(),
        native: native.to_path_buf(),
        kind,
        target_kind,
        isdir,
        exec,
        readonly: lst.permissions().readonly(),
        lnk,
        orphan,
        size: lst.len(),
        mtime,
        ctime: mtime,
        err: None,
        child: None,
    })
}

/// stat2info: an operand's own (lstat) information.
fn operand_info(native: &Path, name: &str) -> Option<Entry> {
    let lst = fs::symlink_metadata(native).ok()?;
    let kind = kind_of(lst.file_type());
    let mtime = epoch_secs(lst.modified());
    Some(Entry {
        name: name.to_string(),
        native: native.to_path_buf(),
        kind,
        target_kind: kind,
        isdir: kind == Kind::Dir,
        exec: kind == Kind::File && is_exec(name, &lst),
        readonly: lst.permissions().readonly(),
        lnk: None,
        orphan: false,
        size: lst.len(),
        mtime,
        ctime: mtime,
        err: None,
        child: None,
    })
}

/// tree.c read_dir: `(entries, n)`, n = -1 when the directory cannot be
/// opened; entries is None when nothing is listed.
fn read_dir(o: &Opts, native: &Path, use_patterns: bool) -> (Option<Vec<Entry>>, i64) {
    let Ok(rd) = fs::read_dir(native) else {
        return (None, -1);
    };
    let mut v = Vec::new();
    for item in rd {
        let Ok(item) = item else {
            continue;
        };
        let name = item.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." || (!o.aflag && name.starts_with('.')) {
            continue;
        }
        let path = item.path();
        // the directory-scan metadata never follows links (lstat) and
        // needs no open handle, so in-use system files still list
        let lst = match item.metadata() {
            Ok(m) => m,
            Err(_) => match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            },
        };
        if let Some(e) = getinfo(o, &name, &path, lst, use_patterns) {
            v.push(e);
        }
    }
    let n = v.len() as i64;
    if v.is_empty() {
        (None, 0)
    } else {
        (Some(v), n)
    }
}

fn base_cmp(o: &Opts, a: &Entry, b: &Entry) -> Ordering {
    let names = || a.name.as_bytes().cmp(b.name.as_bytes());
    let v = match o.sort {
        Sort::Name => names(),
        Sort::Version => strverscmp(a.name.as_bytes(), b.name.as_bytes()),
        Sort::Mtime if a.mtime == b.mtime => names(),
        Sort::Mtime => a.mtime.cmp(&b.mtime),
        Sort::Ctime if a.ctime == b.ctime => names(),
        Sort::Ctime => a.ctime.cmp(&b.ctime),
        Sort::Size if a.size == b.size => names(),
        Sort::Size => b.size.cmp(&a.size),
        Sort::None => Ordering::Equal,
    };
    if o.reverse {
        v.reverse()
    } else {
        v
    }
}

/// The topsort qsort: dirsfirst/filesfirst over the base sort.
fn sort_entries(o: &Opts, v: &mut [Entry]) {
    if o.top == Top::Base && o.sort == Sort::None {
        return;
    }
    v.sort_by(|a, b| {
        if a.isdir != b.isdir {
            match o.top {
                Top::DirsFirst => {
                    return if a.isdir {
                        Ordering::Less
                    } else {
                        Ordering::Greater
                    }
                }
                Top::FilesFirst => {
                    return if a.isdir {
                        Ordering::Greater
                    } else {
                        Ordering::Less
                    }
                }
                Top::Base => {}
            }
        }
        base_cmp(o, a, b)
    });
}

// ---------------------------------------------------------------------
// colors (color.c)
// ---------------------------------------------------------------------

struct Colors {
    codes: Vec<(String, String)>,
    /// `*EXT=code`, later definitions first (color.c prepends)
    exts: Vec<(String, String)>,
    left: String,
    right: String,
    end: String,
    /// `ln=target`: a link's name takes its target's color
    linktarget: bool,
}

impl Colors {
    fn parse(spec: &str) -> Colors {
        const KEYS: &[&str] = &[
            "rs", "no", "fi", "di", "ln", "pi", "do", "bd", "cd", "or", "so", "su", "sg", "tw",
            "ow", "st", "ex", "mi", "lc", "rc", "ec",
        ];
        let mut codes: Vec<(String, String)> = Vec::new();
        let mut exts: Vec<(String, String)> = Vec::new();
        let mut linktarget = false;
        for item in spec.split(':').filter(|s| !s.is_empty()) {
            let mut kv = item.split('=').filter(|s| !s.is_empty());
            let Some(key) = kv.next() else {
                continue;
            };
            let Some(val) = kv.next() else {
                continue;
            };
            if let Some(ext) = key.strip_prefix('*') {
                exts.insert(0, (ext.to_string(), val.to_string()));
                continue;
            }
            if !KEYS.contains(&key) {
                continue;
            }
            let val = if key == "ln" && val.eq_ignore_ascii_case("target") {
                linktarget = true;
                "01;36"
            } else {
                val
            };
            codes.retain(|(k, _)| k != key);
            codes.push((key.to_string(), val.to_string()));
        }
        let get = |k: &str| codes.iter().find(|(c, _)| c == k).map(|(_, v)| v.clone());
        let left = get("lc").unwrap_or_else(|| "\x1b[".to_string());
        let right = get("rc").unwrap_or_else(|| "m".to_string());
        let reset = get("rs").unwrap_or_else(|| "0".to_string());
        let end = get("ec").unwrap_or_else(|| format!("{left}{reset}{right}"));
        Colors {
            codes,
            exts,
            left,
            right,
            end,
            linktarget,
        }
    }

    fn print(&self, out: &mut Vec<u8>, key: &str) -> bool {
        match self.codes.iter().find(|(k, _)| k == key) {
            Some((_, code)) => {
                self.emit(out, code);
                true
            }
            None => false,
        }
    }

    fn emit(&self, out: &mut Vec<u8>, code: &str) {
        out.extend_from_slice(self.left.as_bytes());
        out.extend_from_slice(code.as_bytes());
        out.extend_from_slice(self.right.as_bytes());
    }

    /// color.c color(): orphan/missing first, then by file type, then by
    /// extension for regular files.
    fn color(
        &self,
        out: &mut Vec<u8>,
        kind: Kind,
        exec: bool,
        name: &str,
        orphan: bool,
        islink: bool,
    ) -> bool {
        if orphan && self.print(out, if islink { "mi" } else { "or" }) {
            return true;
        }
        match kind {
            Kind::Dir => self.print(out, "di"),
            Kind::Link => self.print(out, "ln"),
            Kind::File => {
                if exec && self.print(out, "ex") {
                    return true;
                }
                let nb = name.as_bytes();
                for (ext, code) in &self.exts {
                    let eb = ext.as_bytes();
                    if nb.len() >= eb.len() && &nb[nb.len() - eb.len()..] == eb {
                        self.emit(out, code);
                        return true;
                    }
                }
                self.print(out, "fi")
            }
            Kind::Other => self.print(out, "no"),
        }
    }
}

/// color.c parse_dir_colors; the library's stdout is never a terminal,
/// so only -C or CLICOLOR_FORCE turn colors on.
fn parse_dir_colors(o: &mut Opts, ctx: &Ctx) -> Option<Colors> {
    if env_str(ctx, "NO_COLOR").is_some_and(|s| !s.is_empty()) {
        o.nocolor = true;
    }
    // an unset TERM switches colors off on Unix; Windows consoles have no
    // TERM convention and render ANSI sequences anyway
    if !cfg!(windows) && env_str(ctx, "TERM").is_none() {
        return None;
    }
    let cc = env_str(ctx, "CLICOLOR").is_some();
    if env_str(ctx, "CLICOLOR_FORCE").is_some() && !o.nocolor {
        o.force_color = true;
    }
    let mut s = env_str(ctx, "TREE_COLORS").or_else(|| env_str(ctx, "LS_COLORS"));
    if s.as_deref().is_none_or(str::is_empty) && (o.force_color || cc) {
        s = Some(DEFAULT_COLORS.to_string());
    }
    let s = s?;
    if !o.force_color {
        return None;
    }
    Some(Colors::parse(&s))
}

// ---------------------------------------------------------------------
// formatting helpers
// ---------------------------------------------------------------------

/// The permission bits as tree's prot() sees them.
fn mode_bits(e: &Entry) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = fs::symlink_metadata(&e.native) {
            return m.permissions().mode() & 0o7777;
        }
    }
    match e.kind {
        Kind::Link => 0o777,
        Kind::Dir => 0o755,
        _ => {
            let m = if e.exec { 0o755 } else { 0o644 };
            if e.readonly {
                m & !0o222
            } else {
                m
            }
        }
    }
}

/// tree.c prot().
fn prot(e: &Entry) -> String {
    let mut s = String::with_capacity(10);
    s.push(match e.kind {
        Kind::File => '-',
        Kind::Dir => 'd',
        Kind::Link => 'l',
        Kind::Other => '?',
    });
    let m = mode_bits(e);
    let mut buf: Vec<char> = b"rwxrwxrwx"
        .iter()
        .enumerate()
        .map(|(i, &l)| {
            if m & (0o400 >> i) != 0 {
                l as char
            } else {
                '-'
            }
        })
        .collect();
    if m & 0o4000 != 0 {
        buf[2] = if buf[2] == '-' { 'S' } else { 's' };
    }
    if m & 0o2000 != 0 {
        buf[5] = if buf[5] == '-' { 'S' } else { 's' };
    }
    if m & 0o1000 != 0 {
        buf[8] = if buf[8] == '-' { 'T' } else { 't' };
    }
    s.extend(buf);
    s
}

/// tree.c psize.
fn psize(o: &Opts, size: u64) -> String {
    if o.hflag || o.siflag {
        let unit: &[u8] = if o.siflag { b"dkMGTPEZY" } else { b"BKMGTPEZY" };
        let base = if o.siflag { 1000u64 } else { 1024 };
        let mut size = size;
        let mut idx = usize::from(size >= base);
        while size >= base * base {
            idx += 1;
            size /= base;
        }
        if idx == 0 {
            return format!(" {size:4}");
        }
        let f = f64::from(size as f32 / base as f32);
        if size / base >= 10 {
            format!(" {:3.0}{}", f, unit[idx] as char)
        } else {
            format!(" {:3.1}{}", f, unit[idx] as char)
        }
    } else {
        format!(" {size:11}")
    }
}

/// tree.c Ftype.
fn ftype_char(o: &Opts, kind: Kind, exec: bool) -> Option<u8> {
    match kind {
        Kind::Dir if !o.dflag => Some(b'/'),
        Kind::Link => Some(b'@'),
        Kind::File if exec => Some(b'*'),
        _ => None,
    }
}

/// iswprint under a UTF-8 codeset (the ls rule): controls, format
/// characters, line/paragraph separators and noncharacters are not.
fn is_wprint(c: char) -> bool {
    let u = c as u32;
    if (0x20..0x7f).contains(&u) {
        return true;
    }
    if u < 0xa0 {
        return false;
    }
    !matches!(u,
        0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064 | 0xfeff
        | 0x2028 | 0x2029 | 0xfdd0..=0xfdef)
        && u & 0xfffe != 0xfffe
}

/// tree.c printit.
fn printit(o: &Opts, out: &mut Vec<u8>, s: &str) {
    if o.big_n {
        if o.big_q {
            out.push(b'"');
        }
        out.extend_from_slice(s.as_bytes());
        if o.big_q {
            out.push(b'"');
        }
        return;
    }
    if o.big_q {
        out.push(b'"');
    }
    if o.utf8 {
        for c in s.chars() {
            if is_wprint(c) {
                let mut b = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            } else if o.qflag {
                out.push(b'?');
            } else {
                out.extend_from_slice(format!("\\{:03o}", c as u32).as_bytes());
            }
        }
    } else {
        for &c in s.as_bytes() {
            if (7..=13).contains(&c)
                || c == b'\\'
                || (c == b'"' && o.big_q)
                || (c == b' ' && !o.big_q)
            {
                out.push(b'\\');
                out.push(if c > 13 {
                    c
                } else {
                    b"abtnvfr"[usize::from(c - 7)]
                });
            } else if (0x20..0x7f).contains(&c) {
                out.push(c);
            } else if o.qflag {
                out.push(b'?');
            } else {
                out.extend_from_slice(format!("\\{c:03o}").as_bytes());
            }
        }
    }
    if o.big_q {
        out.push(b'"');
    }
}

fn json_encode(out: &mut Vec<u8>, s: &str) {
    const CTRL: &[u8; 32] = b"0-------btn-fr------------------";
    for &c in s.as_bytes() {
        if c < 32 {
            let e = CTRL[usize::from(c)];
            if e != b'-' {
                out.push(b'\\');
                out.push(e);
            } else {
                out.extend_from_slice(format!("\\u{c:04x}").as_bytes());
            }
        } else if c == b'"' || c == b'\\' {
            out.push(b'\\');
            out.push(c);
        } else {
            out.push(c);
        }
    }
}

fn html_encode(out: &mut Vec<u8>, s: &str) {
    for &c in s.as_bytes() {
        match c {
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'&' => out.extend_from_slice(b"&amp;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            _ => out.push(c),
        }
    }
}

fn ftype_name(kind: Kind) -> &'static str {
    match kind {
        Kind::File => "file",
        Kind::Dir => "directory",
        Kind::Link => "link",
        Kind::Other => "unknown",
    }
}

// ---------------------------------------------------------------------
// the listing (list.c driving the unix/json/xml listing calls)
// ---------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
struct Totals {
    dirs: i64,
    files: i64,
    size: u64,
}

struct Lister<'a, 'e> {
    o: &'a Opts,
    ctx: &'a Ctx<'e>,
    sink: &'a mut dyn Write,
    write_err: Option<std::io::Error>,
    out: Vec<u8>,
    /// tree's `dirs[]`: 1 = more entries follow at that level, 2 = last
    dirs: Vec<u8>,
    errors: i64,
    ld: &'static LineDraw,
    colors: Option<Colors>,
    /// findino/saveino over canonical paths (only consulted for -l)
    seen: HashSet<PathBuf>,
    zone: Option<crate::date::TimeZone>,
    now: i64,
}

impl Lister<'_, '_> {
    fn nl(&self) -> &'static [u8] {
        if self.o.noindent {
            b""
        } else {
            b"\n"
        }
    }

    fn put(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }

    fn spill(&mut self, all: bool) {
        if self.out.len() < FLUSH_AT && !all {
            return;
        }
        if self.write_err.is_none() {
            if let Err(e) = self.sink.write_all(&self.out) {
                self.write_err = Some(e);
            }
        }
        self.out.clear();
    }

    fn set_dirs(&mut self, lev: usize, v: u8) {
        if self.dirs.len() < lev + 2 {
            self.dirs.resize(lev + 2, 0);
        }
        self.dirs[lev] = v;
    }

    fn dir_at(&self, i: usize) -> u8 {
        self.dirs.get(i).copied().unwrap_or(0)
    }

    /// findino + saveino: true when the directory was already seen.
    fn see(&mut self, native: &Path) -> bool {
        if !self.o.lflag {
            return false;
        }
        match fs::canonicalize(native) {
            Ok(c) => !self.seen.insert(c),
            Err(_) => false,
        }
    }

    /// tree.c indent.
    fn indent(&mut self, maxlevel: usize) {
        if self.o.ansilines {
            if self.dir_at(1) != 0 {
                self.put(b"\x1b(0");
            }
            let mut i = 1;
            while i <= maxlevel && self.dir_at(i) != 0 {
                let piece: &[u8] = if self.dir_at(i + 1) != 0 {
                    if self.dir_at(i) == 1 {
                        b"\x78   "
                    } else {
                        b"    "
                    }
                } else if self.dir_at(i) == 1 {
                    b"\x74\x71\x71 "
                } else {
                    b"\x6d\x71\x71 "
                };
                self.put(piece);
                i += 1;
            }
            if self.dir_at(1) != 0 {
                self.put(b"\x1b(B");
            }
            return;
        }
        let mut i = 1;
        while i <= maxlevel && self.dir_at(i) != 0 {
            let piece: &[u8] = if self.dir_at(i + 1) != 0 {
                if self.dir_at(i) == 1 {
                    self.ld.vert
                } else {
                    b"   "
                }
            } else if self.dir_at(i) == 1 {
                self.ld.vert_left
            } else {
                self.ld.corner
            };
            self.put(piece);
            self.put(b" ");
            i += 1;
        }
    }

    /// json_indent / xml_indent.
    fn tag_indent(&mut self, level: i64) {
        self.put(b"  ");
        for _ in 0..level.max(0) {
            self.put(b"  ");
        }
    }

    fn do_date(&self, t: i64) -> String {
        let (off, name) = match &self.zone {
            Some(z) => z.at(t),
            None => (0, "UTC".to_string()),
        };
        let dt = crate::date::DateTime::from_epoch(t, off, name);
        if let Some(f) = &self.o.timefmt {
            return crate::date::strftime(&dt, f);
        }
        const SIXMONTHS: i64 = 6 * 31 * 24 * 60 * 60;
        if t > self.now || t + SIXMONTHS < self.now {
            crate::date::strftime(&dt, "%b %e  %Y")
        } else {
            crate::date::strftime(&dt, "%b %e %R")
        }
    }

    /// uidtoname/gidtoname: the account name, else its id.
    fn accounts(&self, e: &Entry) -> (String, String) {
        let ((oid, oname), (gid, gname)) =
            crate::fs_win::imp::file_accounts(self.ctx, &e.native.to_string_lossy());
        let pick = |id: String, name: String| if name.is_empty() { id } else { name };
        (pick(oid, oname), pick(gid, gname))
    }

    /// tree.c fillinfo: the bracketed metadata, empty when none is asked.
    fn fillinfo(&self, e: &Entry) -> String {
        let o = self.o;
        let mut s = String::new();
        if o.pflag {
            s.push(' ');
            s.push_str(&prot(e));
        }
        if o.uflag || o.gflag {
            let (owner, group) = self.accounts(e);
            let fit = |n: &str| {
                let n: String = n.chars().take(32).collect();
                format!(" {n:<8}")
            };
            if o.uflag {
                s.push_str(&fit(&owner));
            }
            if o.gflag {
                s.push_str(&fit(&group));
            }
        }
        if o.sflag {
            s.push_str(&psize(o, e.size));
        }
        if o.big_d {
            s.push(' ');
            s.push_str(&self.do_date(if o.cflag { e.ctime } else { e.mtime }));
        }
        if s.starts_with(' ') {
            s.replace_range(..1, "[");
            s.push(']');
        }
        s
    }

    fn intro(&mut self) {
        match self.o.format {
            Format::Unix => {}
            Format::Json => {
                self.put(b"[");
                let nl = self.nl();
                self.put(nl);
            }
            Format::Xml => {
                self.put(b"<?xml version=\"1.0\"");
                if let Some(cs) = &self.o.charset {
                    let attr = format!(" encoding=\"{cs}\"");
                    self.put(attr.as_bytes());
                }
                self.put(b"?>");
                let nl = self.nl();
                self.put(nl);
                self.put(b"<tree>");
                self.put(nl);
            }
        }
    }

    fn outtro(&mut self) {
        match self.o.format {
            Format::Unix => {}
            Format::Json => {
                let nl = self.nl();
                self.put(nl);
                self.put(b"]\n");
            }
            Format::Xml => self.put(b"</tree>\n"),
        }
    }

    /// The printinfo listing call; a missing operand (None) has no
    /// metadata and the type "unknown".
    fn printinfo(&mut self, e: Option<&Entry>, level: usize) {
        match self.o.format {
            Format::Unix => {
                let info = e.map(|e| self.fillinfo(e)).unwrap_or_default();
                if self.o.metafirst {
                    if info.starts_with('[') {
                        self.put(info.as_bytes());
                        self.put(b"  ");
                    }
                    if !self.o.noindent {
                        self.indent(level);
                    }
                } else {
                    if !self.o.noindent {
                        self.indent(level);
                    }
                    if info.starts_with('[') {
                        self.put(info.as_bytes());
                        self.put(b"  ");
                    }
                }
            }
            Format::Json | Format::Xml => {
                if !self.o.noindent {
                    self.tag_indent(level as i64);
                }
                let kind = e.map_or(Kind::Other, |e| e.kind);
                let head = if self.o.format == Format::Json {
                    format!("{{\"type\":\"{}\"", ftype_name(kind))
                } else {
                    format!("<{}", ftype_name(kind))
                };
                self.put(head.as_bytes());
            }
        }
    }

    /// json_fillinfo / xml_fillinfo.
    fn tag_fillinfo(&mut self, e: &Entry, xml: bool) {
        let o = self.o;
        let attr = |k: &str, v: &str| {
            if xml {
                format!(" {k}=\"{v}\"")
            } else {
                format!(",\"{k}\":\"{v}\"")
            }
        };
        let mut s = String::new();
        if o.pflag {
            s.push_str(&attr("mode", &format!("{:04o}", mode_bits(e))));
            s.push_str(&attr("prot", &prot(e)));
        }
        if o.uflag || o.gflag {
            let (owner, group) = self.accounts(e);
            if o.uflag {
                s.push_str(&attr("user", &owner));
            }
            if o.gflag {
                s.push_str(&attr("group", &group));
            }
        }
        if o.sflag {
            if xml {
                s.push_str(&format!(" size=\"{}\"", e.size));
            } else if o.hflag || o.siflag {
                s.push_str(&format!(",\"size\":\"{}\"", psize(o, e.size).trim_start()));
            } else {
                s.push_str(&format!(",\"size\":{}", e.size));
            }
        }
        if o.big_d {
            let d = self.do_date(if o.cflag { e.ctime } else { e.mtime });
            s.push_str(&attr("time", &d));
        }
        self.put(s.as_bytes());
    }

    /// The printfile listing call; returns needsclosed.
    fn printfile(&mut self, filename: &str, e: Option<&Entry>, descend: i32) -> bool {
        match self.o.format {
            Format::Unix => {
                let mut colored = false;
                if let (Some(e), Some(c)) = (e, &self.colors) {
                    let kind = if e.lnk.is_some() && c.linktarget {
                        e.target_kind
                    } else {
                        e.kind
                    };
                    colored = c.color(&mut self.out, kind, e.exec, &e.name, e.orphan, false);
                }
                printit(self.o, &mut self.out, filename);
                if colored {
                    if let Some(c) = &self.colors {
                        self.out.extend_from_slice(c.end.as_bytes());
                    }
                }
                let Some(e) = e else {
                    return false;
                };
                if self.o.big_f && e.lnk.is_none() {
                    if let Some(ch) = ftype_char(self.o, e.kind, e.exec) {
                        self.out.push(ch);
                    }
                }
                if let Some(l) = &e.lnk {
                    self.put(b" -> ");
                    let mut lc = false;
                    if let Some(c) = &self.colors {
                        lc = c.color(&mut self.out, e.target_kind, e.exec, l, e.orphan, true);
                    }
                    printit(self.o, &mut self.out, l);
                    if lc {
                        if let Some(c) = &self.colors {
                            self.out.extend_from_slice(c.end.as_bytes());
                        }
                    }
                    if self.o.big_f {
                        if let Some(ch) = ftype_char(self.o, e.target_kind, e.exec) {
                            self.out.push(ch);
                        }
                    }
                }
                false
            }
            Format::Json => {
                self.put(b",\"name\":\"");
                json_encode(&mut self.out, filename);
                self.put(b"\"");
                if let Some(e) = e {
                    if let Some(l) = &e.lnk {
                        self.put(b",\"target\":\"");
                        json_encode(&mut self.out, l);
                        self.put(b"\"");
                    }
                    self.tag_fillinfo(e, false);
                    if let Some(err) = &e.err {
                        let s = format!(",\"error\": \"{err}\"");
                        self.put(s.as_bytes());
                    }
                }
                if descend != 0 {
                    self.put(b",\"contents\":[");
                } else {
                    self.put(b"}");
                }
                descend != 0
            }
            Format::Xml => {
                self.put(b" name=\"");
                html_encode(&mut self.out, filename);
                self.put(b"\"");
                if let Some(e) = e {
                    if let Some(l) = &e.lnk {
                        self.put(b" target=\"");
                        html_encode(&mut self.out, l);
                        self.put(b"\"");
                    }
                    self.tag_fillinfo(e, true);
                }
                self.put(b">");
                true
            }
        }
    }

    fn error(&mut self, msg: &str) {
        let s = match self.o.format {
            Format::Unix => format!("  [{msg}]"),
            Format::Json => format!(
                "{{\"error\": \"{msg}\"}}{}",
                if self.o.noindent { "" } else { "\n" }
            ),
            Format::Xml => format!("<error>{msg}</error>"),
        };
        self.put(s.as_bytes());
    }

    /// The newline listing call (every caller passes postdir = 0).
    fn newline(&mut self, needcomma: bool) {
        match self.o.format {
            Format::Unix | Format::Xml => self.put(b"\n"),
            Format::Json => {
                if needcomma {
                    self.put(b",");
                }
                let nl = self.nl();
                self.put(nl);
            }
        }
        self.spill(false);
    }

    fn close(&mut self, e: Option<&Entry>, level: i64, needcomma: bool) {
        match self.o.format {
            Format::Unix => {}
            Format::Json => {
                if !self.o.noindent {
                    self.tag_indent(level);
                }
                self.put(b"]}");
                if needcomma {
                    self.put(b",");
                }
                if !self.o.noindent {
                    self.put(b"\n");
                }
            }
            Format::Xml => {
                if !self.o.noindent && level >= 0 {
                    self.tag_indent(level);
                }
                let tag = format!("</{}>", e.map_or("unknown", |e| ftype_name(e.kind)));
                self.put(tag.as_bytes());
                if !self.o.noindent {
                    self.put(b"\n");
                }
            }
        }
    }

    fn report(&mut self, tot: Totals) {
        let o = self.o;
        let (d, f) = (tot.dirs, tot.files);
        let dw = if d == 1 { "y" } else { "ies" };
        let fw = if f == 1 { "" } else { "s" };
        let s = match o.format {
            Format::Unix => {
                let mut s = String::from("\n");
                if o.du {
                    let unit = if o.hflag || o.siflag { "" } else { " bytes" };
                    s.push_str(&format!("{}{unit} used in ", psize(o, tot.size)));
                }
                if o.dflag {
                    s.push_str(&format!("{d} director{dw}\n"));
                } else {
                    s.push_str(&format!("{d} director{dw}, {f} file{fw}\n"));
                }
                s
            }
            Format::Json => {
                let mut s = format!(
                    ",{}{{\"type\":\"report\"",
                    if o.noindent { "" } else { "\n  " }
                );
                if o.du {
                    s.push_str(&format!(",\"size\":{}", tot.size));
                }
                s.push_str(&format!(",\"directories\":{d}"));
                if !o.dflag {
                    s.push_str(&format!(",\"files\":{f}"));
                }
                s.push('}');
                s
            }
            Format::Xml => {
                let nl = if o.noindent { "" } else { "\n" };
                let i1 = if o.noindent { "" } else { "  " };
                let i2 = if o.noindent { "" } else { "    " };
                let mut s = format!("{i1}<report>{nl}");
                if o.du {
                    s.push_str(&format!("{i2}<size>{}</size>{nl}", tot.size));
                }
                s.push_str(&format!("{i2}<directories>{d}</directories>{nl}"));
                if !o.dflag {
                    s.push_str(&format!("{i2}<files>{f}</files>{nl}"));
                }
                s.push_str(&format!("{i1}</report>{nl}"));
                s
            }
        };
        self.put(s.as_bytes());
    }

    /// The path list.c descends into for a directory entry: the entry's
    /// own path, or for a followed link `dirname/target` (an absolute
    /// target as is).
    fn link_path(dirname: &str, path: &str, e: &Entry, fflag: bool) -> String {
        match &e.lnk {
            None => path.to_string(),
            Some(l) if l.starts_with('/') || Path::new(l).is_absolute() => l.clone(),
            Some(l) if fflag && dirname == "/" => format!("{dirname}{l}"),
            Some(l) => format!("{dirname}/{l}"),
        }
    }

    /// tree.c unix_getfulltree (--du, --prune, --matchdirs).
    fn getfulltree(
        &mut self,
        d: &str,
        native: &Path,
        lev: i64,
        size: &mut u64,
        err: &mut Option<String>,
    ) -> Option<Vec<Entry>> {
        let o = self.o;
        *err = None;
        if o.level >= 0 && lev > o.level {
            return None;
        }
        // a directory whose path below the top matches -P lists all of
        // its contents
        let mut use_patterns = true;
        if o.matchdirs && !o.patterns.is_empty() && lev > 0 {
            let parts: Vec<&str> = d.split('/').collect();
            let take = (lev as usize).min(parts.len());
            let rel = parts[parts.len() - take..].join("/");
            if !rel.is_empty() && patinclude(o, rel.as_bytes(), true) {
                use_patterns = false;
            }
        }
        let (dir, n) = read_dir(o, native, use_patterns);
        let Some(mut dir) = dir else {
            if n != 0 {
                *err = Some("error opening dir".to_string());
            }
            return None;
        };
        if o.flimit > 0 && n > o.flimit {
            *err = Some(format!("{n} entries exceeds filelimit, not opening dir"));
            return None;
        }
        let mut k = 0;
        while k < dir.len() {
            if dir[k].isdir {
                let path = if o.fflag && d == "/" {
                    format!("{d}{}", dir[k].name)
                } else {
                    format!("{d}/{}", dir[k].name)
                };
                let mut sub_size = dir[k].size;
                let mut sub_err = None;
                let mut child = None;
                if dir[k].lnk.is_some() {
                    if o.lflag {
                        if self.see(&dir[k].native) {
                            sub_err = Some("recursive, not followed".to_string());
                        } else {
                            let p = Self::link_path(d, &path, &dir[k], o.fflag);
                            let native = dir[k].native.clone();
                            child =
                                self.getfulltree(&p, &native, lev + 1, &mut sub_size, &mut sub_err);
                        }
                    }
                } else {
                    self.see(&dir[k].native);
                    let native = dir[k].native.clone();
                    child = self.getfulltree(&path, &native, lev + 1, &mut sub_size, &mut sub_err);
                }
                dir[k].size = sub_size;
                dir[k].err = sub_err;
                dir[k].child = child;
                // prune empty folders unless they match the pattern
                if o.prune
                    && dir[k].child.is_none()
                    && !(o.matchdirs
                        && !o.patterns.is_empty()
                        && patinclude(o, dir[k].name.as_bytes(), true))
                {
                    dir.remove(k);
                    continue;
                }
            }
            if o.du {
                *size += dir[k].size;
            }
            k += 1;
        }
        sort_entries(o, &mut dir);
        if dir.is_empty() {
            None
        } else {
            Some(dir)
        }
    }

    /// list.c listdir.
    fn listdir(
        &mut self,
        dirname: &str,
        mut dir: Vec<Entry>,
        lev: usize,
        fulltree: bool,
    ) -> Totals {
        let o = self.o;
        let mut tot = Totals::default();
        if dir.is_empty() {
            return tot;
        }
        sort_entries(o, &mut dir);
        let count = dir.len();
        self.set_dirs(lev, if count > 1 { 1 } else { 2 });
        let es = dirname.ends_with('/');
        for (idx, mut e) in dir.into_iter().enumerate() {
            if self.write_err.is_some() {
                break;
            }
            let has_next = idx + 1 < count;
            self.printinfo(Some(&e), lev);
            let path = if es {
                format!("{dirname}{}", e.name)
            } else {
                format!("{dirname}/{}", e.name)
            };
            let filename = if o.fflag {
                path.clone()
            } else {
                e.name.clone()
            };
            let mut descend = 0i32;
            let mut err: Option<String> = None;
            let mut subdir: Option<Vec<Entry>> = None;
            let mut newpath = path.clone();
            if e.isdir {
                tot.dirs += 1;
                let found = if fulltree { false } else { self.see(&e.native) };
                if e.lnk.is_none() || o.lflag {
                    descend = 1;
                    newpath = Self::link_path(dirname, &path, &e, o.fflag);
                    if e.lnk.is_some() && found {
                        err = Some("recursive, not followed".to_string());
                        descend = -1;
                    }
                    if o.level >= 0 && lev as i64 > o.level {
                        descend = 0;
                    }
                    if descend > 0 {
                        if fulltree {
                            subdir = e.child.take();
                            err = e.err.clone();
                        } else {
                            let (sd, n) = read_dir(o, &e.native, true);
                            subdir = sd;
                            if subdir.is_none() && n != 0 {
                                err = Some("error opening dir".to_string());
                                self.errors += 1;
                            }
                            if o.flimit > 0 && n > o.flimit {
                                err =
                                    Some(format!("{n} entries exceeds filelimit, not opening dir"));
                                self.errors += 1;
                                subdir = None;
                            }
                        }
                        if subdir.is_none() {
                            descend = 0;
                        }
                    }
                }
            } else {
                tot.files += 1;
            }
            let json_errors = i32::from(o.format == Format::Json && self.errors > 0);
            let needsclosed = self.printfile(&filename, Some(&e), descend + json_errors);
            if let Some(m) = &err {
                self.error(m);
            }
            if descend > 0 {
                self.newline(false);
                let sub = self.listdir(
                    &newpath,
                    subdir.take().unwrap_or_default(),
                    lev + 1,
                    fulltree,
                );
                tot.dirs += sub.dirs;
                tot.files += sub.files;
                tot.size += sub.size;
            } else if !needsclosed {
                self.newline(has_next);
            }
            if needsclosed {
                let level = if descend != 0 { lev as i64 } else { -1 };
                self.close(Some(&e), level, has_next);
            }
            if idx + 2 == count {
                self.set_dirs(lev, 2);
            }
            tot.size += e.size;
        }
        self.set_dirs(lev, 0);
        tot
    }

    /// list.c emit_tree.
    fn emit_tree(&mut self, dirnames: &[String], fulltree: bool) {
        let o = self.o;
        let mut tot = Totals::default();
        self.intro();
        for (i, raw) in dirnames.iter().enumerate() {
            if self.write_err.is_some() {
                break;
            }
            let mut name = raw.clone();
            if o.fflag {
                while name.len() > 1 && name.ends_with('/') {
                    name.pop();
                }
            }
            let more = i + 1 < dirnames.len();
            let native = fsutil::resolve(self.ctx, &name);
            let mut info = operand_info(&native, &name);
            let mut dir: Option<Vec<Entry>> = None;
            let mut n: i64 = -1;
            if let Some(inf) = info.as_mut() {
                self.see(&native);
                if fulltree {
                    let mut size = inf.size;
                    let mut err = None;
                    dir = self.getfulltree(&name, &native, 0, &mut size, &mut err);
                    inf.size = size;
                    n = if err.is_some() { -1 } else { 0 };
                } else {
                    let (d, cnt) = read_dir(o, &native, true);
                    dir = d;
                    n = cnt;
                }
            }
            self.printinfo(info.as_ref(), 0);
            let descend = dir.is_some() || n != 0;
            let needsclosed = self.printfile(&name, info.as_ref(), i32::from(descend));
            let mut sub = Totals::default();
            if o.du {
                sub.size = info.as_ref().map_or(0, |i| i.size);
            }
            if dir.is_none() && n != 0 {
                self.error("error opening dir");
                self.newline(more);
                if info.is_none() {
                    self.errors += 1;
                } else {
                    sub.files += 1;
                }
            } else if o.flimit > 0 && n > o.flimit {
                let msg = format!("{n} entries exceeds filelimit, not opening dir");
                self.error(&msg);
                self.newline(more);
                sub.dirs += 1;
            } else {
                self.newline(false);
                if let Some(d) = dir.take() {
                    sub = self.listdir(&name, d, 1, fulltree);
                    sub.dirs += 1;
                }
            }
            if needsclosed {
                self.close(info.as_ref(), 0, more);
            }
            tot.files += sub.files;
            tot.dirs += sub.dirs;
            tot.size += sub.size;
        }
        if !o.noreport {
            self.report(tot);
        }
        self.outtro();
        self.spill(true);
    }
}

// ---------------------------------------------------------------------
// main
// ---------------------------------------------------------------------

enum Flow {
    Next,
    Exit(u32),
}

fn unsupported(io: &mut Io, opt: &str) -> std::io::Result<Flow> {
    writeln!(io.stderr, "tree: {opt}: not supported")?;
    Ok(Flow::Exit(1))
}

/// tree.c long_arg: Ok(None) when PREFIX does not start the argument;
/// `PREFIX=value`, else the next argument; Err after the diagnostic.
fn long_arg(
    argv: &[String],
    i: usize,
    n: &mut usize,
    prefix: &str,
    io: &mut Io,
) -> std::io::Result<Result<Option<String>, ()>> {
    let Some(rest) = argv[i].strip_prefix(prefix) else {
        return Ok(Ok(None));
    };
    if let Some(v) = rest.strip_prefix('=') {
        if v.is_empty() {
            writeln!(io.stderr, "tree: Missing argument to {prefix}=")?;
            return Ok(Err(()));
        }
        return Ok(Ok(Some(v.to_string())));
    }
    match argv.get(*n) {
        Some(v) => {
            *n += 1;
            Ok(Ok(Some(v.clone())))
        }
        None => {
            writeln!(io.stderr, "tree: Missing argument to {prefix}")?;
            Ok(Err(()))
        }
    }
}

/// The `--...` branch of tree.c's option loop, in its order.
fn long_option(
    o: &mut Opts,
    argv: &[String],
    i: usize,
    n: &mut usize,
    show_version: &mut bool,
    optf: &mut bool,
    io: &mut Io,
) -> std::io::Result<Flow> {
    macro_rules! arg {
        ($p:literal) => {
            match long_arg(argv, i, n, $p, io)? {
                Ok(v) => v,
                Err(()) => return Ok(Flow::Exit(1)),
            }
        };
    }
    let a = argv[i].as_str();
    match a {
        "--" => *optf = false,
        "--help" => {
            write!(io.stdout, "{USAGE_SHORT}{USAGE_LONG}")?;
            return Ok(Flow::Exit(0));
        }
        "--version" => *show_version = true,
        "--inodes" | "--device" | "--nolinks" => return unsupported(io, a),
        "--noreport" => o.noreport = true,
        "--dirsfirst" => o.top = Top::DirsFirst,
        "--filesfirst" => o.top = Top::FilesFirst,
        _ => {
            if let Some(v) = arg!("--filelimit") {
                o.flimit = atoi(&v);
                return Ok(Flow::Next);
            }
            if let Some(v) = arg!("--charset") {
                o.charset = Some(v);
                return Ok(Flow::Next);
            }
            match a {
                "--si" => {
                    o.sflag = true;
                    o.hflag = true;
                    o.siflag = true;
                    return Ok(Flow::Next);
                }
                "--du" => {
                    o.sflag = true;
                    o.du = true;
                    return Ok(Flow::Next);
                }
                "--prune" => {
                    o.prune = true;
                    return Ok(Flow::Next);
                }
                _ => {}
            }
            if let Some(v) = arg!("--timefmt") {
                o.timefmt = Some(v);
                o.big_d = true;
                return Ok(Flow::Next);
            }
            match a {
                "--ignore-case" => {
                    o.ignorecase = true;
                    return Ok(Flow::Next);
                }
                "--matchdirs" => {
                    o.matchdirs = true;
                    return Ok(Flow::Next);
                }
                _ => {}
            }
            if let Some(v) = arg!("--sort") {
                o.sort = match v.to_ascii_lowercase().as_str() {
                    "name" => Sort::Name,
                    "version" => Sort::Version,
                    "size" => Sort::Size,
                    "mtime" => Sort::Mtime,
                    "ctime" => Sort::Ctime,
                    _ => {
                        write!(
                            io.stderr,
                            "tree: Sort type '{v}' not valid, should be one of: "
                        )?;
                        writeln!(io.stdout, "name,version,size,mtime,ctime")?;
                        return Ok(Flow::Exit(1));
                    }
                };
                return Ok(Flow::Next);
            }
            match a {
                "--fromtabfile" | "--fromfile" => return unsupported(io, a),
                "--metafirst" => {
                    o.metafirst = true;
                    return Ok(Flow::Next);
                }
                _ => {}
            }
            if arg!("--gitfile").is_some() {
                return unsupported(io, "--gitfile");
            }
            if a == "--gitignore" || a == "--info" {
                return unsupported(io, a);
            }
            if arg!("--infofile").is_some() {
                return unsupported(io, "--infofile");
            }
            if arg!("--hintro").is_some() {
                return unsupported(io, "--hintro");
            }
            if arg!("--houtro").is_some() {
                return unsupported(io, "--houtro");
            }
            if a == "--fflinks" {
                return unsupported(io, a);
            }
            writeln!(io.stderr, "tree: Invalid argument `{a}'.")?;
            write!(io.stderr, "{USAGE_SHORT}")?;
            return Ok(Flow::Exit(1));
        }
    }
    Ok(Flow::Next)
}

/// WINUX_SHELL_GLOB=native: the shell left wildcards to the command
/// (#1374); an unmatched pattern stays literal.
fn expand_operands(ctx: &Ctx, names: Vec<String>) -> Vec<String> {
    let native = winux_core::win32_env_get(ctx.env, "WINUX_SHELL_GLOB")
        .is_some_and(|v| v.to_string_lossy() == "native");
    if !native {
        return names;
    }
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        match crate::glob::glob_expand_in(ctx, &name) {
            Some(matches) => out.extend(matches),
            None => out.push(name),
        }
    }
    out
}

pub fn tree_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let utf8 = utf8_locale(ctx);
    let charset = env_str(ctx, "TREE_CHARSET").or_else(|| utf8.then(|| "UTF-8".to_string()));
    let mut o = Opts::new(utf8, charset);
    let mut dirnames: Vec<String> = Vec::new();
    let mut outfile: Option<String> = None;
    let mut show_version = false;
    let mut optf = true;
    let mut i = 0usize;
    while i < argv.len() {
        let mut n = i + 1;
        let b = argv[i].as_bytes();
        if optf && b.len() > 1 && b[0] == b'-' {
            let mut j = 1usize;
            while j < b.len() {
                macro_rules! value {
                    ($opt:literal) => {
                        match argv.get(n) {
                            Some(v) => {
                                n += 1;
                                v.clone()
                            }
                            None => {
                                writeln!(
                                    io.stderr,
                                    concat!("tree: Missing argument to -", $opt, " option.")
                                )?;
                                return Ok(1);
                            }
                        }
                    };
                }
                match b[j] {
                    b'N' => o.big_n = true,
                    b'q' => o.qflag = true,
                    b'Q' => o.big_q = true,
                    b'd' => o.dflag = true,
                    b'l' => o.lflag = true,
                    b's' => o.sflag = true,
                    b'h' => {
                        o.hflag = true;
                        o.sflag = true;
                    }
                    b'u' => o.uflag = true,
                    b'g' => o.gflag = true,
                    b'f' => o.fflag = true,
                    b'F' => o.big_f = true,
                    b'a' => o.aflag = true,
                    b'p' => o.pflag = true,
                    b'i' => o.noindent = true,
                    b'C' => o.force_color = true,
                    b'n' => o.nocolor = true,
                    b'x' => {}
                    b'P' => {
                        let v = value!("P");
                        o.patterns.push(v.into_bytes());
                    }
                    b'I' => {
                        let v = value!("I");
                        o.ipatterns.push(v.into_bytes());
                    }
                    b'A' => o.ansilines = true,
                    b'S' => o.charset = Some("IBM437".to_string()),
                    b'D' => o.big_d = true,
                    b't' => o.sort = Sort::Mtime,
                    b'c' => {
                        o.sort = Sort::Ctime;
                        o.cflag = true;
                    }
                    b'r' => o.reverse = true,
                    b'v' => o.sort = Sort::Version,
                    b'U' => o.sort = Sort::None,
                    b'X' => o.format = Format::Xml,
                    b'J' => o.format = Format::Json,
                    b'H' => {
                        if argv.get(n).is_none() {
                            writeln!(io.stderr, "tree: Missing argument to -H option.")?;
                        } else {
                            writeln!(io.stderr, "tree: -H: not supported")?;
                        }
                        return Ok(1);
                    }
                    // the HTML title; nothing else prints it
                    b'T' => {
                        let _ = value!("T");
                    }
                    b'R' => o.rflag = true,
                    b'L' => {
                        let v = value!("L");
                        let level = strtoul0(&v).wrapping_sub(1) as i32;
                        if level < 0 {
                            writeln!(io.stderr, "tree: Invalid level, must be greater than 0.")?;
                            return Ok(1);
                        }
                        o.level = i64::from(level);
                    }
                    b'o' => outfile = Some(value!("o")),
                    b'-' if j == 1 => {
                        match long_option(
                            &mut o,
                            &argv,
                            i,
                            &mut n,
                            &mut show_version,
                            &mut optf,
                            io,
                        )? {
                            Flow::Next => {}
                            Flow::Exit(rc) => return Ok(rc),
                        }
                        break;
                    }
                    c => {
                        writeln!(io.stderr, "tree: Invalid argument -`{}'.", c as char)?;
                        write!(io.stderr, "{USAGE_SHORT}")?;
                        return Ok(1);
                    }
                }
                j += 1;
            }
        } else {
            dirnames.push(argv[i].clone());
        }
        i = n;
    }

    // setoutput
    let mut file_out: Option<fs::File> = None;
    if let Some(f) = &outfile {
        match fs::File::create(fsutil::resolve(ctx, f)) {
            Ok(h) => file_out = Some(h),
            Err(_) => {
                writeln!(io.stderr, "tree: invalid filename '{f}'")?;
                return Ok(1);
            }
        }
    }
    let colors = parse_dir_colors(&mut o, ctx);
    let ld = linedraw_for(o.charset.as_deref());
    let sink: &mut dyn Write = match file_out.as_mut() {
        Some(f) => f,
        None => &mut *io.stdout,
    };
    if show_version {
        let mut v = b"tree v2.1.1 ".to_vec();
        v.extend_from_slice(ld.copy);
        v.extend_from_slice(
            b" 1996 - 2023 by Steve Baker, Thomas Moore, Francesc Rocher, Florian Sesser, Kyosuke Tokoro\n",
        );
        sink.write_all(&v)?;
        return Ok(0);
    }
    if o.rflag && o.level >= 0 {
        // -R reruns tree into 00Tree.html files: HTML output only
        writeln!(io.stderr, "tree: -R: not supported")?;
        return Ok(1);
    }
    if dirnames.is_empty() {
        dirnames.push(".".to_string());
    }
    let dirnames = expand_operands(ctx, dirnames);
    if o.dflag {
        o.prune = false;
    }
    let fulltree = o.du || o.prune || o.matchdirs;
    let zone = o.big_d.then(|| crate::date::effective_zone(false, ctx.env));
    let mut lister = Lister {
        o: &o,
        ctx,
        sink,
        write_err: None,
        out: Vec::new(),
        dirs: vec![0; 2],
        errors: 0,
        ld,
        colors,
        seen: HashSet::new(),
        zone,
        now: epoch_secs(Ok(SystemTime::now())),
    };
    lister.emit_tree(&dirnames, fulltree);
    if let Some(e) = lister.write_err.take() {
        return Err(e.into());
    }
    Ok(if lister.errors > 0 { 2 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    const BR: &str = "\u{251c}\u{2500}\u{2500} ";
    const LAST: &str = "\u{2514}\u{2500}\u{2500} ";
    const VERT: &str = "\u{2502}\u{a0}\u{a0} ";
    const SP: &str = "    ";

    /// The tr1 probe fixture (the #1952 oracle runs).
    fn fixture() -> ScratchCtx {
        let sc = ScratchCtx::new("tree");
        fs::create_dir_all(sc.path("d/sub/deep")).unwrap();
        fs::create_dir_all(sc.path("d/empty")).unwrap();
        fs::create_dir_all(sc.path("d2/x")).unwrap();
        fs::write(sc.path("d/a.txt"), "hello\n").unwrap();
        fs::write(sc.path("d/b.log"), "0123456789abc").unwrap();
        fs::write(sc.path("d/sub/c.txt"), "x").unwrap();
        fs::write(sc.path("d/sub/deep/z"), "").unwrap();
        fs::write(sc.path("d/.hidden"), "yy").unwrap();
        fs::write(sc.path("d2/x/q"), "q").unwrap();
        fs::write(sc.path("d/B.txt"), "B").unwrap();
        fs::write(sc.path("d/_u"), "u").unwrap();
        sc
    }

    fn set_mtime(p: &Path, secs: u64) {
        #[cfg(windows)]
        let f = {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES + FILE_FLAG_BACKUP_SEMANTICS (dirs too)
            fs::OpenOptions::new()
                .access_mode(0x100)
                .custom_flags(0x0200_0000)
                .open(p)
                .unwrap()
        };
        #[cfg(not(windows))]
        let f = fs::File::open(p).unwrap();
        f.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }

    fn run_env(sc: &ScratchCtx, env: &[(&str, &str)], args: &[&str]) -> (u32, String, String) {
        let mut envmap = winux_core::MapEnv::new();
        envmap.set("LC_ALL", "C.UTF-8");
        for (k, v) in env {
            envmap.set(k, v);
        }
        let ctx = Ctx::new(sc.dir.clone(), &envmap);
        let mut io = MemIo::new("");
        let rc = tree_cmd(&os(args), &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        run_env(sc, &[], args)
    }

    /// `tree d` exactly as the oracle prints it (sans report).
    fn plain_d() -> String {
        format!(
            "d\n{BR}B.txt\n{BR}_u\n{BR}a.txt\n{BR}b.log\n{BR}empty\n{LAST}sub\n\
             {SP}{BR}c.txt\n{SP}{LAST}deep\n{SP}{SP}{LAST}z\n"
        )
    }

    const D2: &str = "d2\n\u{2514}\u{2500}\u{2500} x\n    \u{2514}\u{2500}\u{2500} q\n";

    #[test]
    fn operands_are_echoed_and_share_one_report() {
        let sc = fixture();
        let (rc, out, err) = run(&sc, &["d"]);
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, format!("{}\n4 directories, 6 files\n", plain_d()));
        // several operands: no blank line between them, one report
        let (rc, out, _) = run(&sc, &["d", "d2"]);
        assert_eq!(rc, 0);
        assert_eq!(out, format!("{}{D2}\n6 directories, 7 files\n", plain_d()));
        // a missing operand is a listing line, rc 2
        let (rc, out, err) = run(&sc, &["d", "nosuch", "d2"]);
        assert_eq!((rc, err.as_str()), (2, ""));
        assert_eq!(
            out,
            format!(
                "{}nosuch  [error opening dir]\n{D2}\n6 directories, 7 files\n",
                plain_d()
            )
        );
        let (rc, out, _) = run(&sc, &["nosuch"]);
        assert_eq!(rc, 2);
        assert_eq!(
            out,
            "nosuch  [error opening dir]\n\n0 directories, 0 files\n"
        );
        // a file operand counts as a file
        let (rc, out, _) = run(&sc, &["d/a.txt"]);
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "d/a.txt  [error opening dir]\n\n0 directories, 1 file\n"
        );
        // the spelling is kept; -f strips trailing slashes
        let (_, out, _) = run(&sc, &["d2/"]);
        assert_eq!(
            out,
            format!("d2/\n{LAST}x\n{SP}{LAST}q\n\n2 directories, 1 file\n")
        );
        let (_, out, _) = run(&sc, &["-f", "d2//"]);
        assert_eq!(
            out,
            format!("d2\n{LAST}d2/x\n{SP}{LAST}d2/x/q\n\n2 directories, 1 file\n")
        );
        // no operand lists "."
        let (_, out, _) = run(&sc, &["-d"]);
        assert_eq!(
            out,
            format!(
                ".\n{BR}d\n{VERT}{BR}empty\n{VERT}{LAST}sub\n{VERT}{SP}{LAST}deep\n\
                 {LAST}d2\n{SP}{LAST}x\n\n7 directories\n"
            )
        );
    }

    #[test]
    fn sorting_follows_tree() {
        let sc = fixture();
        let (_, out, _) = run(&sc, &["--dirsfirst", "d"]);
        assert_eq!(
            out,
            format!(
                "d\n{BR}empty\n{BR}sub\n{VERT}{BR}deep\n{VERT}{VERT}{LAST}z\n{VERT}{LAST}c.txt\n\
                 {BR}B.txt\n{BR}_u\n{BR}a.txt\n{LAST}b.log\n\n4 directories, 6 files\n"
            )
        );
        let (_, out, _) = run(&sc, &["--filesfirst", "d"]);
        assert_eq!(out, format!("{}\n4 directories, 6 files\n", plain_d()));
        let (_, out, _) = run(&sc, &["-r", "d"]);
        assert_eq!(
            out,
            format!(
                "d\n{BR}sub\n{VERT}{BR}deep\n{VERT}{VERT}{LAST}z\n{VERT}{LAST}c.txt\n\
                 {BR}empty\n{BR}b.log\n{BR}a.txt\n{BR}_u\n{LAST}B.txt\n\n4 directories, 6 files\n"
            )
        );
        // -t: oldest first, ties by name
        for (p, year) in [
            ("d/sub", 2018),
            ("d/empty", 2018),
            ("d/B.txt", 2019),
            ("d/a.txt", 2020),
            ("d/b.log", 2021),
            ("d/_u", 2022),
        ] {
            set_mtime(&sc.path(p), (year - 1970) * 365 * 86_400 + 200 * 86_400);
        }
        let (_, out, _) = run(&sc, &["-t", "d"]);
        assert_eq!(
            out,
            format!(
                "d\n{BR}empty\n{BR}sub\n{VERT}{BR}c.txt\n{VERT}{LAST}deep\n{VERT}{SP}{LAST}z\n\
                 {BR}B.txt\n{BR}a.txt\n{BR}b.log\n{LAST}_u\n\n4 directories, 6 files\n"
            )
        );
        let (_, out2, _) = run(&sc, &["--sort", "mtime", "d"]);
        assert_eq!(out2, out);
        let (_, out, _) = run(&sc, &["-t", "-r", "d"]);
        assert_eq!(
            out,
            format!(
                "d\n{BR}_u\n{BR}b.log\n{BR}a.txt\n{BR}B.txt\n{BR}sub\n{VERT}{BR}deep\n\
                 {VERT}{VERT}{LAST}z\n{VERT}{LAST}c.txt\n{LAST}empty\n\n4 directories, 6 files\n"
            )
        );
        // --sort=size: largest first, ties by name
        fs::create_dir(sc.path("sz")).unwrap();
        for (f, body) in [("a", "1"), ("b", "333"), ("c", "22"), ("d", "333")] {
            fs::write(sc.path(&format!("sz/{f}")), body).unwrap();
        }
        let (_, out, _) = run(&sc, &["--sort=size", "sz"]);
        assert_eq!(
            out,
            format!("sz\n{BR}b\n{BR}d\n{BR}c\n{LAST}a\n\n1 directory, 4 files\n")
        );
        let (rc, out, err) = run(&sc, &["--sort=bogus", "d"]);
        assert_eq!(rc, 1);
        assert_eq!(out, "name,version,size,mtime,ctime\n");
        assert_eq!(err, "tree: Sort type 'bogus' not valid, should be one of: ");
        // -v: glibc strverscmp
        assert_eq!(strverscmp(b"item#99", b"item#100"), Ordering::Less);
        assert_eq!(strverscmp(b"alpha1", b"alpha001"), Ordering::Greater);
        assert_eq!(strverscmp(b"part1_f012", b"part1_f01"), Ordering::Greater);
        assert_eq!(strverscmp(b"foo.009", b"foo.0"), Ordering::Less);
        assert_eq!(strverscmp(b"f9", b"f10"), Ordering::Less);
        assert_eq!(strverscmp(b"f01", b"f1"), Ordering::Less);
        assert_eq!(strverscmp(b"abc", b"abc"), Ordering::Equal);
    }

    #[test]
    fn patterns_follow_tree_patmatch() {
        let m = |name: &str, pat: &str| patmatch(name.as_bytes(), pat.as_bytes(), false, false);
        assert_eq!(m("a.txt", "*.txt|*.log"), 1);
        assert_eq!(m("b.log", "*.txt|*.log"), 1);
        assert_eq!(m("x", "|x"), -1);
        assert_eq!(m("!x", "[!a]*"), 1);
        assert_eq!(m("bx", "[!a]*"), 0);
        assert_eq!(m("bx", "[^a]*"), 1);
        assert_eq!(m("]x", "[\\]]*"), 1);
        assert_eq!(m("zz", "[a-]*"), -1);
        assert_eq!(m("a/b", "*"), 0);
        assert_eq!(m("a/b", "**"), 1);
        assert_eq!(m("dir", "dir/"), 0);
        assert_eq!(patmatch(b"dir", b"dir/", true, false), 1);
        assert_eq!(patmatch(b"B.TXT", b"b*", false, true), 1);
        // class ranges compare as signed chars: a high byte is below 'a'
        assert_eq!(m("\u{e9}", "[a-\u{7f}]*"), 0);
        let sc = fixture();
        let names = |out: &str| -> String {
            out.lines()
                .map(|l| {
                    l.trim_start_matches(|c: char| {
                        !c.is_ascii_alphanumeric() && c != '_' && c != '.'
                    })
                })
                .collect::<Vec<_>>()
                .join(",")
        };
        let cases: &[(&[&str], &str)] = &[
            (
                &["-P", "*.txt", "d"],
                "d,B.txt,a.txt,empty,sub,c.txt,deep,,4 directories, 3 files",
            ),
            (
                &["-P", "*.txt|*.log", "d"],
                "d,B.txt,a.txt,b.log,empty,sub,c.txt,deep,,4 directories, 4 files",
            ),
            (
                &["-P", "[!a]*", "d"],
                "d,a.txt,empty,sub,deep,,4 directories, 1 file",
            ),
            (
                &["-P", "[^a]*", "d"],
                "d,B.txt,_u,b.log,empty,sub,c.txt,deep,z,,4 directories, 5 files",
            ),
            (
                &["-P", "[a-]*", "d"],
                "d,B.txt,_u,a.txt,b.log,empty,sub,c.txt,deep,z,,4 directories, 6 files",
            ),
            (
                &["-P", "[\\]]*", "d"],
                "d,empty,sub,deep,,4 directories, 0 files",
            ),
            (
                &["-I", "sub", "d"],
                "d,B.txt,_u,a.txt,b.log,empty,,2 directories, 4 files",
            ),
            (
                &["-I", "sub|*.log", "d"],
                "d,B.txt,_u,a.txt,empty,,2 directories, 3 files",
            ),
            (
                &["--ignore-case", "-P", "B*", "d"],
                "d,B.txt,b.log,empty,sub,deep,,4 directories, 2 files",
            ),
            (
                &["--matchdirs", "-P", "sub", "d"],
                "d,empty,sub,c.txt,deep,,4 directories, 1 file",
            ),
            (
                &["--prune", "-P", "*.txt", "d"],
                "d,B.txt,a.txt,sub,c.txt,,2 directories, 3 files",
            ),
        ];
        for (args, want) in cases {
            let (rc, out, _) = run(&sc, args);
            assert_eq!((rc, names(&out)), (0, want.to_string()), "{args:?}");
        }
    }

    #[test]
    fn listing_options() {
        let sc = fixture();
        let (_, out, _) = run(&sc, &["-a", "-L", "1", "d"]);
        assert_eq!(
            out,
            format!(
                "d\n{BR}.hidden\n{BR}B.txt\n{BR}_u\n{BR}a.txt\n{BR}b.log\n{BR}empty\n{LAST}sub\n\n\
                 3 directories, 5 files\n"
            )
        );
        let (_, out, _) = run(&sc, &["-d", "d"]);
        assert_eq!(
            out,
            format!("d\n{BR}empty\n{LAST}sub\n{SP}{LAST}deep\n\n4 directories\n")
        );
        let (_, out, _) = run(&sc, &["-i", "d2"]);
        assert_eq!(out, "d2\nx\nq\n\n2 directories, 1 file\n");
        let (_, out, _) = run(&sc, &["-F", "d"]);
        assert!(out.starts_with(&format!("d/\n{BR}B.txt\n")));
        assert!(out.contains(&format!(
            "{BR}empty/\n{LAST}sub/\n{SP}{BR}c.txt\n{SP}{LAST}deep/\n"
        )));
        let (_, out, _) = run(&sc, &["-Q", "d2"]);
        assert_eq!(
            out,
            format!("\"d2\"\n{LAST}\"x\"\n{SP}{LAST}\"q\"\n\n2 directories, 1 file\n")
        );
        let (_, out, _) = run(&sc, &["--noreport", "d2"]);
        assert_eq!(out, D2);
        let (rc, out, _) = run(&sc, &["--filelimit", "2", "d"]);
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "d  [6 entries exceeds filelimit, not opening dir]\n\n1 directory, 0 files\n"
        );
        // a subdirectory over the limit is an error (rc 2)
        fs::create_dir_all(sc.path("fl/big")).unwrap();
        for f in ["a", "b", "c"] {
            fs::write(sc.path(&format!("fl/big/{f}")), f).unwrap();
        }
        fs::write(sc.path("fl/f"), "f").unwrap();
        let (rc, out, _) = run(&sc, &["--filelimit=2", "fl"]);
        assert_eq!(rc, 2);
        assert_eq!(
            out,
            format!(
                "fl\n{BR}big  [3 entries exceeds filelimit, not opening dir]\n{LAST}f\n\n\
                 2 directories, 1 file\n"
            )
        );
        let (_, out, _) = run(&sc, &["-p", "d2"]);
        assert_eq!(
            out,
            format!(
                "[drwxr-xr-x]  d2\n{LAST}[drwxr-xr-x]  x\n{SP}{LAST}[-rw-r--r--]  q\n\n\
                 2 directories, 1 file\n"
            )
        );
        let (_, out, _) = run(&sc, &["--metafirst", "-p", "d2"]);
        assert_eq!(
            out,
            format!(
                "[drwxr-xr-x]  d2\n[drwxr-xr-x]  {LAST}x\n[-rw-r--r--]  {SP}{LAST}q\n\n\
                 2 directories, 1 file\n"
            )
        );
        let (_, out, _) = run(&sc, &["-U", "d2"]);
        assert_eq!(out, format!("{D2}\n2 directories, 1 file\n"));
        let (_, out, _) = run(&sc, &["-L", "1", "d2"]);
        assert_eq!(out, format!("d2\n{LAST}x\n\n2 directories, 0 files\n"));
        let (rc, out, _) = run(&sc, &["-o", "out.txt", "d2"]);
        assert_eq!((rc, out.as_str()), (0, ""));
        assert_eq!(
            fs::read_to_string(sc.path("out.txt")).unwrap(),
            format!("{D2}\n2 directories, 1 file\n")
        );
    }

    #[test]
    fn sizes_dates_and_du() {
        let sc = fixture();
        fs::write(sc.path("f1280"), vec![b'x'; 1280]).unwrap();
        fs::write(sc.path("big"), vec![0u8; 2_000_000]).unwrap();
        let (_, out, _) = run(&sc, &["-s", "d/b.log"]);
        assert_eq!(
            out,
            "[         13]  d/b.log  [error opening dir]\n\n0 directories, 1 file\n"
        );
        let (_, out, _) = run(&sc, &["-h", "f1280", "big", "d/b.log"]);
        assert_eq!(
            out,
            "[1.2K]  f1280  [error opening dir]\n[1.9M]  big  [error opening dir]\n\
             [  13]  d/b.log  [error opening dir]\n\n0 directories, 3 files\n"
        );
        let (_, out, _) = run(&sc, &["--si", "f1280", "big"]);
        assert_eq!(
            out,
            "[1.3k]  f1280  [error opening dir]\n[2.0M]  big  [error opening dir]\n\n\
             0 directories, 2 files\n"
        );
        let (_, out, _) = run(&sc, &["--du", "d/b.log"]);
        assert_eq!(
            out,
            "[         13]  d/b.log  [error opening dir]\n\n          13 bytes used in 0 \
             directories, 1 file\n"
        );
        let (_, out, _) = run(&sc, &["-s", "d2/x"]);
        assert!(out.ends_with(&format!("{LAST}[          1]  q\n\n1 directory, 1 file\n")));
        let h = Opts {
            hflag: true,
            ..Opts::new(true, None)
        };
        let si = Opts {
            hflag: true,
            siflag: true,
            ..Opts::new(true, None)
        };
        assert_eq!(psize(&h, 4096), " 4.0K");
        assert_eq!(psize(&h, 1023), " 1023");
        assert_eq!(psize(&h, 16407), "  16K");
        assert_eq!(psize(&si, 4096), " 4.1k");
        assert_eq!(psize(&Opts::new(true, None), 13), "          13");
        // -D / --timefmt in TZ
        set_mtime(&sc.path("d/a.txt"), 1_560_600_000); // 2019-06-15 12:00:00 UTC
        let (_, out, _) = run_env(&sc, &[("TZ", "UTC")], &["-D", "d/a.txt"]);
        assert_eq!(
            out,
            "[Jun 15  2019]  d/a.txt  [error opening dir]\n\n0 directories, 1 file\n"
        );
        let (_, out, _) = run_env(
            &sc,
            &[("TZ", "UTC")],
            &["--timefmt=%Y-%m-%d %H:%M", "d/a.txt"],
        );
        assert!(out.starts_with("[2019-06-15 12:00]  d/a.txt"), "{out:?}");
    }

    #[test]
    fn json_and_xml_outputs() {
        let sc = fixture();
        let (_, out, _) = run(&sc, &["-J", "d2"]);
        assert_eq!(
            out,
            "[\n  {\"type\":\"directory\",\"name\":\"d2\",\"contents\":[\n    \
             {\"type\":\"directory\",\"name\":\"x\",\"contents\":[\n      \
             {\"type\":\"file\",\"name\":\"q\"}\n    ]}\n  ]}\n,\n  \
             {\"type\":\"report\",\"directories\":2,\"files\":1}\n]\n"
        );
        let (_, out, _) = run(&sc, &["-X", "d2"]);
        assert_eq!(
            out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tree>\n  <directory name=\"d2\">\n    \
             <directory name=\"x\">\n      <file name=\"q\"></file>\n    </directory>\n  \
             </directory>\n  <report>\n    <directories>2</directories>\n    \
             <files>1</files>\n  </report>\n</tree>\n"
        );
        // json.c after an error: the missing operand is an "unknown" with
        // contents, and every later entry opens a contents list (oracle)
        let (rc, out, _) = run(&sc, &["-J", "nosuch", "d2"]);
        assert_eq!(rc, 2);
        assert_eq!(
            out,
            "[\n  {\"type\":\"unknown\",\"name\":\"nosuch\",\"contents\":[\
             {\"error\": \"error opening dir\"}\n,\n  ]},\n  \
             {\"type\":\"directory\",\"name\":\"d2\",\"contents\":[\n    \
             {\"type\":\"directory\",\"name\":\"x\",\"contents\":[\n      \
             {\"type\":\"file\",\"name\":\"q\",\"contents\":[  ]}\n    ]}\n  ]}\n,\n  \
             {\"type\":\"report\",\"directories\":2,\"files\":1}\n]\n"
        );
        let (_, out, _) = run(&sc, &["-X", "nosuch"]);
        assert_eq!(
            out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tree>\n  <unknown name=\"nosuch\">\
             <error>error opening dir</error>\n  </unknown>\n  <report>\n    \
             <directories>0</directories>\n    <files>0</files>\n  </report>\n</tree>\n"
        );
        assert_eq!(
            run(&sc, &["-J", "-i", "-s", "nosuch"]).1,
            "[{\"type\":\"unknown\",\"name\":\"nosuch\",\"contents\":[\
             {\"error\": \"error opening dir\"}]},\
             {\"type\":\"report\",\"directories\":0,\"files\":0}]\n"
        );
        let (_, out, _) = run(&sc, &["-J", "-p", "-i", "d2/x"]);
        assert_eq!(
            out,
            "[{\"type\":\"directory\",\"name\":\"d2/x\",\"mode\":\"0755\",\
             \"prot\":\"drwxr-xr-x\",\"contents\":[{\"type\":\"file\",\"name\":\"q\",\
             \"mode\":\"0644\",\"prot\":\"-rw-r--r--\"}]},\
             {\"type\":\"report\",\"directories\":1,\"files\":1}]\n"
        );
    }

    #[test]
    fn charsets_and_line_art() {
        let sc = fixture();
        let ascii = "d2\n`-- x\n    `-- q\n\n2 directories, 1 file\n";
        assert_eq!(run(&sc, &["--charset=ascii", "d2"]).1, ascii);
        assert_eq!(run(&sc, &["--charset", "nosuch", "d2"]).1, ascii);
        assert_eq!(run_env(&sc, &[("LC_ALL", "C")], &["d2"]).1, ascii);
        assert_eq!(
            run_env(&sc, &[("TREE_CHARSET", "latin1")], &["d2"]).1,
            "d2\n&middot;-- x\n    &middot;-- q\n\n2 directories, 1 file\n"
        );
        let (_, out, _) = run(&sc, &["-A", "d2"]);
        assert_eq!(
            out,
            "d2\n\x1b(0mqq \x1b(Bx\n\x1b(0    mqq \x1b(Bq\n\n2 directories, 1 file\n"
        );
        let mut io = MemIo::new("");
        let envmap = winux_core::MapEnv::new();
        let ctx = Ctx::new(sc.dir.clone(), &envmap);
        tree_cmd(&os(&["-S", "d2"]), &mut io.split(), &ctx).unwrap();
        assert_eq!(
            io.output,
            b"d2\n\xc0\xc4\xc4 x\n    \xc0\xc4\xc4 q\n\n2 directories, 1 file\n"
        );
        // names: the C locale escapes, UTF-8 prints
        fs::create_dir(sc.path("sp")).unwrap();
        fs::write(sc.path("sp/a b"), "").unwrap();
        fs::write(sc.path("sp/\u{e9}"), "").unwrap();
        let (_, out, _) = run_env(&sc, &[("LC_ALL", "C")], &["sp"]);
        assert_eq!(
            out,
            "sp\n|-- a\\ b\n`-- \\303\\251\n\n1 directory, 2 files\n"
        );
        let (_, out, _) = run_env(&sc, &[("LC_ALL", "C")], &["-q", "-Q", "sp"]);
        assert_eq!(
            out,
            "\"sp\"\n|-- \"a b\"\n`-- \"??\"\n\n1 directory, 2 files\n"
        );
        let (_, out, _) = run(&sc, &["sp"]);
        assert_eq!(
            out,
            format!("sp\n{BR}a b\n{LAST}\u{e9}\n\n1 directory, 2 files\n")
        );
    }

    #[test]
    fn colors_honour_the_environment() {
        let sc = fixture();
        let dflt = format!(
            "\x1b[01;34md2\x1b[0m\n{LAST}\x1b[01;34mx\x1b[0m\n{SP}{LAST}\x1b[00mq\x1b[0m\n\n\
             2 directories, 1 file\n"
        );
        let term = ("TERM", "xterm");
        assert_eq!(run_env(&sc, &[term], &["-C", "d2"]).1, dflt);
        assert_eq!(
            run_env(&sc, &[term, ("LS_COLORS", "")], &["-C", "d2"]).1,
            dflt
        );
        assert_eq!(
            run_env(
                &sc,
                &[term, ("LS_COLORS", "di=01;31:*.txt=01;32")],
                &["-C", "d2"]
            )
            .1,
            format!(
                "\x1b[01;31md2\x1b[0m\n{LAST}\x1b[01;31mx\x1b[0m\n{SP}{LAST}q\n\n\
                 2 directories, 1 file\n"
            )
        );
        let (_, out, _) = run_env(
            &sc,
            &[term, ("TREE_COLORS", "fi=33:*.txt=01;32:*.txt=35")],
            &["-C", "-P", "*.txt", "d/sub"],
        );
        assert!(out.contains("\x1b[35mc.txt\x1b[0m"), "{out:?}");
        // the library's stdout is never a terminal: no -C, no color
        assert!(!run_env(&sc, &[term, ("LS_COLORS", "di=01;31")], &["d2"])
            .1
            .contains('\x1b'));
        assert_eq!(
            run_env(&sc, &[term, ("CLICOLOR_FORCE", "1")], &["d2"]).1,
            dflt
        );
        assert!(!run_env(
            &sc,
            &[term, ("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")],
            &["d2"]
        )
        .1
        .contains('\x1b'));
        // -C overrides -n and NO_COLOR
        assert_eq!(
            run_env(&sc, &[term, ("NO_COLOR", "1")], &["-n", "-C", "d2"]).1,
            dflt
        );
    }

    #[test]
    fn argument_errors_help_and_version() {
        let sc = fixture();
        let (rc, out, err) = run(&sc, &["-z", "d"]);
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(err, format!("tree: Invalid argument -`z'.\n{USAGE_SHORT}"));
        let (rc, _, err) = run(&sc, &["--bogus", "d"]);
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            format!("tree: Invalid argument `--bogus'.\n{USAGE_SHORT}")
        );
        assert_eq!(
            run(&sc, &["-P"]),
            (
                1,
                String::new(),
                "tree: Missing argument to -P option.\n".into()
            )
        );
        let bad_level = "tree: Invalid level, must be greater than 0.\n";
        assert_eq!(run(&sc, &["-L", "0", "d"]).2, bad_level);
        assert_eq!(run(&sc, &["-L", "x", "d"]).2, bad_level);
        // -L takes the NEXT argument, not the rest of the cluster
        assert_eq!(run(&sc, &["-L2", "d"]).2, bad_level);
        assert_eq!(
            run(&sc, &["-L", "0x2", "d"]).1,
            run(&sc, &["-L", "2", "d"]).1
        );
        assert_eq!(
            run(&sc, &["--sort"]),
            (
                1,
                String::new(),
                "tree: Missing argument to --sort\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["--charset="]).2,
            "tree: Missing argument to --charset=\n"
        );
        // a valued long option matches as a prefix
        assert_eq!(run(&sc, &["--sorted", "size", "d2"]).0, 0);
        let (rc, out, _) = run(&sc, &["--help"]);
        assert_eq!((rc, out), (0, format!("{USAGE_SHORT}{USAGE_LONG}")));
        let (rc, out, _) = run(&sc, &["--version"]);
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "tree v2.1.1 \u{a9} 1996 - 2023 by Steve Baker, Thomas Moore, Francesc Rocher, \
             Florian Sesser, Kyosuke Tokoro\n"
        );
        assert!(run_env(&sc, &[("LC_ALL", "C")], &["--version"])
            .1
            .starts_with("tree v2.1.1 (c) 1996"));
        assert_eq!(
            run(&sc, &["--gitignore"]),
            (
                1,
                String::new(),
                "tree: --gitignore: not supported\n".into()
            )
        );
        assert_eq!(run(&sc, &["-H", "x"]).0, 1);
        assert_eq!(run(&sc, &["-R", "-L", "1", "d2"]).0, 1);
        assert_eq!(
            run(&sc, &["-R", "-T", "title", "d2"]),
            (0, format!("{D2}\n2 directories, 1 file\n"), String::new())
        );
        assert_eq!(
            run(&sc, &["--", "-d"]).1,
            "-d  [error opening dir]\n\n0 directories, 0 files\n"
        );
        assert_eq!(
            run(&sc, &["-o", "nosuch/out.txt", "d2"]).2,
            "tree: invalid filename 'nosuch/out.txt'\n"
        );
    }

    #[test]
    fn native_glob_expands_operands() {
        let sc = fixture();
        let (rc, out, _) = run_env(&sc, &[("WINUX_SHELL_GLOB", "native")], &["-L", "1", "d2*"]);
        assert_eq!(
            (rc, out),
            (0, format!("d2\n{LAST}x\n\n2 directories, 0 files\n"))
        );
        let (rc, out, _) = run(&sc, &["d2*"]);
        assert_eq!(
            (rc, out.as_str()),
            (2, "d2*  [error opening dir]\n\n0 directories, 0 files\n")
        );
    }
}
