//! `file` — determine file type (`#1488`, `#1984`).
//!
//! A port of file 5.45. The front end follows `src/file.c`: getopt_long
//! over `bcCde:Ef:F:hiklLm:nNpP:rsSvzZ0` plus the long table of
//! `file_opts.h`, options applied in argv order (`-f` lists are processed
//! the moment they are met, `-v` and `--help` exit on the spot, a bad `-P`
//! exits 1), the six-line usage for every option error, and the output
//! shaping of process(): names padded to the widest operand, `-F`
//! separator, `-N`, `-0`/`-00`, `-b`/`-bb`, `\ooo` escapes unless `-r`,
//! `-` read as `/dev/stdin`. Classification follows libmagic: the
//! filesystem tests of `fsmagic.c` (symlinks per `-L`/`-h`/POSIXLY_CORRECT,
//! `-E`, `-s`), the buffer pipeline of `funcs.c` file_buffer() (encoding,
//! `-z`/`-Z` decompression, tar, JSON, CSV, the magic database, the text
//! analysis of `ascmagic.c`, the default) and its output modes
//! (description, `--mime-type`, `--mime-encoding`, `--extension`,
//! `--apple`).
//!
//! [DIFFERS] The compiled magic database is replaced by a built-in subset
//! of the Magdir rules (`file/magic.rs`): formats outside it fall through
//! to the text tests or `data`, and `-k` can only continue over that
//! subset. `-m`/`MAGIC` only check that the named files exist, `-c`/`-l`
//! report on the built-in table, `-C` writes libmagic's empty compiled
//! database for sources without rules, and `-d` prints the builtin-test
//! trace without the softmagic internals. `-z` inflates gzip and zip
//! members (bzip2/xz/zstd/lz4/compress data is described, not unpacked),
//! ELF images get the header description without readelf's section and
//! note details, and ELF `${x?...}` reads as "no execute bit" (Windows
//! has none).

use std::ffi::OsString;
use std::io::{self, Read};

use winux_core::{tr, CmdResult, Ctx, Io};

use crate::{argopt, fs_win, fsutil, glob};

mod inflate;
mod magic;
mod text;

// magic.h
const MAGIC_DEBUG: u32 = 0x000_0001;
const MAGIC_SYMLINK: u32 = 0x000_0002;
const MAGIC_COMPRESS: u32 = 0x000_0004;
const MAGIC_DEVICES: u32 = 0x000_0008;
const MAGIC_MIME_TYPE: u32 = 0x000_0010;
const MAGIC_CONTINUE: u32 = 0x000_0020;
const MAGIC_CHECK: u32 = 0x000_0040;
const MAGIC_PRESERVE_ATIME: u32 = 0x000_0080;
const MAGIC_RAW: u32 = 0x000_0100;
const MAGIC_ERROR: u32 = 0x000_0200;
const MAGIC_MIME_ENCODING: u32 = 0x000_0400;
const MAGIC_MIME: u32 = MAGIC_MIME_TYPE | MAGIC_MIME_ENCODING;
const MAGIC_APPLE: u32 = 0x000_0800;
const MAGIC_NO_CHECK_COMPRESS: u32 = 0x000_1000;
const MAGIC_NO_CHECK_TAR: u32 = 0x000_2000;
const MAGIC_NO_CHECK_SOFT: u32 = 0x000_4000;
const MAGIC_NO_CHECK_APPTYPE: u32 = 0x000_8000;
const MAGIC_NO_CHECK_ELF: u32 = 0x001_0000;
const MAGIC_NO_CHECK_TEXT: u32 = 0x002_0000;
const MAGIC_NO_CHECK_CDF: u32 = 0x004_0000;
const MAGIC_NO_CHECK_CSV: u32 = 0x008_0000;
const MAGIC_NO_CHECK_TOKENS: u32 = 0x010_0000;
const MAGIC_NO_CHECK_ENCODING: u32 = 0x020_0000;
const MAGIC_NO_CHECK_JSON: u32 = 0x040_0000;
const MAGIC_NO_CHECK_SIMH: u32 = 0x080_0000;
const MAGIC_EXTENSION: u32 = 0x100_0000;
const MAGIC_COMPRESS_TRANSP: u32 = 0x200_0000;
const MAGIC_NODESC: u32 = MAGIC_EXTENSION | MAGIC_MIME | MAGIC_APPLE;

/// file.c nv[]: the `-e` test names (exact match only).
const TESTS: [(&str, u32); 13] = [
    ("apptype", MAGIC_NO_CHECK_APPTYPE),
    ("ascii", MAGIC_NO_CHECK_TEXT),
    ("cdf", MAGIC_NO_CHECK_CDF),
    ("compress", MAGIC_NO_CHECK_COMPRESS),
    ("csv", MAGIC_NO_CHECK_CSV),
    ("elf", MAGIC_NO_CHECK_ELF),
    ("encoding", MAGIC_NO_CHECK_ENCODING),
    ("soft", MAGIC_NO_CHECK_SOFT),
    ("tar", MAGIC_NO_CHECK_TAR),
    ("json", MAGIC_NO_CHECK_JSON),
    ("simh", MAGIC_NO_CHECK_SIMH),
    ("text", MAGIC_NO_CHECK_TEXT),
    ("tokens", MAGIC_NO_CHECK_TOKENS),
];

/// file.c pm[]: the `-P` engine parameters in table order.
const PARAMS: [&str; 9] = [
    "bytes",
    "elf_notes",
    "elf_phnum",
    "elf_shnum",
    "elf_shsize",
    "encoding",
    "indir",
    "name",
    "regex",
];
const FILE_BYTES_MAX: usize = 7 * 1024 * 1024;
const FILE_ENCODING_MAX: usize = 64 * 1024;

/// magic.h MAGIC (the compiled-in default path list).
const DEFAULT_MAGIC: &str = "/etc/magic:/usr/share/misc/magic";

const USAGE: &str = "\
Usage: file [-bcCdEhikLlNnprsSvzZ0] [--apple] [--extension] [--mime-encoding]
            [--mime-type] [-e <testname>] [-F <separator>]  [-f <namefile>]
            [-m <magicfiles>] [-P <parameter=value>] [--exclude-quiet]
            <file> ...
       file -C [-m <magicfiles>]
       file [--help]
";

// long-only option values (file.c OPT_*)
const OPT_HELP: char = '\u{1}';
const OPT_APPLE: char = '\u{2}';
const OPT_EXTENSIONS: char = '\u{3}';
const OPT_MIME_TYPE: char = '\u{4}';
const OPT_MIME_ENCODING: char = '\u{5}';
const OPT_EXCLUDE_QUIET: char = '\u{6}';

/// long_options[] in file_opts.h order: (name, takes an argument, value).
const LONGOPTS: [(&str, bool, char); 30] = [
    ("help", false, OPT_HELP),
    ("version", false, 'v'),
    ("magic-file", true, 'm'),
    ("uncompress", false, 'z'),
    ("uncompress-noreport", false, 'Z'),
    ("brief", false, 'b'),
    ("checking-printout", false, 'c'),
    ("exclude", true, 'e'),
    ("exclude-quiet", true, OPT_EXCLUDE_QUIET),
    ("files-from", true, 'f'),
    ("separator", true, 'F'),
    ("mime", false, 'i'),
    ("apple", false, OPT_APPLE),
    ("extension", false, OPT_EXTENSIONS),
    ("mime-type", false, OPT_MIME_TYPE),
    ("mime-encoding", false, OPT_MIME_ENCODING),
    ("keep-going", false, 'k'),
    ("list", false, 'l'),
    ("dereference", false, 'L'),
    ("no-dereference", false, 'h'),
    ("no-buffer", false, 'n'),
    ("no-pad", false, 'N'),
    ("print0", false, '0'),
    ("preserve-date", false, 'p'),
    ("parameter", true, 'P'),
    ("raw", false, 'r'),
    ("special-files", false, 's'),
    ("no-sandbox", false, 'S'),
    ("compile", false, 'C'),
    ("debug", false, 'd'),
];

/// OPTSTRING "bcCde:Ef:F:hiklLm:nNpP:rsSvzZ0": None = unknown option.
fn short_takes_arg(c: char) -> Option<bool> {
    match c {
        'e' | 'f' | 'F' | 'm' | 'P' => Some(true),
        'b' | 'c' | 'C' | 'd' | 'E' | 'h' | 'i' | 'k' | 'l' | 'L' | 'n' | 'N' | 'p' | 'r' | 's'
        | 'S' | 'v' | 'z' | 'Z' | '0' => Some(false),
        _ => None,
    }
}

/// One getopt_long result, in argv order.
enum Tok {
    Opt(char, Option<String>),
    Operand(String),
    /// getopt's own diagnostic (the option yields '?').
    Bad(String),
}

