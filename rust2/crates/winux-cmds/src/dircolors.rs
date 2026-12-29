//! `dircolors` — output commands to set the `LS_COLORS` environment variable (`#1488`).
//!
//! Ported from `src/commands/dircolors.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read, Write};

use winux_core::{tr, CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fs_win, fsutil, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "sh",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "bourne-shell",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "csh",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "c-shell",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "print-database",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "print-ls-colors",
        takes_value: false,
    },
];

const HELP: &str = r#"Usage: dircolors [OPTION]... [FILE]
Output commands to set the LS_COLORS environment variable.

Determine format of output:
  -b, --sh, --bourne-shell    output Bourne shell code to set LS_COLORS
  -c, --csh, --c-shell        output C shell code to set LS_COLORS
  -p, --print-database        output defaults
      --print-ls-colors       output fully escaped colors for display
      --help        display this help and exit
      --version     output version information and exit

If FILE is specified, read it to determine which colors to use for which
file types and extensions.  Otherwise, a precompiled database is used.
For details on the format of these files, run 'dircolors --print-database'.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/dircolors>
or available locally via: info '(coreutils) dircolors invocation'
"#;

// GNU coreutils 9.4, dircolors -p (src/dircolors.hin after dcgen).
const DEFAULT_DATABASE: &str = r#"# Configuration file for dircolors, a utility to help you set the
# LS_COLORS environment variable used by GNU ls with the --color option.
# Copyright (C) 1996-2023 Free Software Foundation, Inc.
# Copying and distribution of this file, with or without modification,
# are permitted provided the copyright notice and this notice are preserved.
#
# The keywords COLOR, OPTIONS, and EIGHTBIT (honored by the
# slackware version of dircolors) are recognized but ignored.
# Global config options can be specified before TERM or COLORTERM entries
# ===================================================================
# Terminal filters
# ===================================================================
# Below are TERM or COLORTERM entries, which can be glob patterns, which
# restrict following config to systems with matching environment variables.
COLORTERM ?*
TERM Eterm
TERM ansi
TERM *color*
TERM con[0-9]*x[0-9]*
TERM cons25
TERM console
TERM cygwin
TERM *direct*
TERM dtterm
TERM gnome
TERM hurd
TERM jfbterm
TERM konsole
TERM kterm
TERM linux
TERM linux-c
TERM mlterm
TERM putty
TERM rxvt*
TERM screen*
TERM st
TERM terminator
TERM tmux*
TERM vt100
TERM xterm*
# ===================================================================
# Basic file attributes
# ===================================================================
# Below are the color init strings for the basic file types.
# One can use codes for 256 or more colors supported by modern terminals.
# The default color codes use the capabilities of an 8 color terminal
# with some additional attributes as per the following codes:
# Attribute codes:
# 00=none 01=bold 04=underscore 05=blink 07=reverse 08=concealed
# Text color codes:
# 30=black 31=red 32=green 33=yellow 34=blue 35=magenta 36=cyan 37=white
# Background color codes:
# 40=black 41=red 42=green 43=yellow 44=blue 45=magenta 46=cyan 47=white
#NORMAL 00 # no color code at all
#FILE 00 # regular file: use no color at all
RESET 0 # reset to "normal" color
DIR 01;34 # directory
LINK 01;36 # symbolic link. (If you set this to 'target' instead of a
 # numerical value, the color is as for the file pointed to.)
