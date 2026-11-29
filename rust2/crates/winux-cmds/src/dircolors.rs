//! `dircolors` — output commands to set the `LS_COLORS` environment variable (`#1488`).
//!
//! Ported from `src/commands/dircolors.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, gnuhelp};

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

const HELP: &str = "\
Usage: dircolors [OPTION]... [FILE]
Output commands to set the LS_COLORS environment variable.

Determine format of output:
  -b, --sh           output Bourne shell code to set LS_COLORS (default)
  -c, --csh          output C shell code to set LS_COLORS
  -p, --print-database  output defaults
      --print-ls-colors  output fully escaped colors for display
      --help         display this help and exit
      --version      output version information and exit

If FILE is specified, read it to determine which colors to use for which
file types and extensions.  Otherwise, a precompiled database is used.

Note: On Windows, dircolors outputs color codes compatible with ls --color.

Examples:
  dircolors         output Bourne shell code (default)
  dircolors -c      output C shell code
  dircolors -p      print default color database
  eval \"$(dircolors)\"  set LS_COLORS in current shell
";

const DEFAULT_DATABASE: &str = r#"# Configuration file for dircolors, a utility to help you set the
# LS_COLORS environment variable used by GNU ls with the --color option.

# Copyright (C) 1996-2026 Free Software Foundation, Inc.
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
TERM vt220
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
#NORMAL 00	# no color code at all
#FILE 00	# regular file: use no color at all
RESET 0		# reset to "normal" color
DIR 01;34	# directory
LINK 01;36	# symbolic link.  (If you set this to 'target' instead of a
                # numerical value, the color is as for the file pointed to.)
MULTIHARDLINK 00	# regular file with more than one link
FIFO 40;33	# pipe
SOCK 01;35	# socket
DOOR 01;35	# door
BLK 40;33;01	# block device driver
CHR 40;33;01	# character device driver
ORPHAN 40;31;01 # symlink to nonexistent file, or non-stat'able file ...
MISSING 00      # ... and the files they point to
SETUID 37;41	# regular file that is setuid (u+s)
SETGID 30;43	# regular file that is setgid (g+s)
CAPABILITY 00	# regular file with capability (very expensive to lookup)
STICKY_OTHER_WRITABLE 30;42 # dir that is sticky and other-writable (+t,o+w)
OTHER_WRITABLE 34;42 # dir that is other-writable (o+w) and not sticky
STICKY 37;44	# dir with the sticky bit set (+t) and not other-writable

# This is for regular files with execute permission:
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
#.sh  01;32
#.csh 01;32

# archives or compressed (bright red)
.7z  01;31
.ace 01;31
.alz 01;31
.apk 01;31
.arc 01;31
.arj 01;31
.bz  01;31
.bz2 01;31
.cab 01;31
.cpio 01;31
.crate 01;31
.deb 01;31
.drpm 01;31
.dwm 01;31
.dz  01;31
.ear 01;31
.egg 01;31
.esd 01;31
.gz  01;31
.jar 01;31
.lha 01;31
.lrz 01;31
.lz  01;31
.lz4 01;31
.lzh 01;31
.lzma 01;31
.lzo 01;31
.pyz 01;31
.rar 01;31
.rpm 01;31
.rz  01;31
.sar 01;31
.swm 01;31
.t7z 01;31
.tar 01;31
.taz 01;31
.tbz 01;31
.tbz2 01;31
.tgz 01;31
.tlz 01;31
.txz 01;31
.tz  01;31
.tzo 01;31
.tzst 01;31
.udeb 01;31
.war 01;31
.whl 01;31
.wim 01;31
.xz  01;31
.z   01;31
.zip 01;31
.zoo 01;31
.zst 01;31

# image formats
.avif 01;35
.jpg 01;35
.jpeg 01;35
.jxl 01;35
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
.qt  01;35
.nuv 01;35
.wmv 01;35
.asf 01;35
.rm  01;35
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
        } else if pi < pat.len() && pat[pi] == text[ti] {
            pi += 1;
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

fn parse_db_stream(
    reader: &mut dyn Read,
    filename: &str,
    internal: bool,
    entries: &mut Vec<DbEntry>,
    io: &mut Io,
    ctx: &Ctx,
) -> bool {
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
    let buf = BufReader::new(reader);
    for (idx, line_res) in buf.lines().enumerate() {
        let Ok(line) = line_res else {
            break;
        };
        let line_number = idx + 1;
        let (keyword, arg) = parse_db_line(&line);
        if keyword.is_empty() {
            continue;
        }
        if arg.is_empty() {
            let _ = writeln!(
                io.stderr,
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
                io.stderr,
                "dircolors: {shown_name}:{line_number}: unrecognized keyword {keyword}"
            );
            ok = false;
        }
    }
    ok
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

fn guess_shell_is_csh(ctx: &Ctx) -> bool {
    let Some(shell_os) = ctx.env.get("SHELL") else {
        return false;
    };
    let shell = shell_os.to_string_lossy();
    let base = match shell.rfind(['/', '\\']) {
        Some(pos) => &shell[pos + 1..],
        None => &shell,
    };
    matches!(base, "csh" | "tcsh")
}

pub fn dircolors_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("dircolors", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("dircolors", "WinuxCmd")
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
        if guess_shell_is_csh(ctx) {
            csh = true;
        }
        bourne = !csh;
    }

    let mut entries = Vec::new();
    let ok = if parsed.positionals.is_empty() {
        let mut cur = Cursor::new(DEFAULT_DATABASE.as_bytes());
        parse_db_stream(&mut cur, "", true, &mut entries, io, ctx)
    } else {
        let filename = parsed.positionals[0].to_string_lossy();
        if filename == "-" {
            let mut buf = Vec::new();
            io.stdin.read_to_end(&mut buf)?;
            let mut cur = Cursor::new(buf);
            parse_db_stream(&mut cur, "-", false, &mut entries, io, ctx)
        } else {
            let resolved = fsutil::resolve(ctx, filename.as_ref());
            match fs::File::open(&resolved) {
                Ok(mut f) => parse_db_stream(&mut f, &filename, false, &mut entries, io, ctx),
                Err(e) => {
                    let _ = writeln!(io.stderr, "dircolors: '{filename}': {}", fsutil::reason(&e));
                    return Ok(1);
                }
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
    fn default_bourne_and_last_wins_csh() {
        let mut sc = ScratchCtx::new("dircolors-basic");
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
        sc.env.set("TERM", "xterm");
        let ctx = sc.ctx();

        let mut io = MemIo::new("DIR 01;33\n.rs 00;32\n");
        let args = vec![OsString::from("-")];
        assert_eq!(dircolors_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.out(), "LS_COLORS='di=01;33:*.rs=00;32:';\nexport LS_COLORS\n");
    }
}