/// getopt_long(): permuting unless POSIXLY_CORRECT, `--` ends options,
/// unique long-name prefixes accepted.
fn tokenize(ctx: &Ctx, words: &[String], posixly: bool) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut i = 0usize;
    while i < words.len() {
        let arg = &words[i];
        if arg == "--" {
            toks.extend(words[i + 1..].iter().cloned().map(Tok::Operand));
            break;
        }
        if arg.len() < 2 || !arg.starts_with('-') {
            if posixly {
                toks.extend(words[i..].iter().cloned().map(Tok::Operand));
                break;
            }
            toks.push(Tok::Operand(arg.clone()));
            i += 1;
            continue;
        }
        if let Some(body) = arg.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            let cands: Vec<(&str, bool, char)> = match LONGOPTS.iter().find(|o| o.0 == name) {
                Some(o) => vec![*o],
                None => LONGOPTS
                    .iter()
                    .filter(|o| o.0.starts_with(name))
                    .copied()
                    .collect(),
            };
            let (full, takes, val) = match cands.as_slice() {
                [only] => *only,
                [] => {
                    toks.push(Tok::Bad(argopt::unrecognized_option(ctx, arg)));
                    i += 1;
                    continue;
                }
                many => {
                    let list: Vec<String> = many.iter().map(|c| format!("'--{}'", c.0)).collect();
                    toks.push(Tok::Bad(argopt::ambiguous_option(
                        ctx,
                        arg,
                        &list.join(" "),
                    )));
                    i += 1;
                    continue;
                }
            };
            if takes {
                match inline {
                    Some(v) => toks.push(Tok::Opt(val, Some(v))),
                    None if i + 1 < words.len() => {
                        i += 1;
                        toks.push(Tok::Opt(val, Some(words[i].clone())));
                    }
                    None => toks.push(Tok::Bad(argopt::option_requires_argument(
                        ctx,
                        &format!("--{full}"),
                    ))),
                }
            } else if inline.is_some() {
                toks.push(Tok::Bad(argopt::option_no_argument(
                    ctx,
                    &format!("--{full}"),
                )));
            } else {
                toks.push(Tok::Opt(val, None));
            }
            i += 1;
            continue;
        }
        let chars: Vec<char> = arg.chars().skip(1).collect();
        let mut j = 0usize;
        while j < chars.len() {
            let c = chars[j];
            match short_takes_arg(c) {
                None => {
                    toks.push(Tok::Bad(argopt::invalid_option(ctx, &c.to_string())));
                    j += 1;
                }
                Some(false) => {
                    toks.push(Tok::Opt(c, None));
                    j += 1;
                }
                Some(true) => {
                    let rest: String = chars[j + 1..].iter().collect();
                    j = chars.len();
                    if !rest.is_empty() {
                        toks.push(Tok::Opt(c, Some(rest)));
                    } else if i + 1 < words.len() {
                        i += 1;
                        toks.push(Tok::Opt(c, Some(words[i].clone())));
                    } else {
                        toks.push(Tok::Bad(argopt::short_option_requires_argument(
                            ctx,
                            &c.to_string(),
                        )));
                    }
                }
            }
        }
        i += 1;
    }
    toks
}

// ----------------------------------------------------------------------
// the magic set
// ----------------------------------------------------------------------

/// One libmagic `magic_set`: flags, the output buffer and the error state.
struct Magic {
    flags: u32,
    /// ms->o.buf (None until something is printed).
    out: Option<Vec<u8>>,
    /// EVENT_HAD_ERR: the buffer then holds the error text.
    had_err: bool,
    bytes_max: usize,
    encoding_max: usize,
    /// -d trace lines, flushed to stderr after each file.
    trace: Vec<u8>,
}

impl Magic {
    fn new(flags: u32) -> Self {
        Magic {
            flags,
            out: None,
            had_err: false,
            bytes_max: FILE_BYTES_MAX,
            encoding_max: FILE_ENCODING_MAX,
            trace: Vec::new(),
        }
    }

    fn printf(&mut self, s: impl AsRef<[u8]>) {
        self.out
            .get_or_insert_with(Vec::new)
            .extend_from_slice(s.as_ref());
    }

    fn printed_len(&self) -> usize {
        self.out.as_ref().map_or(0, Vec::len)
    }

    /// file_error(): only the first error counts; it joins the buffer.
    fn error(&mut self, msg: &str, reason: Option<&str>) {
        if self.had_err {
            return;
        }
        if self.printed_len() > 0 {
            self.printf(" ");
        }
        self.printf(msg);
        if let Some(r) = reason {
            self.printf(format!(" ({r})"));
        }
        self.had_err = true;
    }

    fn debug(&mut self, what: &str, m: i32) {
        if self.flags & MAGIC_DEBUG != 0 {
            self.trace
                .extend_from_slice(format!("[try {what} {m}]\n").as_bytes());
        }
    }

    /// checkdone(): stop unless -k, which separates further matches.
    fn checkdone(&mut self) -> bool {
        if self.flags & MAGIC_CONTINUE == 0 {
            return true;
        }
        self.printf("\n- ");
        false
    }

    /// file_getbuffer(): `\ooo` for every character iswprint() rejects.
    fn getbuffer(&self) -> Option<Vec<u8>> {
        if self.had_err {
            return None;
        }
        let out = self.out.as_ref()?;
        if self.flags & MAGIC_RAW != 0 {
            return Some(out.clone());
        }
        let mut res = Vec::with_capacity(out.len());
        match std::str::from_utf8(out) {
            Ok(s) => {
                for ch in s.chars() {
                    let mut tmp = [0u8; 4];
                    let bytes = ch.encode_utf8(&mut tmp).as_bytes();
                    if iswprint(ch) {
                        res.extend_from_slice(bytes);
                    } else {
                        for &b in bytes {
                            res.extend_from_slice(octal(b).as_bytes());
                        }
                    }
                }
            }
            Err(_) => {
                for &b in out {
                    if (0x20..0x7f).contains(&b) {
                        res.push(b);
                    } else {
                        res.extend_from_slice(octal(b).as_bytes());
                    }
                }
            }
        }
        Some(res)
    }
}

fn octal(b: u8) -> String {
    format!("\\{}{}{}", (b >> 6) & 3, (b >> 3) & 7, b & 7)
}

/// iswprint() in a UTF-8 locale: everything but the control characters.
fn iswprint(c: char) -> bool {
    !c.is_control()
}

/// wcwidth() approximation: wide East Asian / emoji 2, combining 0.
fn wcwidth(c: char) -> usize {
    let u = c as u32;
    if (0x300..=0x36f).contains(&u) || (0x200b..=0x200f).contains(&u) {
        0
    } else if u >= 0x1100
        && (u <= 0x115f
            || (0x2e80..=0xa4cf).contains(&u)
            || (0xac00..=0xd7a3).contains(&u)
            || (0xf900..=0xfaff).contains(&u)
            || (0xfe30..=0xfe6f).contains(&u)
            || (0xff00..=0xff60).contains(&u)
            || (0xffe0..=0xffe6).contains(&u)
            || (0x1f300..=0x1f64f).contains(&u)
            || (0x1f900..=0x1f9ff).contains(&u)
            || (0x20000..=0x3fffd).contains(&u))
    {
        2
    } else {
        1
    }
}

/// file_mbswidth(): printable characters count their width, the rest 4
/// (they print as `\ooo`).
fn mbswidth(s: &str, raw: bool) -> usize {
    s.chars()
        .map(|c| {
            if raw || iswprint(c) {
                wcwidth(c).max(1)
            } else {
                4
            }
        })
        .sum()
}

/// fname_print(): a non-printable character prints as the octal escape
/// of its low byte.
fn fname_print(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in s.chars() {
        if iswprint(c) {
            let mut tmp = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
        } else {
            let b = (c as u32 & 0xff) as u8;
            out.extend_from_slice(
                format!("\\{}{}{}", (b >> 6) & 7, (b >> 3) & 7, b & 7).as_bytes(),
            );
        }
    }
    out
}

// ----------------------------------------------------------------------
// fsmagic.c
// ----------------------------------------------------------------------

/// What file_fsmagic() decided.
enum Fs {
    /// -1: an error was recorded.
    Error,
    /// 1: the type is in the buffer.
    Done,
    /// 0: read the data (metadata when the stat succeeded).
    Read(Option<fs_win::FileMeta>),
}

/// stat()/lstat() of an operand with GNU's errno reasons.
fn stat_operand(ctx: &Ctx, name: &str, follow: bool) -> Result<fs_win::FileMeta, &'static str> {
    const ENOENT: &str = "No such file or directory";
    if name.is_empty() {
        return Err(ENOENT);
    }
    if name.len() > 1 && (name.ends_with('/') || name.ends_with('\\')) {
        let stripped = name.trim_end_matches(['/', '\\']);
        let stripped = if stripped.is_empty() { "/" } else { stripped };
        return match fs_win::file_meta(ctx, stripped, false) {
            Ok(m) if m.is_dir => Ok(m),
            Ok(_) => Err("Not a directory"),
            Err(code) => Err(fs_win::win32_reason(code)),
        };
    }
    fs_win::file_meta(ctx, name, !follow).map_err(fs_win::win32_reason)
}