MULTIHARDLINK 00 # regular file with more than one link
FIFO 40;33 # pipe
SOCK 01;35 # socket
DOOR 01;35 # door
BLK 40;33;01 # block device driver
CHR 40;33;01 # character device driver
ORPHAN 40;31;01 # symlink to nonexistent file, or non-stat'able file ...
MISSING 00 # ... and the files they point to
SETUID 37;41 # file that is setuid (u+s)
SETGID 30;43 # file that is setgid (g+s)
CAPABILITY 00 # file with capability (very expensive to lookup)
STICKY_OTHER_WRITABLE 30;42 # dir that is sticky and other-writable (+t,o+w)
OTHER_WRITABLE 34;42 # dir that is other-writable (o+w) and not sticky
STICKY 37;44 # dir with the sticky bit set (+t) and not other-writable
# This is for files with execute permission:
EXEC 01;32
# ===================================================================
# File extension attributes
# ===================================================================
# List any file extensions like '.gz' or '.tar' that you would like ls
# to color below. Put the suffix, a space, and the color init string.
# (and any comments you want to add after a '#').
# Suffixes are matched case insensitively, but if you define different
# init strings for separate cases, those will be honored.
#
# If you use DOS-style suffixes, you may want to uncomment the following:
#.cmd 01;32 # executables (bright green)
#.exe 01;32
#.com 01;32
#.btm 01;32
#.bat 01;32
# Or if you want to color scripts even if they do not have the
# executable bit actually set.
#.sh 01;32
#.csh 01;32
# archives or compressed (bright red)
.tar 01;31
.tgz 01;31
.arc 01;31
.arj 01;31
.taz 01;31
.lha 01;31
.lz4 01;31
.lzh 01;31
.lzma 01;31
.tlz 01;31
.txz 01;31
.tzo 01;31
.t7z 01;31
.zip 01;31
.z 01;31
.dz 01;31
.gz 01;31
.lrz 01;31
.lz 01;31
.lzo 01;31
.xz 01;31
.zst 01;31
.tzst 01;31
.bz2 01;31
.bz 01;31
.tbz 01;31
.tbz2 01;31
.tz 01;31
.deb 01;31
.rpm 01;31
.jar 01;31
.war 01;31
.ear 01;31
.sar 01;31
.rar 01;31
.alz 01;31
.ace 01;31
.zoo 01;31
.cpio 01;31
.7z 01;31
.rz 01;31
.cab 01;31
.wim 01;31
.swm 01;31
.dwm 01;31
.esd 01;31
# image formats
.avif 01;35
.jpg 01;35
.jpeg 01;35
.mjpg 01;35
.mjpeg 01;35
.gif 01;35
.bmp 01;35
.pbm 01;35
.pgm 01;35
.ppm 01;35
.tga 01;35
.xbm 01;35
.xpm 01;35
.tif 01;35
.tiff 01;35
.png 01;35
.svg 01;35
.svgz 01;35
.mng 01;35
.pcx 01;35
.mov 01;35
.mpg 01;35
.mpeg 01;35
.m2v 01;35
.mkv 01;35
.webm 01;35
.webp 01;35
.ogm 01;35
.mp4 01;35
.m4v 01;35
.mp4v 01;35
.vob 01;35
.qt 01;35
.nuv 01;35
.wmv 01;35
.asf 01;35
.rm 01;35
.rmvb 01;35
.flc 01;35
.avi 01;35
.fli 01;35
.flv 01;35
.gl 01;35
.dl 01;35
.xcf 01;35
.xwd 01;35
.yuv 01;35
.cgm 01;35
.emf 01;35
# https://wiki.xiph.org/MIME_Types_and_File_Extensions
.ogv 01;35
.ogx 01;35
# audio formats
.aac 00;36
.au 00;36
.flac 00;36
.m4a 00;36
.mid 00;36
.midi 00;36
.mka 00;36
.mp3 00;36
.mpc 00;36
.ogg 00;36
.ra 00;36
.wav 00;36
# https://wiki.xiph.org/MIME_Types_and_File_Extensions
.oga 00;36
.opus 00;36
.spx 00;36
.xspf 00;36
# backup files
*~ 00;90
*# 00;90
.bak 00;90
.crdownload 00;90
.dpkg-dist 00;90
.dpkg-new 00;90
.dpkg-old 00;90
.dpkg-tmp 00;90
.old 00;90
.orig 00;90
.part 00;90
.rej 00;90
.rpmnew 00;90
.rpmorig 00;90
.rpmsave 00;90
.swp 00;90
.tmp 00;90
.ucf-dist 00;90
.ucf-new 00;90
.ucf-old 00;90
#
# Subsequent TERM or COLORTERM entries, can be used to add / override
# config specific to those matching environment variables.
"#;

struct DbEntry {
    key: String,
    value: String,
}

const SLACK_CODES: &[(&str, &str)] = &[
    ("NORMAL", "no"),
    ("NORM", "no"),
    ("FILE", "fi"),
    ("RESET", "rs"),
    ("DIR", "di"),
    ("LNK", "ln"),
    ("LINK", "ln"),
    ("SYMLINK", "ln"),
    ("ORPHAN", "or"),
    ("MISSING", "mi"),
    ("FIFO", "pi"),
    ("PIPE", "pi"),
    ("SOCK", "so"),
    ("BLK", "bd"),
    ("BLOCK", "bd"),
    ("CHR", "cd"),
    ("CHAR", "cd"),
    ("DOOR", "do"),
    ("EXEC", "ex"),
    ("LEFT", "lc"),
    ("LEFTCODE", "lc"),
    ("RIGHT", "rc"),
    ("RIGHTCODE", "rc"),
    ("END", "ec"),
    ("ENDCODE", "ec"),
    ("SUID", "su"),
    ("SETUID", "su"),
    ("SGID", "sg"),
    ("SETGID", "sg"),
    ("STICKY", "st"),
    ("OTHER_WRITABLE", "ow"),
    ("OWR", "ow"),
    ("STICKY_OTHER_WRITABLE", "tw"),
    ("OWT", "tw"),
    ("CAPABILITY", "ca"),
    ("MULTIHARDLINK", "mh"),
    ("CLRTOEOL", "cl"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum TermState {
    Global,
    TermNo,
    TermYes,
    TermSure,
}

fn fnmatch(pat: &[u8], text: &[u8]) -> bool {
    let mut pi = 0usize;
    let mut ti = 0usize;
    let mut star_pi = None;
    let mut star_ti = 0usize;

    while ti < text.len() {
        // Outside bracket expressions, fnmatch(..., 0) quotes the next byte.
        // A trailing backslash has no literal byte and cannot match.
        let literal = pi + usize::from(pat.get(pi) == Some(&b'\\'));
        if pi < pat.len() && pat[pi] == b'*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if pi < pat.len() && pat[pi] == b'?' {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == b'[' {
            if let Some(close) = pat[pi + 1..].iter().position(|&b| b == b']') {
                let class = &pat[pi + 1..pi + 1 + close];
                let (neg, inner) = if class.starts_with(b"!") || class.starts_with(b"^") {
                    (true, &class[1..])
                } else {
                    (false, class)
                };
                let ch = text[ti];
                let mut matched = false;
                let mut k = 0usize;
                while k < inner.len() {
                    if k + 2 < inner.len() && inner[k + 1] == b'-' {
                        if ch >= inner[k] && ch <= inner[k + 2] {
                            matched = true;
                        }
                        k += 3;
                    } else {
                        if ch == inner[k] {
                            matched = true;
                        }
                        k += 1;
                    }
                }
                if matched != neg {
                    pi = pi + 1 + close + 1;
                    ti += 1;
                    continue;
                }
            }
            if let Some(sp) = star_pi {
                pi = sp + 1;
                star_ti += 1;
                ti = star_ti;
            } else {
                return false;
            }
        } else if pat.get(literal) == Some(&text[ti]) {
            pi = literal + 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
}

fn parse_db_line(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let is_space = |b: u8| matches!(b, b' ' | b'\t' | b'\r');
    let mut i = 0usize;
    while i < bytes.len() && is_space(bytes[i]) {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] == b'#' {
        return ("", "");
    }
    let kstart = i;
    while i < bytes.len() && !is_space(bytes[i]) {
        i += 1;
    }
    let keyword = &line[kstart..i];
    while i < bytes.len() && is_space(bytes[i]) {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] == b'#' {
        return (keyword, "");
    }
    let astart = i;
    while i < bytes.len() && bytes[i] != b'#' {
        i += 1;
    }
    let mut aend = i;
    while aend > astart && is_space(bytes[aend - 1]) {
        aend -= 1;
    }
    (keyword, &line[astart..aend])
}

/// How one database stream run ended. A read error is not a parse verdict:
/// GNU reports it against the operand name (`<file>: read error: <reason>`,
/// rc 1) and the caller owns both the name and the exit status.
enum DbEnd {
    /// End of file; the flag is the parse verdict (a bad line sets it false).
    Eof(bool),
    /// The stream itself failed; the parse stopped where the read did.
    ReadError(std::io::Error),
}

/// GNU's `strerror (errno)` for a failed read: the Win32 error codes a
/// Windows handle produces carry their own names, and everything else (a
/// kind-only error, a POSIX errno off Windows) goes through the shared GNU
/// reason table.
fn read_reason(e: &std::io::Error) -> &'static str {
    #[cfg(windows)]
    if let Some(code) = e.raw_os_error() {
        return fs_win::win32_reason(code as u32);
    }
    fsutil::reason(e)
}

/// `error (0, errno, _("%s: read error"), quotef (filename))`, probed
/// byte-for-byte on coreutils 9.4: `dircolors: adir: read error: Is a
/// directory`.
fn report_read_error(ctx: &Ctx, stderr: &mut dyn Write, name: &str, reason: &str) {
    let msg = tr!(
        ctx,
        "command.dircolors.error.read_error",
        "{file}: read error",
        file = fsutil::quotef(name)
    );
    let _ = writeln!(stderr, "dircolors: {msg}: {reason}");
}

/// `dc_parse_file` for the `-` operand: stdin, then GNU's `fclose (stdin)`.
///
/// A closed descriptor fails the read with EBADF and then fails the close
/// with the same errno, so GNU prints two lines (`-: read error: Bad file
/// descriptor` and `-: Bad file descriptor`, probed 9.4). Windows surfaces
/// the closed handle as ERROR_INVALID_HANDLE, which is the same EBADF shape.
fn parse_stdin(entries: &mut Vec<DbEntry>, io: &mut Io, ctx: &Ctx) -> bool {
    // Rust maps a missing Windows stdin handle to EOF. Consult the host
    // before reading so this remains distinct from a valid empty pipe.
    let kind = ctx.host.stdin_meta().kind;
    let reason = fs_win::win32_reason(fs_win::ERROR_INVALID_HANDLE);
    if kind != winux_core::StdinKind::Unknown {
        match parse_db_stream(&mut *io.stdin, "-", false, entries, &mut *io.stderr, ctx) {
            DbEnd::Eof(ok) => return ok,
            DbEnd::ReadError(e) => {
                // Wine maps a closed Unix fd 0 to a disk-class placeholder.
                // ReadFile on that placeholder reports ERROR_INVALID_FUNCTION.
                let closed = e.raw_os_error() == Some(fs_win::ERROR_INVALID_HANDLE as i32)
                    || (cfg!(windows) && kind == winux_core::StdinKind::Disk
                        && e.raw_os_error() == Some(1));
                if !closed {
                    report_read_error(ctx, &mut *io.stderr, "-", read_reason(&e));
                    return false;
                }
            }
        }
    }
    report_read_error(ctx, &mut *io.stderr, "-", reason);
    let _ = writeln!(io.stderr, "dircolors: -: {reason}");
    false
}

fn parse_db_stream(
    reader: &mut dyn Read,
    filename: &str,
    internal: bool,
    entries: &mut Vec<DbEntry>,
    stderr: &mut dyn Write,
    ctx: &Ctx,
) -> DbEnd {
    let term = ctx
        .env
        .get("TERM")
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "none".to_string());
    let colorterm = ctx
        .env
        .get("COLORTERM")
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut state = TermState::Global;
    let mut ok = true;
    let shown_name = if internal { "<internal>" } else { filename };
    let mut buf = BufReader::new(reader);
    // Byte-level lines, not `BufRead::lines`: GNU reads the database as
    // bytes (a Latin-1 entry is legal data, not a decode error), and the
    // only way to tell a genuine read failure from a bad byte sequence is
    // to take the error `read_until` returns.
    let mut raw: Vec<u8> = Vec::new();
    let mut line_number = 0usize;
    loop {
        raw.clear();
        match buf.read_until(b'\n', &mut raw) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => return DbEnd::ReadError(e),
        }
        line_number += 1;
        if raw.ends_with(b"\n") {
            raw.pop();
            if raw.ends_with(b"\r") {
                raw.pop();
            }
        }
        let line = String::from_utf8_lossy(&raw);
        let (keyword, arg) = parse_db_line(&line);
        if keyword.is_empty() {
            continue;
        }
        if arg.is_empty() {
            let _ = writeln!(
                stderr,
                "dircolors: {shown_name}:{line_number}: invalid line;  missing second token"
            );
            ok = false;
            continue;
        }

        let mut unrecognized = false;
        if keyword.eq_ignore_ascii_case("TERM") {
            if state != TermState::TermSure {
                state = if fnmatch(arg.as_bytes(), term.as_bytes()) {
                    TermState::TermSure
                } else {
                    TermState::TermNo
                };
            }
        } else if keyword.eq_ignore_ascii_case("COLORTERM") {
            if state != TermState::TermSure {
                state = if fnmatch(arg.as_bytes(), colorterm.as_bytes()) {
                    TermState::TermSure
                } else {
                    TermState::TermNo
                };
            }
        } else {
            if state == TermState::TermSure {
                state = TermState::TermYes;
            }
            if state != TermState::TermNo {
                if keyword.starts_with('.') {
                    entries.push(DbEntry {
                        key: format!("*{keyword}"),
                        value: arg.to_string(),
                    });
                } else if keyword.starts_with('*') {
                    entries.push(DbEntry {
                        key: keyword.to_string(),
                        value: arg.to_string(),
                    });
                } else if keyword.eq_ignore_ascii_case("OPTIONS")
                    || keyword.eq_ignore_ascii_case("COLOR")
                    || keyword.eq_ignore_ascii_case("EIGHTBIT")
                {
                    // Ignored slackware keywords.
                } else if let Some((_, ls_code)) = SLACK_CODES
                    .iter()
                    .find(|(slack, _)| keyword.eq_ignore_ascii_case(slack))
                {
                    entries.push(DbEntry {
                        key: (*ls_code).to_string(),
                        value: arg.to_string(),
                    });
                } else {
                    unrecognized = true;
                }
            } else {
                unrecognized = true;
            }
        }

        if unrecognized && matches!(state, TermState::TermSure | TermState::TermYes) {
            let _ = writeln!(
                stderr,
                "dircolors: {shown_name}:{line_number}: unrecognized keyword {keyword}"
            );
            ok = false;
        }
    }
    DbEnd::Eof(ok)
}

/// `dc_parse_file` for a named operand: open, parse, and report. `Ok(flag)`
/// is the parse verdict; `Err(rc)` means the operand never reached the
/// parser and the caller must exit with `rc`.
///
/// A directory is caught at the open because Windows `CreateFile` rejects it
/// where Linux `open` succeeds and the first `read` fails (EISDIR): both
/// paths must land on GNU's `<file>: read error: Is a directory`. Every other
/// open failure keeps GNU's open shape, `<file>: <strerror>`.
fn parse_file(
    filename: &str,
    entries: &mut Vec<DbEntry>,
    io: &mut Io,
    ctx: &Ctx,
) -> Result<bool, u32> {
    let mut file = match fs::File::open(fsutil::resolve(ctx, filename)) {
        Ok(f) => f,
        Err(_) if fsutil::failed_open_is_directory(ctx, filename) => {
            report_read_error(ctx, &mut *io.stderr, filename, "Is a directory");
            return Err(1);
        }
        Err(e) => {
            let _ = writeln!(
                io.stderr,
                "dircolors: {}: {}",
                fsutil::quotef(filename),
                fsutil::gnu_open_reason(ctx, filename, &e, false)
            );
            return Err(1);
        }
    };
    let ok = match parse_db_stream(&mut file, filename, false, entries, &mut *io.stderr, ctx) {
        DbEnd::Eof(ok) => ok,
        DbEnd::ReadError(e) => {
            report_read_error(ctx, &mut *io.stderr, filename, read_reason(&e));
            false
        }
    };
    // Only named inputs belong to us. The host owns the borrowed stdin.
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        // SAFETY: into_raw_handle transfers sole ownership for this close.
        if unsafe { CloseHandle(file.into_raw_handle()) } == 0 {
            let err = std::io::Error::last_os_error();
            writeln!(
                io.stderr,
                "dircolors: {}: {}",
                fsutil::quotef(filename),
                read_reason(&err)
            )
            .ok();
            return Err(1);
        }
    }
    Ok(ok)
}