/// Linux st_rdev for the device spellings the shell layer synthesizes.
fn device_numbers(name: &str) -> (u32, u32) {
    match name {
        "/dev/null" => (1, 3),
        "/dev/zero" => (1, 5),
        "/dev/full" => (1, 7),
        "/dev/random" => (1, 8),
        "/dev/urandom" => (1, 9),
        "/dev/tty" => (5, 0),
        _ => (0, 0),
    }
}

fn handle_mime(ms: &mut Magic, what: &str) {
    let mime = ms.flags & MAGIC_MIME;
    if mime & MAGIC_MIME_TYPE != 0 {
        ms.printf(format!("inode/{what}"));
        if mime & MAGIC_MIME_ENCODING != 0 {
            ms.printf("; charset=");
        }
    }
    if mime & MAGIC_MIME_ENCODING != 0 {
        ms.printf("binary");
    }
}

fn file_fsmagic(ms: &mut Magic, ctx: &Ctx, name: &str) -> Fs {
    let mime = ms.flags & MAGIC_MIME;
    let silent = ms.flags & (MAGIC_APPLE | MAGIC_EXTENSION) != 0;
    let follow = ms.flags & MAGIC_SYMLINK != 0;
    let meta = match stat_operand(ctx, name, follow) {
        Ok(m) => m,
        Err(reason) => {
            if ms.flags & MAGIC_ERROR != 0 {
                ms.error(&format!("cannot stat `{name}'"), Some(reason));
                return Fs::Error;
            }
            ms.printf(format!("cannot open `{name}' ({reason})"));
            return Fs::Read(None);
        }
    };
    let mut done = true;
    if meta.is_symlink {
        let api = fs_win::api_path(ctx, name);
        match fs_win::read_symlink_target(&api) {
            None => {
                let reason = "Invalid argument";
                if ms.flags & MAGIC_ERROR != 0 {
                    ms.error(&format!("unreadable symlink `{name}'"), Some(reason));
                    return Fs::Error;
                }
                if mime != 0 {
                    handle_mime(ms, "symlink");
                } else if !silent {
                    ms.printf(format!("unreadable symlink `{name}' ({reason})"));
                }
            }
            Some(target) => {
                if let Err(code) = fs_win::file_meta(ctx, name, false) {
                    // bad_link()
                    if mime & MAGIC_MIME_TYPE != 0 {
                        ms.printf("inode/symlink");
                    } else if mime == 0 {
                        let msg = format!("broken symbolic link to {target}");
                        if ms.flags & MAGIC_ERROR != 0 {
                            ms.error(&msg, Some(fs_win::win32_reason(code)));
                            return Fs::Error;
                        }
                        ms.printf(msg);
                    }
                    return Fs::Done;
                }
                if mime != 0 {
                    handle_mime(ms, "symlink");
                } else if !silent {
                    ms.printf(format!("symbolic link to {target}"));
                }
            }
        }
    } else if meta.is_dir {
        if mime != 0 {
            handle_mime(ms, "directory");
        } else if !silent {
            ms.printf("directory");
        }
    } else if meta.character_device {
        if ms.flags & MAGIC_DEVICES != 0 {
            done = false;
        } else if mime != 0 {
            handle_mime(ms, "chardevice");
        } else if !silent {
            let (major, minor) = device_numbers(name);
            ms.printf(format!("character special ({major}/{minor})"));
        }
    } else if fs_win::is_winux_fifo_path(&fsutil::resolve(ctx, name).to_string_lossy()) {
        if ms.flags & MAGIC_DEVICES == 0 {
            if mime != 0 {
                handle_mime(ms, "fifo");
            } else if !silent {
                ms.printf("fifo (named pipe)");
            }
        }
    } else if ms.flags & MAGIC_DEVICES == 0 && meta.size == 0 {
        if mime != 0 {
            handle_mime(ms, "x-empty");
        } else if !silent {
            ms.printf("empty");
        }
    } else {
        done = false;
    }
    if done && !silent {
        Fs::Done
    } else {
        Fs::Read(Some(meta))
    }
}

/// unreadable_info(): what is known about a file that stats but will not
/// open.
fn unreadable_info(ms: &mut Magic, meta: &fs_win::FileMeta) {
    if !meta.read_only {
        ms.printf("writable, ");
    }
    if !meta.is_dir && !meta.character_device {
        ms.printf("regular file, ");
    }
    ms.printf("no read permission");
}

// ----------------------------------------------------------------------
// funcs.c file_buffer() and its builtin tests
// ----------------------------------------------------------------------

/// file_default(): what the output modes print when nothing matched.
fn file_default(ms: &mut Magic, nb: usize) -> bool {
    if ms.flags & MAGIC_MIME != 0 {
        if ms.flags & MAGIC_MIME_TYPE != 0 {
            ms.printf(if nb != 0 {
                "application/octet-stream"
            } else {
                "application/x-empty"
            });
        }
        return true;
    }
    if ms.flags & MAGIC_APPLE != 0 {
        ms.printf("UNKNUNKN");
        return true;
    }
    if ms.flags & MAGIC_EXTENSION != 0 {
        ms.printf("???");
        return true;
    }
    false
}

/// file_softmagic(): one pass over the built-in database, printing what
/// the matched entry carries for the active output mode.
fn file_softmagic(
    ms: &mut Magic,
    buf: &[u8],
    tail: Option<&[u8]>,
    text_pass: bool,
    looks_text: bool,
) -> i32 {
    let probe = magic::Probe {
        buf,
        tail,
        looks_text,
        raw: ms.flags & MAGIC_RAW != 0,
    };
    if text_pass && ms.flags & (MAGIC_CONTINUE | MAGIC_NODESC) == MAGIC_CONTINUE {
        // -k: every matching entry prints, separated by "\n- "
        let mut printed = false;
        for h in magic::text_all(buf) {
            if h.desc.is_empty() {
                continue;
            }
            if printed {
                ms.printf("\n- ");
            }
            ms.printf(&h.desc);
            printed = true;
        }
        return i32::from(printed);
    }
    let mut hit = if text_pass {
        magic::text(buf)
    } else {
        magic::binary(&probe)
    };
    if hit.is_none() && !text_pass {
        // the archive tar rules: reached when is_tar() stood aside
        let kind = text::tar_kind(buf);
        let skipped = ms.flags & (MAGIC_APPLE | MAGIC_EXTENSION | MAGIC_NO_CHECK_TAR) != 0;
        if skipped && (1..=3).contains(&kind) {
            hit = Some(magic::tar_annotation(kind));
        }
    }
    let Some(h) = hit else {
        return 0;
    };
    if ms.flags & MAGIC_APPLE != 0 {
        if let Some(a) = h.apple {
            ms.printf(a);
            return 1;
        }
    }
    if ms.flags & MAGIC_EXTENSION != 0 {
        if let Some(e) = h.ext {
            ms.printf(e);
            return 1;
        }
    }
    if ms.flags & MAGIC_MIME_TYPE != 0 {
        if let Some(m) = h.mime {
            ms.printf(m);
            return 1;
        }
    }
    if ms.flags & MAGIC_NODESC != 0 || h.desc.is_empty() {
        return 0;
    }
    ms.printf(&h.desc);
    1
}

fn file_is_tar(ms: &mut Magic, buf: &[u8]) -> i32 {
    if ms.flags & (MAGIC_APPLE | MAGIC_EXTENSION) != 0 {
        return 0;
    }
    let tar = text::tar_kind(buf);
    if !(1..=3).contains(&tar) {
        return 0;
    }
    let mime = ms.flags & MAGIC_MIME;
    if mime == MAGIC_MIME_ENCODING {
        return 1;
    }
    const TARTYPE: [&str; 3] = [
        "tar archive",
        "POSIX tar archive",
        "POSIX tar archive (GNU)",
    ];
    ms.printf(if mime != 0 {
        "application/x-tar"
    } else {
        TARTYPE[(tar - 1) as usize]
    });
    1
}

fn file_is_json(ms: &mut Magic, buf: &[u8]) -> i32 {
    if ms.flags & (MAGIC_APPLE | MAGIC_EXTENSION) != 0 {
        return 0;
    }
    let jt = text::json_kind(buf);
    if jt == 0 {
        return 0;
    }
    let mime = ms.flags & MAGIC_MIME;
    if mime == MAGIC_MIME_ENCODING {
        return 1;
    }
    if mime != 0 {
        ms.printf(if jt == 1 {
            "application/json"
        } else {
            "application/x-ndjson"
        });
        return 1;
    }
    ms.printf(if jt == 1 {
        "JSON text data"
    } else {
        "New Line Delimited JSON text data"
    });
    1
}

fn file_is_csv(ms: &mut Magic, buf: &[u8], looks_text: bool, code: &str) -> i32 {
    if !looks_text || ms.flags & (MAGIC_APPLE | MAGIC_EXTENSION) != 0 {
        return 0;
    }
    if !text::looks_csv(buf) {
        return 0;
    }
    let mime = ms.flags & MAGIC_MIME;
    if mime == MAGIC_MIME_ENCODING {
        return 1;
    }
    if mime != 0 {
        ms.printf("text/csv");
        return 1;
    }
    ms.printf(format!("CSV {code} text"));
    1
}

/// file_ascmagic() + file_ascmagic_with_encoding().
fn file_ascmagic(ms: &mut Magic, buf: &[u8], looks_text: bool) -> i32 {
    let mut n = text::trim_nuls(buf);
    if n & 1 == 1 && buf.len() & 1 == 0 {
        n += 1;
    }
    let bb = &buf[..n];
    let enc = text::file_encoding(bb, ms.encoding_max);
    if !enc.looks_text {
        return 0;
    }
    let mime = ms.flags & MAGIC_MIME;
    let silent = ms.flags & (MAGIC_APPLE | MAGIC_EXTENSION) != 0;
    if text::trim_nuls(bb) <= 1 {
        return 0;
    }
    let mut need_separator = false;
    if !enc.ubuf.is_empty() && ms.flags & MAGIC_NO_CHECK_SOFT == 0 {
        let Some(utf8) = text::encode_utf8(&enc.ubuf) else {
            return 0;
        };
        let rv = file_softmagic(ms, &utf8, None, true, looks_text);
        if rv != 0 {
            need_separator = true;
        }
        if silent {
            return if rv == 0 { 0 } else { 1 };
        }
    }
    if silent {
        return 0;
    }
    if enc.kind == "binary" {
        return 0;
    }
    let len = ms.printed_len();
    if mime != 0 {
        if mime & MAGIC_MIME_TYPE != 0 {
            if len > 0 {
                if ms.flags & MAGIC_CONTINUE == 0 {
                    return 1;
                }
                if need_separator {
                    ms.printf("\n- ");
                }
            }
            ms.printf("text/plain");
        }
        return 1;
    }
    let mut executable = false;
    if len > 0 {
        let out = ms.out.get_or_insert_with(Vec::new);
        if out.ends_with(b" text") {
            let keep = out.len() - 5;
            out.truncate(keep);
            out.extend_from_slice(b", ");
        } else if out.ends_with(b" text executable") {
            let keep = out.len() - 16;
            out.truncate(keep);
            out.extend_from_slice(b", ");
            executable = true;
        } else {
            out.extend_from_slice(b", ");
        }
    }
    ms.printf(enc.code);
    ms.printf(" ");
    ms.printf(enc.kind);
    if executable {
        ms.printf(" executable");
    }
    ms.printf(text::text_details(&enc.ubuf));
    1
}

/// file_zmagic(): gzip members (zlib) and zip archives (`gzip -cdq`).
fn file_zmagic(ms: &mut Magic, buf: &[u8]) -> i32 {
    if ms.flags & MAGIC_COMPRESS == 0 {
        return 0;
    }
    let (method, result) = if buf.len() >= 2 && buf.starts_with(b"\x1f\x8b") {
        ("zlib", inflate::gunzip(buf, ms.bytes_max))
    } else if buf.len() >= 4 && buf.starts_with(b"PK\x03\x04") {
        match inflate::unzip_first(buf, ms.bytes_max) {
            Some(Ok(data)) => ("gzip", Ok(data)),
            _ => return 0,
        }
    } else {
        return 0;
    };
    let mime = ms.flags & MAGIC_MIME;
    ms.flags &= !MAGIC_COMPRESS;
    match result {
        Ok(data) => file_buffer(ms, &data, None, false),
        Err(msg) => {
            if mime == 0 {
                ms.printf(format!("ERROR:[{method}: {msg}]"));
            } else {
                let slug: String = msg
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
                ms.printf(format!("application/x-decompression-error-{method}-{slug}"));
            }
        }
    }
    if ms.flags & MAGIC_COMPRESS_TRANSP == 0 && (mime == MAGIC_MIME || mime == 0) {
        ms.printf(if mime != 0 {
            " compressed-encoding="
        } else {
            " ("
        });
        // file_push_buffer()/file_pop_buffer() around the outer type
        let saved = ms.out.take();
        file_buffer(ms, buf, None, false);
        let inner = ms.out.take();
        ms.out = saved;
        if let Some(inner) = inner {
            ms.printf(inner);
        }
        if mime == 0 {
            ms.printf(")");
        }
    }
    ms.flags |= MAGIC_COMPRESS;
    1
}

/// file_buffer(): the test pipeline over one buffer. `tail` is the end of
/// a regular file (negative offsets); None for pipes and inflated data.
fn file_buffer(ms: &mut Magic, buf: &[u8], tail: Option<&[u8]>, has_fd: bool) {
    let nb = buf.len();
    let mut m = 0i32;
    let mut looks_text = false;
    let mut code = "unknown";
    let mut code_mime = "binary";
    let def = match nb {
        0 => "empty",
        1 => "very short file (no magic)",
        _ => "data",
    };
    'done: {
        if nb <= 1 {
            break 'done;
        }
        if ms.flags & MAGIC_NO_CHECK_ENCODING == 0 {
            let enc = text::file_encoding(buf, ms.encoding_max);
            looks_text = enc.looks_text;
            code = enc.code;
            code_mime = enc.code_mime;
        }
        if ms.flags & MAGIC_NO_CHECK_COMPRESS == 0 {
            m = file_zmagic(ms, buf);
            ms.debug("zmagic", m);
            if m != 0 {
                // done_encoding: the nested calls appended the charsets
                return;
            }
        }
        if ms.flags & MAGIC_NO_CHECK_TAR == 0 {
            m = file_is_tar(ms, buf);
            ms.debug("tar", m);
            if m != 0 && ms.checkdone() {
                break 'done;
            }
        }
        if ms.flags & MAGIC_NO_CHECK_JSON == 0 {
            m = file_is_json(ms, buf);
            ms.debug("json", m);
            if m != 0 && ms.checkdone() {
                break 'done;
            }
        }
        if ms.flags & MAGIC_NO_CHECK_CSV == 0 {
            m = file_is_csv(ms, buf, looks_text, code);
            ms.debug("csv", m);
            if m != 0 && ms.checkdone() {
                break 'done;
            }
        }
        if ms.flags & MAGIC_NO_CHECK_SIMH == 0 {
            ms.debug("simh", 0);
            m = 0;
        }
        if ms.flags & MAGIC_NO_CHECK_CDF == 0 {
            ms.debug("cdf", 0);
            m = 0;
        }
        if ms.flags & MAGIC_NO_CHECK_ELF == 0 && nb > 5 && has_fd {
            ms.debug("elf", m);
        }
        if ms.flags & MAGIC_NO_CHECK_SOFT == 0 {
            m = file_softmagic(ms, buf, tail, false, looks_text);
            ms.debug("softmagic", m);
            if m != 0 && ms.checkdone() {
                break 'done;
            }
        }
        if ms.flags & MAGIC_NO_CHECK_TEXT == 0 {
            m = file_ascmagic(ms, buf, looks_text);
            ms.debug("ascmagic", m);
            if m != 0 {
                break 'done;
            }
        }
    }
    if m == 0 && !file_default(ms, nb) {
        ms.printf(def);
    }
    // trim_separator()
    if let Some(out) = ms.out.as_mut() {
        if out.len() > 3 && out.ends_with(b"\n- ") {
            let keep = out.len() - 3;
            out.truncate(keep);
        }
    }
    if ms.flags & MAGIC_MIME_ENCODING != 0 {
        if ms.flags & MAGIC_MIME_TYPE != 0 {
            ms.printf("; charset=");
        }
        ms.printf(code_mime);
    }
}

// ----------------------------------------------------------------------
// magic.c file_or_fd()
// ----------------------------------------------------------------------

/// The end of a link chain (native and WSL LX links) as an API path:
/// open(2) follows links, but Win32 cannot traverse an LX reparse point.
fn follow_links(ctx: &Ctx, name: &str) -> String {
    let mut cur = fs_win::api_path(ctx, name);
    for _ in 0..fs_win::MAX_SYMLINK_FOLLOW {
        let Some(target) = fs_win::read_symlink_target(&cur) else {
            break;
        };
        cur = fs_win::resolve_symlink_target(ctx, &cur, &target);
    }
    cur
}

/// open(2) of an operand, following links the plain open cannot.
fn open_followed(ctx: &Ctx, name: &str) -> io::Result<Box<dyn Read>> {
    match fsutil::open_read_operand(ctx, name) {
        Ok(r) => Ok(r),
        Err(e) => {
            let target = follow_links(ctx, name);
            if target == fs_win::api_path(ctx, name) {
                return Err(e);
            }
            std::fs::File::open(&target).map(|f| Box::new(f) as Box<dyn Read>)
        }
    }
}