fn append_quoted(out: &mut String, s: &str, print_ls_colors: bool) {
    let mut need_backslash = true;
    for c in s.chars() {
        if !print_ls_colors {
            match c {
                '\'' => {
                    out.push_str("'\\'");
                    need_backslash = true;
                }
                '\\' | '^' => {
                    need_backslash = !need_backslash;
                }
                ':' | '=' => {
                    if need_backslash {
                        out.push('\\');
                    }
                    need_backslash = true;
                }
                _ => {
                    need_backslash = true;
                }
            }
        }
        out.push(c);
    }
}

fn append_entry(out: &mut String, item: &str, arg: &str, print_ls_colors: bool) {
    if print_ls_colors {
        out.push_str("\x1B[");
        out.push_str(arg);
        out.push('m');
    }
    append_quoted(out, item, print_ls_colors);
    out.push(if print_ls_colors { '\t' } else { '=' });
    append_quoted(out, arg, print_ls_colors);
    if print_ls_colors {
        out.push_str("\x1B[0m");
    }
    out.push(if print_ls_colors { '\n' } else { ':' });
}

fn guess_shell_is_csh(ctx: &Ctx) -> Option<bool> {
    let shell_os = ctx.env.get("SHELL").filter(|s| !s.is_empty())?;
    let shell = shell_os.to_string_lossy();
    let base = match shell.rfind(['/', '\\']) {
        Some(pos) => &shell[pos + 1..],
        None => &shell,
    };
    Some(matches!(base, "csh" | "tcsh"))
}