/// The last four bytes of a regular file larger than the buffer.
fn read_tail(ctx: &Ctx, name: &str) -> Option<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(follow_links(ctx, name)).ok()?;
    f.seek(SeekFrom::End(-4)).ok()?;
    let mut t = vec![0u8; 4];
    f.read_exact(&mut t).ok()?;
    Some(t)
}

/// magic_file(): None when the type is NULL (an error, or nothing at all
/// was printed).
fn magic_file(ms: &mut Magic, io: &mut Io, ctx: &Ctx, name: Option<&str>) -> Option<Vec<u8>> {
    ms.out = None;
    ms.had_err = false;
    let Some(name) = name else {
        let mut buf = Vec::new();
        if let Err(e) = (&mut *io.stdin)
            .take(ms.bytes_max as u64)
            .read_to_end(&mut buf)
        {
            ms.error("cannot read `/dev/stdin'", Some(fsutil::reason(&e)));
            return None;
        }
        file_buffer(ms, &buf, None, true);
        return ms.getbuffer();
    };
    let meta = match file_fsmagic(ms, ctx, name) {
        Fs::Error => return None,
        Fs::Done => return ms.getbuffer(),
        Fs::Read(None) => return ms.getbuffer(),
        Fs::Read(Some(m)) => m,
    };
    // the open follows a link fsmagic left unresolved (silent modes)
    let meta = if meta.is_symlink {
        match fs_win::file_meta(ctx, name, false) {
            Ok(m) => m,
            Err(_) => return ms.getbuffer(),
        }
    } else {
        meta
    };
    if meta.is_dir {
        ms.error(&format!("cannot read `{name}'"), Some("Is a directory"));
        return None;
    }
    let mut reader = match open_followed(ctx, name) {
        Ok(r) => r,
        Err(_) => {
            unreadable_info(ms, &meta);
            return ms.getbuffer();
        }
    };
    let mut buf = Vec::new();
    if let Err(e) = reader
        .by_ref()
        .take(ms.bytes_max as u64)
        .read_to_end(&mut buf)
    {
        ms.error(&format!("cannot read `{name}'"), Some(fsutil::reason(&e)));
        return None;
    }
    drop(reader);
    let regular = !meta.character_device
        && !fs_win::is_winux_fifo_path(&fsutil::resolve(ctx, name).to_string_lossy());
    let tail: Option<Vec<u8>> = if !regular || meta.size < 4 {
        None
    } else if buf.len() as u64 >= meta.size {
        Some(buf[buf.len() - 4..].to_vec())
    } else {
        read_tail(ctx, name)
    };
    file_buffer(ms, &buf, tail.as_deref(), true);
    if ms.flags & MAGIC_PRESERVE_ATIME != 0 {
        let _ = fs_win::set_file_times(ctx, name, None, Some(meta.atime), None, false, false);
    }
    ms.getbuffer()
}

// ----------------------------------------------------------------------
// file.c
// ----------------------------------------------------------------------

/// The global output switches of file.c.
struct Front {
    bflag: u32,
    nopad: bool,
    nobuffer: bool,
    nulsep: u32,
    separator: String,
}

/// process(): one name, padded to `wid`, then its type.
fn process(
    front: &Front,
    ms: &mut Magic,
    io: &mut Io,
    ctx: &Ctx,
    name: &str,
    wid: usize,
) -> io::Result<u32> {
    let term = if front.nulsep > 1 { 0u8 } else { b'\n' };
    let std_in = name == "-";
    let raw = ms.flags & MAGIC_RAW != 0;
    let mut line: Vec<u8> = Vec::new();
    if wid > 0 && front.bflag == 0 {
        let pname = if std_in { "/dev/stdin" } else { name };
        if raw {
            line.extend_from_slice(pname.as_bytes());
        } else {
            line.extend_from_slice(&fname_print(pname));
        }
        if front.nulsep > 0 {
            line.push(0);
        }
        if front.nulsep < 2 {
            line.extend_from_slice(front.separator.as_bytes());
            let pad = if front.nopad {
                0
            } else {
                wid.saturating_sub(mbswidth(name, raw))
            };
            line.resize(line.len() + pad, b' ');
            line.push(b' ');
        }
    }
    let ty = magic_file(ms, io, ctx, if std_in { None } else { Some(name) });
    match &ty {
        Some(t) => line.extend_from_slice(t),
        None => {
            line.extend_from_slice(b"ERROR: ");
            match (&ms.out, ms.had_err) {
                (Some(text), true) => line.extend_from_slice(text),
                _ => line.extend_from_slice(b"(null)"),
            }
        }
    }
    line.push(term);
    io.stdout.write_all(&line)?;
    if !ms.trace.is_empty() {
        io.stderr.write_all(&ms.trace)?;
        ms.trace.clear();
    }
    if front.nobuffer {
        io.stdout.flush()?;
    }
    Ok(u32::from(ty.is_none()))
}

/// unwrap(): classify every line of a name list (`-` = standard input).
fn unwrap(front: &Front, ms: &mut Magic, io: &mut Io, ctx: &Ctx, list: &str) -> io::Result<u32> {
    let data = if list == "-" {
        let mut d = Vec::new();
        io.stdin.read_to_end(&mut d)?;
        d
    } else {
        match fsutil::read_operand_all(ctx, list) {
            Ok(d) => d,
            Err(e) => {
                let msg = tr!(
                    ctx,
                    "command.file.error.cannot_open_list",
                    "Cannot open `{name}' ({reason})",
                    name = list,
                    reason = fsutil::gnu_open_reason(ctx, list, &e, false)
                );
                writeln!(io.stderr, "file: {msg}")?;
                return Ok(1);
            }
        }
    };
    let raw = ms.flags & MAGIC_RAW != 0;
    let mut names: Vec<String> = Vec::new();
    let mut e = 0u32;
    let mut wid = 0usize;
    for chunk in data.split_inclusive(|&c| c == b'\n') {
        let line = chunk.strip_suffix(b"\n").unwrap_or(chunk);
        // getline() keeps NULs but the C string stops at the first one
        let line = &line[..line.iter().position(|&c| c == 0).unwrap_or(line.len())];
        let name = String::from_utf8_lossy(line).into_owned();
        let cwid = mbswidth(&name, raw);
        if front.nobuffer {
            e |= process(front, ms, io, ctx, &name, cwid)?;
            continue;
        }
        wid = wid.max(cwid);
        names.push(name);
    }
    for name in &names {
        e |= process(front, ms, io, ctx, name, wid)?;
    }
    Ok(e)
}

/// The colon-separated magic list (a drive letter's colon stays put).
fn split_magic_list(list: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = list.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let drive = c == ':'
            && cur.len() == 1
            && cur.chars().all(|d| d.is_ascii_alphabetic())
            && matches!(chars.get(i + 1), Some('/') | Some('\\'));
        if c == ':' && !drive {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    parts
}

/// magic_getpath(): -m, else $MAGIC, else the default (the built-in
/// database stands in for it).
fn magic_path(ctx: &Ctx, magicfile: &Option<String>) -> Option<String> {
    if let Some(m) = magicfile {
        return Some(m.clone());
    }
    ctx.env
        .get("MAGIC")
        .map(|v| v.to_string_lossy().into_owned())
}

/// The existing files of a user magic list; Err when none can be found.
fn user_magic_files(ctx: &Ctx, list: &str) -> Result<Vec<String>, ()> {
    let found: Vec<String> = split_magic_list(list)
        .into_iter()
        .filter(|p| !p.is_empty() && std::fs::metadata(fsutil::resolve(ctx, p)).is_ok())
        .collect();
    if found.is_empty() {
        Err(())
    } else {
        Ok(found)
    }
}

fn no_magic_files(ctx: &Ctx, io: &mut Io) -> io::Result<()> {
    let msg = tr!(
        ctx,
        "command.file.error.no_magic_files",
        "could not find any valid magic files! ({reason})",
        reason = "No such file or directory"
    );
    writeln!(io.stderr, "file: {msg}")
}

/// load(): a magic set for the current flags, or the could-not-find error.
fn load(
    ctx: &Ctx,
    io: &mut Io,
    magicfile: &Option<String>,
    flags: u32,
) -> io::Result<Option<Magic>> {
    if let Some(list) = magic_path(ctx, magicfile) {
        if user_magic_files(ctx, &list).is_err() {
            no_magic_files(ctx, io)?;
            return Ok(None);
        }
    }
    Ok(Some(Magic::new(flags)))
}

fn usage(ctx: &Ctx, io: &mut Io) -> io::Result<u32> {
    write!(
        io.stderr,
        "{}",
        winux_core::i18n::text(ctx, "command.file.usage", USAGE)
    )?;
    Ok(1)
}

/// Recognize the little-endian file 5.45 compiled layout emitted by -C.
/// Only text sources need the parser's column headings.
fn is_compiled_magic(ctx: &Ctx, src: &str) -> bool {
    let path = fsutil::resolve(ctx, src);
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.len() < 376 || meta.len() % 376 != 0 {
        return false;
    }
    let mut header = [0u8; 16];
    if std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .is_err()
    {
        return false;
    }
    let count = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap()) as u64;
    count(0) == 0xF11E_041C && count(4) == 18 && meta.len() == (1 + count(8) + count(12)) * 376
}

/// Whether a magic source holds any rule (comments and blanks do not).
fn has_magic_rules(ctx: &Ctx, path: &str) -> bool {
    std::fs::read(fsutil::resolve(ctx, path))
        .map(|d| {
            d.split(|&c| c == b'\n').any(|l| {
                let t = l.trim_ascii();
                !t.is_empty() && t[0] != b'#'
            })
        })
        .unwrap_or(false)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Load,
    Check,
    Compile,
    List,
}

/// -c / -C / -l against the built-in database.
fn run_action(
    ctx: &Ctx,
    io: &mut Io,
    action: Action,
    magicfile: &Option<String>,
) -> io::Result<u32> {
    let sources: Vec<String> = match magic_path(ctx, magicfile) {
        None => vec!["magic".to_string()],
        Some(list) => match user_magic_files(ctx, &list) {
            Ok(files) => files,
            Err(()) => {
                no_magic_files(ctx, io)?;
                return Ok(1);
            }
        },
    };
    match action {
        Action::Check => {
            let explicit = magic_path(ctx, magicfile).is_some();
            for src in &sources {
                if explicit && is_compiled_magic(ctx, src) {
                    continue;
                }
                writeln!(io.stderr, "cont\toffset\ttype\topcode\tmask\tvalue\tdesc")?;
            }
            Ok(0)
        }
        Action::Compile => {
            let user = magic_path(ctx, magicfile).is_some();
            for src in &sources {
                if user && has_magic_rules(ctx, src) {
                    let msg = tr!(
                        ctx,
                        "command.file.error.compile_unsupported",
                        "cannot compile `{name}': magic source files are not supported, the database is built in",
                        name = src
                    );
                    writeln!(io.stderr, "file: {msg}")?;
                    return Ok(1);
                }
                // mkdbname(): the basename plus ".mgc", in the cwd
                let base = src.rsplit(['/', '\\']).next().unwrap_or(src);
                let out = if base.ends_with(".mgc") {
                    base.to_string()
                } else {
                    format!("{base}.mgc")
                };
                // apprentice_compile(): MAGICNO, VERSIONNO 18, two empty
                // sets, padded to sizeof(struct magic)
                let mut hdr = vec![0u8; 376];
                hdr[..4].copy_from_slice(&0xF11E_041Cu32.to_le_bytes());
                hdr[4..8].copy_from_slice(&18u32.to_le_bytes());
                if let Err(e) = std::fs::write(fsutil::resolve(ctx, &out), &hdr) {
                    let msg = tr!(
                        ctx,
                        "command.file.error.cannot_open_output",
                        "cannot open `{name}' ({reason})",
                        name = out,
                        reason = fsutil::reason(&e)
                    );
                    writeln!(io.stderr, "file: {msg}")?;
                    return Ok(1);
                }
            }
            Ok(0)
        }
        Action::List => {
            let builtin = magic_path(ctx, magicfile).is_none();
            for set in 0..2 {
                writeln!(io.stdout, "Set {set}:\nBinary patterns:")?;
                if builtin && set == 0 {
                    for (i, (_, desc, mime)) in
                        magic::LISTING.iter().enumerate().filter(|(_, e)| e.0)
                    {
                        writeln!(io.stdout, "Strength = 100@{}: {desc} [{mime}]", i + 1)?;
                    }
                }
                writeln!(io.stdout, "Text patterns:")?;
                if builtin && set == 0 {
                    for (i, (_, desc, mime)) in
                        magic::LISTING.iter().enumerate().filter(|(_, e)| !e.0)
                    {
                        writeln!(io.stdout, "Strength =  50@{}: {desc} [{mime}]", i + 1)?;
                    }
                }
            }
            Ok(0)
        }
        Action::Load => Ok(0),
    }
}

/// setparam(): `name=value`, the name a prefix of a pm[] entry.
fn setparam(params: &mut [Option<usize>; 9], p: &str) -> bool {
    let Some((name, value)) = p.split_once('=') else {
        return false;
    };
    let Some(i) = PARAMS.iter().position(|full| full.starts_with(name)) else {
        return false;
    };
    params[i] = Some(atoi(value));
    true
}

/// atoi(): leading blanks, a sign, digits; the int widens to size_t.
fn atoi(s: &str) -> usize {
    let s = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut v: i64 = 0;
    for c in digits.bytes().take_while(u8::is_ascii_digit) {
        v = v.saturating_mul(10).saturating_add((c - b'0') as i64);
    }
    let v = if neg { -v } else { v } as i32;
    v as isize as usize
}

fn applyparam(ms: &mut Magic, params: &[Option<usize>; 9]) {
    if let Some(v) = params[0] {
        ms.bytes_max = v;
    }
    if let Some(v) = params[5] {
        ms.encoding_max = v;
    }
}