pub fn dircolors_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("dircolors", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let help = winux_core::i18n::text(ctx, "command.dircolors.help", HELP);
        let _ = write!(io.stdout, "{help}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("dircolors", "H. Peter Anvin")
        );
        return Ok(0);
    }

    let mut syntax_seen = false;
    let mut csh_selected = false;
    for ev in &parsed.events {
        match ev.key.as_str() {
            "sh" | "bourne-shell" => {
                syntax_seen = true;
                csh_selected = false;
            }
            "csh" | "c-shell" => {
                syntax_seen = true;
                csh_selected = true;
            }
            _ => {}
        }
    }
    let mut bourne = syntax_seen && !csh_selected;
    let mut csh = syntax_seen && csh_selected;
    let print_db = parsed.has("print-database");
    let print_colors = parsed.has("print-ls-colors");

    let usage_fail = |io: &mut Io, message: &str| -> CmdResult {
        let _ = writeln!(io.stderr, "dircolors: {message}");
        let _ = writeln!(io.stderr, "Try 'dircolors --help' for more information.");
        Ok(1)
    };

    if (print_db || print_colors) && (bourne || csh) {
        return usage_fail(
            io,
            "the options to output non shell syntax,\nand to select a shell syntax are mutually exclusive",
        );
    }
    if print_db && print_colors {
        return usage_fail(
            io,
            "options --print-database and --print-ls-colors are mutually exclusive",
        );
    }

    let operand_limit = if print_db { 0 } else { 1 };
    if parsed.positionals.len() > operand_limit {
        let extra = parsed.positionals[operand_limit].to_string_lossy();
        let _ = writeln!(io.stderr, "dircolors: extra operand '{extra}'");
        if print_db {
            let _ = writeln!(
                io.stderr,
                "file operands cannot be combined with --print-database (-p)"
            );
        }
        let _ = writeln!(io.stderr, "Try 'dircolors --help' for more information.");
        return Ok(1);
    }

    if print_db {
        let _ = write!(io.stdout, "{DEFAULT_DATABASE}");
        return Ok(0);
    }

    if !bourne && !csh && !print_colors {
        let Some(is_csh) = guess_shell_is_csh(ctx) else {
            let message = tr!(
                ctx,
                "command.dircolors.error.no_shell",
                "no SHELL environment variable, and no shell type option given"
            );
            writeln!(io.stderr, "dircolors: {message}")?;
            return Ok(1);
        };
        csh = is_csh;
        bourne = !csh;
    }

    let mut entries = Vec::new();
    let ok = if parsed.positionals.is_empty() {
        let mut cur = Cursor::new(DEFAULT_DATABASE.as_bytes());
        match parse_db_stream(&mut cur, "", true, &mut entries, &mut *io.stderr, ctx) {
            DbEnd::Eof(ok) => ok,
            // The compiled-in database is a byte cursor over a static
            // string: it cannot fail to read.
            DbEnd::ReadError(_) => false,
        }
    } else {
        let filename = parsed.positionals[0].to_string_lossy();
        if filename == "-" {
            parse_stdin(&mut entries, io, ctx)
        } else {
            match parse_file(&filename, &mut entries, io, ctx) {
                Ok(ok) => ok,
                Err(rc) => return Ok(rc),
            }
        }
    };
    if !ok {
        return Ok(1);
    }

    if print_colors {
        let mut out = String::new();
        for e in &entries {
            append_entry(&mut out, &e.key, &e.value, true);
        }
        let _ = write!(io.stdout, "{out}");
        return Ok(0);
    }

    let mut out = String::new();
    for e in &entries {
        append_entry(&mut out, &e.key, &e.value, false);
    }

    if bourne {
        let _ = write!(io.stdout, "LS_COLORS='{out}';\nexport LS_COLORS\n");
    } else {
        let _ = write!(io.stdout, "setenv LS_COLORS '{out}'\n");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn gnu_banners() {
        let sc = ScratchCtx::new("dircolors-banners");
        for (flag, expected) in [
            ("--help", HELP.to_owned()),
            (
                "--version",
                gnuhelp::coreutils_version("dircolors", "H. Peter Anvin"),
            ),
        ] {
            let mut io = MemIo::new("");
            assert_eq!(
                dircolors_cmd(&[flag.into()], &mut io.split(), &sc.ctx()).unwrap(),
                0
            );
            assert_eq!(io.out(), expected);
            assert_eq!(io.err(), "");
        }
    }

    #[test]
    fn closed_stdin_reports_both_read_and_close() {
        let sc = ScratchCtx::new("dircolors-closed");
        let mut host = winux_core::host::MapHost::default();
        host.stdin.kind = winux_core::StdinKind::Unknown;
        let ctx = Ctx::with_host(sc.dir.clone(), &sc.env, &host);
        let mut io = MemIo::new("");
        let rc = dircolors_cmd(&["-b".into(), "-".into()], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "dircolors: -: read error: Bad file descriptor\ndircolors: -: Bad file descriptor\n");
    }

    #[test]
    fn escaped_term_patterns_match_literal_bytes() {
        for (pattern, value, expected) in [
            (r"xterm\*", "xterm*", true),
            (r"xterm\*", r"xterm\abc", false),
            (r"x\?", "xy", false),
            (r"x\[a]", "x[a]", true),
            (r"x\\", r"x\", true),
            (r"x\", r"x\", false),
            (r"x\term", "xterm", true),
            (r"*\?x", "ab?x", true),
            (r"*\?x", "abax", false),
            ("x[a-z]", "xy", true),
        ] {
            assert_eq!(
                fnmatch(pattern.as_bytes(), value.as_bytes()),
                expected,
                "{pattern:?} vs {value:?}"
            );
        }
    }

    #[test]
    fn requires_shell_only_for_implicit_syntax() {
        let mut sc = ScratchCtx::new("dircolors-no-shell");
        for shell in [None, Some("")] {
            if let Some(value) = shell {
                sc.env.set("SHELL", value);
            }
            let mut io = MemIo::new("");
            assert_eq!(dircolors_cmd(&[], &mut io.split(), &sc.ctx()).unwrap(), 1);
            assert_eq!(io.out(), "");
            assert_eq!(
                io.err(),
                "dircolors: no SHELL environment variable, and no shell type option given\n"
            );
            for flag in ["-b", "-c", "-p", "--print-ls-colors"] {
                let mut io = MemIo::new("");
                assert_eq!(
                    dircolors_cmd(&[flag.into()], &mut io.split(), &sc.ctx()).unwrap(),
                    0
                );
                if flag == "-p" {
                    assert!(io.out().contains("1996-2023"));
                    assert!(!io.out().contains("TERM vt220"));
                }
            }
        }
    }

    #[test]
    fn shell_basename_and_explicit_override_with_stdin() {
        let mut sc = ScratchCtx::new("dircolors-shell-basename");
        let csh = "setenv LS_COLORS 'di=01;33:'\n";
        let sh = "LS_COLORS='di=01;33:';\nexport LS_COLORS\n";
        for (shell, flag, expected) in [
            ("/bin/tcsh", None, csh),
            (r"C:\bin\csh", None, csh),
            ("/bin/notcsh", None, sh),
            ("/bin/tcsh", Some("--bourne-shell"), sh),
            ("/bin/sh", Some("--c-shell"), csh),
        ] {
            sc.env.set("SHELL", shell);
            let args: Vec<_> = flag.into_iter().chain(["-"]).map(OsString::from).collect();
            let mut io = MemIo::new("DIR 01;33\n");
            assert_eq!(dircolors_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
            assert_eq!(io.out(), expected, "SHELL={shell}, flag={flag:?}");
            assert_eq!(io.err(), "");
        }
    }

    #[test]
    fn default_bourne_and_last_wins_csh() {
        let mut sc = ScratchCtx::new("dircolors-basic");
        sc.env.set("SHELL", "/bin/sh");
        sc.env.set("TERM", "xterm-256color");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("");
        assert_eq!(dircolors_cmd(&[], &mut io1.split(), &ctx).unwrap(), 0);
        assert!(io1.out().starts_with("LS_COLORS='"));
        assert!(io1.out().contains("di=01;34:"));
        assert!(io1.out().ends_with("';\nexport LS_COLORS\n"));

        let mut io2 = MemIo::new("");
        let args = vec![OsString::from("-b"), OsString::from("-c")];
        assert_eq!(dircolors_cmd(&args, &mut io2.split(), &ctx).unwrap(), 0);
        assert!(io2.out().starts_with("setenv LS_COLORS '"));
    }

    #[test]
    fn custom_db_and_errors() {
        let mut sc = ScratchCtx::new("dircolors-db");
        sc.env.set("SHELL", "/bin/sh");
        sc.env.set("TERM", "xterm");
        let ctx = sc.ctx();

        let mut io = MemIo::new("DIR 01;33\n.rs 00;32\n");
        let args = vec![OsString::from("-")];
        assert_eq!(dircolors_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(
            io.out(),
            "LS_COLORS='di=01;33:*.rs=00;32:';\nexport LS_COLORS\n"
        );
    }

    /// GNU 9.4, probed under WSL (chmod 000 as user `nobody`, and a
    /// directory operand):
    ///   `dircolors: db: Permission denied`              rc 1 (open fails)
    ///   `dircolors: adir: read error: Is a directory`   rc 1 (read fails)
    /// The port used to drop a directory's failure on the floor and exit 0
    /// with the default (empty) LS_COLORS, which is the defect the shred lane
    /// named at `dircolors.rs:511`.
    #[test]
    fn directory_operand_is_a_reported_read_error() {
        let mut sc = ScratchCtx::new("dircolors-read-error");
        sc.env.set("SHELL", "/bin/sh");
        sc.env.set("TERM", "xterm");
        std::fs::create_dir(sc.dir.join("adir")).unwrap();
        let ctx = sc.ctx();

        let mut io = MemIo::new("");
        let args = vec![OsString::from("-b"), OsString::from("adir")];
        assert_eq!(dircolors_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "dircolors: adir: read error: Is a directory\n");
    }

    /// A stream that fails mid-read must surface as `DbEnd::ReadError`, not
    /// as a silent end of parse: `read_until`'s `Err` is the only signal that
    /// separates "the file ended" from "the file could not be read".
    #[test]
    fn stream_read_error_stops_the_parse() {
        struct Failing {
            served: bool,
        }
        impl Read for Failing {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.served {
                    return Err(std::io::Error::from_raw_os_error(5));
                }
                self.served = true;
                buf[..5].copy_from_slice(b"DIR 0");
                Ok(5)
            }
        }
        let mut sc = ScratchCtx::new("dircolors-stream-error");
        sc.env.set("TERM", "xterm");
        let ctx = sc.ctx();
        let mut entries = Vec::new();
        let mut errout: Vec<u8> = Vec::new();
        let mut reader = Failing { served: false };
        match parse_db_stream(&mut reader, "db", false, &mut entries, &mut errout, &ctx) {
            DbEnd::ReadError(e) => assert_eq!(e.raw_os_error(), Some(5)),
            DbEnd::Eof(_) => panic!("a failing read must not look like EOF"),
        }
        assert_eq!(errout, b"");
    }

    /// Arbitrary bytes are database data, not a decode failure: GNU reads the
    /// file as bytes, so a Latin-1 comment parses to the same LS_COLORS.
    #[test]
    fn latin1_database_bytes_are_data() {
        let mut sc = ScratchCtx::new("dircolors-latin1");
        sc.env.set("SHELL", "/bin/sh");
        sc.env.set("TERM", "xterm");
        let ctx = sc.ctx();
        std::fs::write(
            sc.dir.join("db"),
            b"DIR 01;33\n# caf\xe9\n.x 01\n".as_slice(),
        )
        .unwrap();

        let mut io = MemIo::new("");
        let args = vec![OsString::from("-b"), OsString::from("db")];
        assert_eq!(dircolors_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(
            io.out(),
            "LS_COLORS='di=01;33:*.x=01:';\nexport LS_COLORS\n"
        );
        assert_eq!(io.err(), "");
    }
}