pub fn file_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let posixly = ctx.env.get("POSIXLY_CORRECT").is_some();
    let mut flags: u32 = if posixly { MAGIC_SYMLINK } else { 0 };
    let mut front = Front {
        bflag: 0,
        nopad: false,
        nobuffer: false,
        nulsep: 0,
        separator: ":".to_string(),
    };
    let mut action = Action::Load;
    let mut didsomefiles = 0u32;
    let mut errflg = 0u32;
    let mut e = 0u32;
    let mut ms: Option<Magic> = None;
    let mut magicfile: Option<String> = None;
    let mut params: [Option<usize>; 9] = [None; 9];
    let mut operands: Vec<String> = Vec::new();

    for tok in tokenize(ctx, &words, posixly) {
        let (c, optarg) = match tok {
            Tok::Operand(s) => {
                operands.push(s);
                continue;
            }
            Tok::Bad(msg) => {
                writeln!(io.stderr, "file: {msg}")?;
                errflg += 1;
                continue;
            }
            Tok::Opt(c, a) => (c, a.unwrap_or_default()),
        };
        match c {
            OPT_HELP => {
                // help(): file_opts.h rendered by docprint(); defprint()
                // appends " (default)" to -L or -h per POSIXLY_CORRECT
                let marker = tr!(ctx, "command.file.default_marker", " (default)");
                let (l, h) = if posixly {
                    (marker, String::new())
                } else {
                    (String::new(), marker)
                };
                let help = tr!(
                    ctx,
                    "command.file.help",
                    "Usage: file [OPTION...] [FILE...]
Determine type of FILEs.

      --help                 display this help and exit
  -v, --version              output version information and exit
  -m, --magic-file LIST      use LIST as a colon-separated list of magic
                               number files
  -z, --uncompress           try to look inside compressed files
  -Z, --uncompress-noreport  only print the contents of compressed files
  -b, --brief                do not prepend filenames to output lines
  -c, --checking-printout    print the parsed form of the magic file, use in
                               conjunction with -m to debug a new magic file
                               before installing it
  -e, --exclude TEST         exclude TEST from the list of test to be
                               performed for file. Valid tests are:
                               apptype, ascii, cdf, compress, csv, elf,
                               encoding, soft, tar, json, simh,
                               text, tokens
      --exclude-quiet TEST   like exclude, but ignore unknown tests
  -f, --files-from FILE      read the filenames to be examined from FILE
  -F, --separator STRING     use string as separator instead of `:'
  -i, --mime                 output MIME type strings (--mime-type and
                               --mime-encoding)
      --apple                output the Apple CREATOR/TYPE
      --extension            output a slash-separated list of extensions
      --mime-type            output the MIME type
      --mime-encoding        output the MIME encoding
  -k, --keep-going           don't stop at the first match
  -l, --list                 list magic strength
  -L, --dereference          follow symlinks (default if POSIXLY_CORRECT is set){deref_default}
  -h, --no-dereference       don't follow symlinks (default if POSIXLY_CORRECT is not set){noderef_default}
  -n, --no-buffer            do not buffer output
  -N, --no-pad               do not pad output
  -0, --print0               terminate filenames with ASCII NUL
  -p, --preserve-date        preserve access times on files
  -P, --parameter            set file engine parameter limits
                                   bytes 7340032 max bytes to look inside file
                               elf_notes     256 max ELF notes processed
                               elf_phnum    2048 max ELF prog sections processed
                               elf_shnum   32768 max ELF sections processed
                               elf_shsize 134217728 max ELF section size
                                encoding   65536 max bytes to scan for encoding
                                   indir      50 recursion limit for indirection
                                    name      50 use limit for name/use magic
                                   regex    8192 length limit for REGEX searches
  -r, --raw                  don't translate unprintable chars to \\ooo
  -s, --special-files        treat special (block/char devices) files as
                             ordinary ones
  -S, --no-sandbox           disable system call sandboxing
  -C, --compile              compile file specified by -m
  -d, --debug                print debugging messages

Report bugs to https://bugs.astron.com/
",
                    deref_default = l,
                    noderef_default = h
                );
                write!(io.stdout, "{help}")?;
                return Ok(0);
            }
            OPT_APPLE => flags |= MAGIC_APPLE,
            OPT_EXTENSIONS => flags |= MAGIC_EXTENSION,
            OPT_MIME_TYPE => flags |= MAGIC_MIME_TYPE,
            OPT_MIME_ENCODING => flags |= MAGIC_MIME_ENCODING,
            '0' => front.nulsep += 1,
            'b' => front.bflag += 1,
            'c' => action = Action::Check,
            'C' => action = Action::Compile,
            'd' => flags |= MAGIC_DEBUG | MAGIC_CHECK,
            'E' => flags |= MAGIC_ERROR,
            'e' | OPT_EXCLUDE_QUIET => match TESTS.iter().find(|(n, _)| *n == optarg) {
                Some((_, bit)) => flags |= bit,
                None => {
                    if c != OPT_EXCLUDE_QUIET {
                        errflg += 1;
                    }
                }
            },
            'f' => {
                if action != Action::Load {
                    return Ok(usage(ctx, io)?);
                }
                if ms.is_none() {
                    match load(ctx, io, &magicfile, flags)? {
                        Some(m) => ms = Some(m),
                        None => return Ok(1),
                    }
                }
                let m = ms.as_mut().expect("magic set loaded");
                applyparam(m, &params);
                e |= unwrap(&front, m, io, ctx, &optarg)?;
                didsomefiles += 1;
            }
            'F' => front.separator = optarg,
            'i' => flags |= MAGIC_MIME,
            'k' => flags |= MAGIC_CONTINUE,
            'l' => action = Action::List,
            'm' => magicfile = Some(optarg),
            'n' => front.nobuffer = true,
            'N' => front.nopad = true,
            'p' => flags |= MAGIC_PRESERVE_ATIME,
            'P' => {
                if !setparam(&mut params, &optarg) {
                    let msg = tr!(
                        ctx,
                        "command.file.error.unknown_param",
                        "Unknown param {param}",
                        param = optarg
                    );
                    writeln!(io.stderr, "file: {msg}")?;
                    return Ok(1);
                }
            }
            'r' => flags |= MAGIC_RAW,
            's' => flags |= MAGIC_DEVICES,
            'S' => {}
            'v' => {
                let path = magic_path(ctx, &magicfile).unwrap_or_else(|| DEFAULT_MAGIC.to_string());
                write!(io.stdout, "file-5.45\nmagic file from {path}\n")?;
                return Ok(0);
            }
            'z' => flags |= MAGIC_COMPRESS,
            'Z' => flags |= MAGIC_COMPRESS | MAGIC_COMPRESS_TRANSP,
            'L' => flags |= MAGIC_SYMLINK,
            'h' => flags &= !MAGIC_SYMLINK,
            _ => errflg += 1,
        }
    }
    if errflg > 0 {
        return Ok(usage(ctx, io)?);
    }
    if e != 0 {
        return Ok(e);
    }
    if action != Action::Load {
        return Ok(run_action(ctx, io, action, &magicfile)?);
    }
    if ms.is_none() {
        match load(ctx, io, &magicfile, flags)? {
            Some(m) => ms = Some(m),
            None => return Ok(1),
        }
    }
    let ms = ms.as_mut().expect("magic set loaded");
    applyparam(ms, &params);
    if operands.is_empty() {
        if didsomefiles == 0 {
            return Ok(usage(ctx, io)?);
        }
        return Ok(e);
    }
    // The 1.x body expanded wildcards itself under WINUX_SHELL_GLOB=native;
    // every other shell hands file(1) the names verbatim.
    let native_glob = winux_core::win32_env_get(ctx.env, "WINUX_SHELL_GLOB")
        .map(|v| v.to_string_lossy() == "native")
        .unwrap_or(false);
    let mut names: Vec<String> = Vec::new();
    for op in operands {
        if native_glob && glob::contains_wildcard(&op) {
            if let Some(files) = glob::glob_expand_in(ctx, &op) {
                if !files.is_empty() {
                    names.extend(files);
                    continue;
                }
            }
        }
        names.push(op);
    }
    let raw = ms.flags & MAGIC_RAW != 0;
    let wid = names.iter().map(|n| mbswidth(n, raw)).max().unwrap_or(0);
    if front.bflag == 2 {
        front.bflag = u32::from(names.len() <= 1);
    }
    for name in &names {
        e |= process(&front, ms, io, ctx, name, wid)?;
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let ctx = sc.ctx();
        let mut io = MemIo::new(stdin);
        let rc = file_cmd(&os(args), &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn names_are_padded_to_the_widest_operand() {
        let sc = ScratchCtx::new("file-pad");
        std::fs::write(sc.path("t.txt"), "hello\n").unwrap();
        std::fs::write(sc.path("a_much_longer_name.txt"), "hello\n").unwrap();
        std::fs::write(sc.path("empty.txt"), "").unwrap();
        let (rc, out, _) = run(&sc, &["t.txt", "a_much_longer_name.txt", "empty.txt"], "");
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "t.txt:                  ASCII text\n\
             a_much_longer_name.txt: ASCII text\n\
             empty.txt:              empty\n"
        );
        let (_, out, _) = run(&sc, &["-N", "t.txt", "empty.txt"], "");
        assert_eq!(out, "t.txt: ASCII text\nempty.txt: empty\n");
        let (_, out, _) = run(&sc, &["-F", "|", "t.txt", "empty.txt"], "");
        assert_eq!(out, "t.txt|     ASCII text\nempty.txt| empty\n");
        let (_, out, _) = run(&sc, &["--separator=XX", "t.txt"], "");
        assert_eq!(out, "t.txtXX ASCII text\n");
        let (_, out, _) = run(&sc, &["-0", "t.txt", "empty.txt"], "");
        assert_eq!(out, "t.txt\0:     ASCII text\nempty.txt\0: empty\n");
        let (_, out, _) = run(&sc, &["-00", "t.txt", "empty.txt"], "");
        assert_eq!(out, "t.txt\0ASCII text\0empty.txt\0empty\0");
        let (_, out, _) = run(&sc, &["-bb", "t.txt"], "");
        assert_eq!(out, "ASCII text\n");
        let (_, out, _) = run(&sc, &["-bb", "t.txt", "empty.txt"], "");
        assert_eq!(out, "t.txt:     ASCII text\nempty.txt: empty\n");
    }

    #[test]
    fn missing_files_and_errors_follow_fsmagic() {
        let sc = ScratchCtx::new("file-missing");
        std::fs::write(sc.path("t.txt"), "hello\n").unwrap();
        let (rc, out, _) = run(&sc, &["nonexist"], "");
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "nonexist: cannot open `nonexist' (No such file or directory)\n"
        );
        let (rc, out, _) = run(&sc, &["-E", "nonexist", "t.txt"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            out,
            "nonexist: ERROR: cannot stat `nonexist' (No such file or directory)\n\
             t.txt:    ASCII text\n"
        );
        let (rc, out, _) = run(&sc, &[""], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "cannot open `' (No such file or directory)\n");
        std::fs::create_dir(sc.path("dir")).unwrap();
        let (rc, out, _) = run(&sc, &["--extension", "dir", "t.txt"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            out,
            "dir:   ERROR: cannot read `dir' (Is a directory)\nt.txt: ???\n"
        );
        let (_, out, _) = run(&sc, &["-i", "dir"], "");
        assert_eq!(out, "dir: inode/directory; charset=binary\n");
    }

    #[test]
    fn option_errors_print_the_six_line_usage() {
        let sc = ScratchCtx::new("file-usage");
        let (rc, out, err) = run(&sc, &[], "");
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(err, USAGE);
        let (rc, _, err) = run(&sc, &["-x", "t"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, format!("file: invalid option -- 'x'\n{USAGE}"));
        let (rc, _, err) = run(&sc, &["-e", "soft,text", "t"], "");
        assert_eq!((rc, err.as_str()), (1, USAGE));
        let (rc, _, err) = run(&sc, &["--exclude-quiet"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            format!("file: option '--exclude-quiet' requires an argument\n{USAGE}")
        );
        let (rc, _, err) = run(&sc, &["--ex", "soft", "t"], "");
        assert_eq!(rc, 1);
        assert!(err.starts_with(
            "file: option '--ex' is ambiguous; possibilities: '--exclude' '--exclude-quiet' '--extension'\n"
        ));
        let (rc, out, _) = run(&sc, &["-v", "-x"], "");
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "file-5.45\nmagic file from /etc/magic:/usr/share/misc/magic\n"
        );
        let (rc, _, err) = run(&sc, &["-P", "bogus=1", "t"], "");
        assert_eq!((rc, err.as_str()), (1, "file: Unknown param bogus=1\n"));
        let (rc, out, _) = run(&sc, &["--help"], "");
        assert_eq!(rc, 0);
        assert!(out.contains(
            "  -h, --no-dereference       don't follow symlinks (default if POSIXLY_CORRECT is not set) (default)\n"
        ));
    }

    #[test]
    fn stdin_files_from_and_parameters() {
        let sc = ScratchCtx::new("file-stdin");
        std::fs::write(sc.path("t.txt"), "hello\n").unwrap();
        std::fs::write(sc.path("list"), "t.txt\n\nnonexist\n").unwrap();
        let (_, out, _) = run(&sc, &["t.txt", "-"], "hello\n");
        assert_eq!(out, "t.txt: ASCII text\n/dev/stdin:     ASCII text\n");
        let (_, out, _) = run(&sc, &["-f", "list"], "");
        assert_eq!(
            out,
            "t.txt:    ASCII text\n\
             :         cannot open `' (No such file or directory)\n\
             nonexist: cannot open `nonexist' (No such file or directory)\n"
        );
        let (rc, _, err) = run(&sc, &["-f", "nolist", "t.txt"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "file: Cannot open `nolist' (No such file or directory)\n"
        );
        let (_, out, _) = run(&sc, &["-P", "bytes=3", "t.txt"], "");
        assert_eq!(out, "t.txt: ASCII text, with no line terminators\n");
        let (_, out, _) = run(&sc, &["-P", "b=1", "t.txt"], "");
        assert_eq!(out, "t.txt: very short file (no magic)\n");
        let (_, out, _) = run(&sc, &["-f", "-"], "t.txt\n");
        assert_eq!(out, "t.txt: ASCII text\n");
    }

    #[test]
    fn output_modes_follow_file_buffer() {
        let sc = ScratchCtx::new("file-modes");
        std::fs::write(sc.path("t.txt"), "hello\n").unwrap();
        std::fs::write(sc.path("s.sh"), "#!/bin/sh\necho hi\n").unwrap();
        std::fs::write(sc.path("j.json"), "{\"k\": 1}\n").unwrap();
        std::fs::write(sc.path("c.csv"), "a,b,c\n1,2,3\n4,5,6\n").unwrap();
        std::fs::write(sc.path("v.pdf"), "%PDF-1.7\n").unwrap();
        let (_, out, _) = run(
            &sc,
            &["-N", "t.txt", "s.sh", "j.json", "c.csv", "v.pdf"],
            "",
        );
        assert_eq!(
            out,
            "t.txt: ASCII text\n\
             s.sh: POSIX shell script, ASCII text executable\n\
             j.json: JSON text data\n\
             c.csv: CSV ASCII text\n\
             v.pdf: PDF document, version 1.7\n"
        );
        let (_, out, _) = run(&sc, &["-N", "-i", "t.txt", "s.sh", "j.json", "v.pdf"], "");
        assert_eq!(
            out,
            "t.txt: text/plain; charset=us-ascii\n\
             s.sh: text/x-shellscript; charset=us-ascii\n\
             j.json: application/json; charset=us-ascii\n\
             v.pdf: application/pdf; charset=us-ascii\n"
        );
        let (_, out, _) = run(&sc, &["-N", "--mime-type", "t.txt", "v.pdf"], "");
        assert_eq!(out, "t.txt: text/plain\nv.pdf: application/pdf\n");
        let (_, out, _) = run(&sc, &["-N", "--extension", "t.txt", "v.pdf"], "");
        assert_eq!(out, "t.txt: ???\nv.pdf: pdf\n");
        let (_, out, _) = run(&sc, &["-N", "--apple", "t.txt"], "");
        assert_eq!(out, "t.txt: UNKNUNKN\n");
        let (_, out, _) = run(&sc, &["-N", "-e", "ascii", "t.txt"], "");
        assert_eq!(out, "t.txt: data\n");
        let (_, out, _) = run(&sc, &["-N", "-e", "soft", "s.sh"], "");
        assert_eq!(out, "s.sh: ASCII text\n");
        let (_, out, _) = run(&sc, &["-N", "-e", "json", "j.json"], "");
        assert_eq!(out, "j.json: ASCII text\n");
        // -k: the generic `#!` rule matches after the specific one
        let (_, out, _) = run(&sc, &["-k", "s.sh"], "");
        assert_eq!(
            out,
            "s.sh: POSIX shell script text executable\\012- a /bin/sh script, ASCII text executable\n"
        );
    }

    #[test]
    fn compressed_data_is_looked_inside_with_z() {
        let sc = ScratchCtx::new("file-z");
        // printf 'hello\n' | gzip -n
        let gz: &[u8] = &[
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xcb, 0x48, 0xcd, 0xc9,
            0xc9, 0xe7, 0x02, 0x00, 0x20, 0x30, 0x3a, 0x36, 0x06, 0x00, 0x00, 0x00,
        ];
        std::fs::write(sc.path("h.gz"), gz).unwrap();
        let (_, out, _) = run(&sc, &["h.gz"], "");
        assert_eq!(
            out,
            "h.gz: gzip compressed data, from Unix, original size modulo 2^32 6\n"
        );
        let (_, out, _) = run(&sc, &["-z", "h.gz"], "");
        assert_eq!(out, "h.gz: ASCII text (gzip compressed data, from Unix)\n");
        let (_, out, _) = run(&sc, &["-Z", "h.gz"], "");
        assert_eq!(out, "h.gz: ASCII text\n");
        let (_, out, _) = run(&sc, &["-i", "-z", "h.gz"], "");
        assert_eq!(
            out,
            "h.gz: text/plain; charset=us-ascii compressed-encoding=application/gzip; charset=binary\n"
        );
    }

    #[test]
    fn text_encodings_and_terminators() {
        let sc = ScratchCtx::new("file-text");
        let cases: &[(&str, &[u8], &str)] = &[
            ("nonl", b"hello", "ASCII text, with no line terminators"),
            (
                "crlf",
                b"a\r\nb\r\n",
                "ASCII text, with CRLF line terminators",
            ),
            ("u8", "caf\u{e9}\n".as_bytes(), "Unicode text, UTF-8 text"),
            (
                "bom",
                b"\xef\xbb\xbfbom\n",
                "Unicode text, UTF-8 (with BOM) text",
            ),
            (
                "u16",
                b"\xff\xfeh\x00i\x00\n\x00",
                "Unicode text, UTF-16, little-endian text",
            ),
            ("l1", b"caf\xe9\n", "ISO-8859 text"),
            ("ext", b"caf\x80\n", "Non-ISO extended-ASCII text"),
            ("bin", b"\x00\x01\x02\x03", "data"),
            ("one", b"x", "very short file (no magic)"),
            (
                "nd",
                b"{\"a\":1}\n{\"b\":2}\n",
                "New Line Delimited JSON text data",
            ),
        ];
        for (name, data, want) in cases {
            std::fs::write(sc.path(name), data).unwrap();
            let (_, out, _) = run(&sc, &["-b", name], "");
            assert_eq!(out, format!("{want}\n"), "{name}");
        }
    }

    #[test]
    fn compile_writes_an_empty_database() {
        let sc = ScratchCtx::new("file-compile");
        let (rc, out, err) = run(&sc, &["-C"], "");
        assert_eq!((rc, out.as_str(), err.as_str()), (0, "", ""));
        let mgc = std::fs::read(sc.path("magic.mgc")).unwrap();
        assert_eq!(mgc.len(), 376);
        assert_eq!(&mgc[..8], b"\x1c\x04\x1e\xf1\x12\x00\x00\x00");
        let (rc, out, err) = run(&sc, &["-c", "-m", "magic.mgc"], "");
        assert_eq!((rc, out.as_str(), err.as_str()), (0, "", ""));
        let (rc, _, err) = run(&sc, &["-c"], "");
        assert_eq!(rc, 0);
        assert_eq!(err, "cont\toffset\ttype\topcode\tmask\tvalue\tdesc\n");
        let (rc, _, err) = run(&sc, &["-m", "nonexistent", "t"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "file: could not find any valid magic files! (No such file or directory)\n"
        );
    }

    #[test]
    fn names_escape_unprintables_unless_raw() {
        assert_eq!(fname_print("n\u{1}m"), b"n\\001m".to_vec());
        assert_eq!(mbswidth("n\u{1}m", false), 6);
        assert_eq!(mbswidth("n\u{1}m", true), 3);
        assert_eq!(
            split_magic_list("C:\\m\\magic:/x"),
            vec!["C:\\m\\magic", "/x"]
        );
        assert_eq!(atoi("12abc"), 12);
    }
}
