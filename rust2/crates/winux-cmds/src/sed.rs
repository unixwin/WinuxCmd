//! `sed` — GNU sed 4.9 stream editor (WinuxCmd 2.0 rust2, #1488).
//!
//! A structural port of GNU sed 4.9 (`sed/sed.c`, `compile.c`,
//! `execute.c`, `regexp.c`, `debug.c`) on the std-only winux-regex
//! engine (`CompileOptions::sed`: glibc RE_SYNTAX_POSIX_* bits, `I`/`M`,
//! buffer anchors, leftmost-longest + backreferences). Oracle: WSL GNU
//! sed 4.9 under C.UTF-8.
//!
//! * Options are getopt_long-shaped and processed IN ORDER, exactly like
//!   sed.c: `-e`/`-f` compile when seen, so `-E` after `-e` does not
//!   affect it; `-s`/`-i` separate files; `-i[SUF]`/`--in-place[=SUF]`
//!   with `*` expansion; `-z`, `-u`, `-l N` (atoi), `--posix`, `--debug`,
//!   `--sandbox`, `--follow-symlinks`, `-b` (no-op), `COLS`,
//!   `POSIXLY_CORRECT`. Unknown/ambiguous options print the GNU getopt
//!   message plus the full usage on stderr, rc 1.
//! * Diagnostics are byte-exact with GNU: `sed: -e expression #N, char M:`
//!   / `sed: file F line L:` (rc 1), `sed: can't read X: ...` (rc 2 at the
//!   end), panics (`couldn't open file`, `can't find label`, `no input
//!   files`, `couldn't edit X: not a regular file`, the dfa
//!   `[:space:]` warning) rc 4.
//! * Windows specifics: data is bytes end to end (CRLF is data, no text
//!   mode); `-i` writes `sedXXXXXX` in the target's directory, renames
//!   the original to the backup name when a suffix is given, replaces the
//!   target and restores its file attributes (the 1.x C++ approach;
//!   read-only targets are unlocked for the replace and re-locked);
//!   `w /dev/stdout` / `w /dev/stderr` / `R /dev/stdin` / `r /dev/stdin`
//!   route to the injected handles; `e` / `s///e` run through `sh -c`
//!   when a POSIX shell resolves on PATH, else `cmd.exe /d /c`.
//! * Locale: multibyte (UTF-8) semantics unless LC_ALL / LC_CTYPE / LANG
//!   names a non-UTF-8 locale such as `C`/`POSIX` (then `y`, case
//!   conversion and `.` work on bytes, GNU's unibyte behavior). Unset
//!   locale variables mean UTF-8 (the Windows console default the
//!   product targets); the gate oracle runs C.UTF-8.
//! * Operands stay literal (no glob expansion), like GNU.

mod compile;
mod exec;

use std::ffi::OsString;

use winux_core::{i18n, tr, CmdResult, Ctx, Io};

use compile::{Compiler, Posix};

/// A fatal diagnostic: full stderr line (without newline) and exit status.
#[derive(Clone, Debug)]
pub(crate) struct Fatal {
    pub msg: String,
    pub status: u32,
}

const USAGE: &str = "Usage: sed [OPTION]... {script-only-if-no-other-script} [input-file]...

  -n, --quiet, --silent
                 suppress automatic printing of pattern space
      --debug
                 annotate program execution
  -e script, --expression=script
                 add the script to the commands to be executed
  -f script-file, --file=script-file
                 add the contents of script-file to the commands to be executed
  --follow-symlinks
                 follow symlinks when processing in place
  -i[SUFFIX], --in-place[=SUFFIX]
                 edit files in place (makes backup if SUFFIX supplied)
  -l N, --line-length=N
                 specify the desired line-wrap length for the `l' command
  --posix
                 disable all GNU extensions.
  -E, -r, --regexp-extended
                 use extended regular expressions in the script
                 (for portability use POSIX -E).
  -s, --separate
                 consider files as separate rather than as a single,
                 continuous long stream.
      --sandbox
                 operate in sandbox mode (disable e/r/w commands).
  -u, --unbuffered
                 load minimal amounts of data from the input files and flush
                 the output buffers more often
  -z, --null-data
                 separate lines by NUL characters
      --help     display this help and exit
      --version  output version information and exit

If no -e, --expression, -f, or --file option is given, then the first
non-option argument is taken as the sed script to interpret.  All
remaining arguments are names of input files; if no input files are
specified, then the standard input is read.

GNU sed home page: <https://www.gnu.org/software/sed/>.
General help using GNU software: <https://www.gnu.org/gethelp/>.
";

const BUG_LINE: &str = "E-mail bug reports to: <bug-sed@gnu.org>.\n";

const VERSION: &str = "sed (GNU sed) 4.9
Packaged by WinuxCmd
Copyright (C) 2022 Free Software Foundation, Inc.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Jay Fenlason, Tom Lord, Ken Pizzini,
Paolo Bonzini, Jim Meyering, and Assaf Gordon.

This sed program was built without SELinux support.

GNU sed home page: <https://www.gnu.org/software/sed/>.
General help using GNU software: <https://www.gnu.org/gethelp/>.
E-mail bug reports to: <bug-sed@gnu.org>.
";

/// getopt_long table (sed.c longopts order matters for the ambiguity
/// message): (name, has_arg 0/1/2, short code).
const LONGOPTS: &[(&str, u8, char)] = &[
    ("binary", 0, 'b'),
    ("regexp-extended", 0, 'r'),
    ("debug", 0, 'D'),
    ("expression", 1, 'e'),
    ("file", 1, 'f'),
    ("in-place", 2, 'i'),
    ("line-length", 1, 'l'),
    ("null-data", 0, 'z'),
    ("zero-terminated", 0, 'z'),
    ("quiet", 0, 'n'),
    ("posix", 0, 'p'),
    ("silent", 0, 'n'),
    ("sandbox", 0, 'S'),
    ("separate", 0, 's'),
    ("unbuffered", 0, 'u'),
    ("version", 0, 'v'),
    ("help", 0, 'h'),
    ("follow-symlinks", 0, 'F'),
];

/// SHORTOPTS "bsnrzuEe:f:l:i::V:" -> has_arg.
fn short_arg(c: char) -> Option<u8> {
    match c {
        'b' | 's' | 'n' | 'r' | 'z' | 'u' | 'E' => Some(0),
        'e' | 'f' | 'l' | 'V' => Some(1),
        'i' => Some(2),
        _ => None,
    }
}

/// C atoi.
fn atoi(s: &str) -> i64 {
    let t = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let mut n: i64 = 0;
    for b in digits.bytes() {
        if !b.is_ascii_digit() {
            break;
        }
        n = n.wrapping_mul(10).wrapping_add((b - b'0') as i64);
    }
    let n = if neg { -n } else { n };
    n as i32 as i64
}

/// Multibyte (UTF-8) locale unless the effective LC_CTYPE names another.
/// The rule lives in [`winux_core::locale::locale_is_utf8`]; this name is
/// the call site's.
fn utf8_locale(ctx: &Ctx) -> bool {
    winux_core::locale::locale_is_utf8(ctx.env)
}

enum Opt {
    Flag(char, Option<String>),
    Operand(String),
}

fn usage_error(ctx: &Ctx, io: &mut Io, msg: Option<String>) -> CmdResult {
    if let Some(m) = msg {
        let _ = writeln!(io.stderr, "{m}");
    }
    let usage = i18n::text(ctx, "command.sed.usage", USAGE);
    let _ = io.stderr.write_all(usage.as_bytes());
    Ok(1)
}

/// getopt_long over argv with GNU permutation (stops at the first operand
/// when POSIXLY_CORRECT is set). Returns the ordered option events and
/// operands, or a usage diagnostic.
///
/// Diagnostics go through the [`tr!`] seam: the stable
/// `command.sed.error.*` key wins when the host supplies a catalog,
/// otherwise the GNU 4.9 English wording is emitted byte-for-byte.
fn getopt(args: &[String], posixly_correct: bool, ctx: &Ctx) -> Result<Vec<Opt>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut only_operands = false;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if only_operands || a == "-" || !a.starts_with('-') {
            out.push(Opt::Operand(a.clone()));
            if posixly_correct && !only_operands {
                only_operands = true;
            }
            continue;
        }
        if a == "--" {
            only_operands = true;
            continue;
        }
        if let Some(body) = a.strip_prefix("--") {
            let (name, val) = match body.find('=') {
                Some(p) => (&body[..p], Some(body[p + 1..].to_string())),
                None => (body, None),
            };
            let exact = LONGOPTS.iter().find(|(n, _, _)| *n == name);
            let entry = match exact {
                Some(e) => *e,
                None => {
                    let cands: Vec<&(&str, u8, char)> = LONGOPTS
                        .iter()
                        .filter(|(n, _, _)| n.starts_with(name))
                        .collect();
                    if cands.is_empty() {
                        return Err(tr!(
                            ctx,
                            "command.sed.error.unrecognized_option",
                            "sed: unrecognized option '{option}'",
                            option = a
                        ));
                    }
                    let first = cands[0];
                    let ambiguous = cands.iter().any(|c| c.1 != first.1 || c.2 != first.2);
                    if ambiguous {
                        let mut m = String::new();
                        for c in &cands {
                            m.push_str(&format!(" '--{}'", c.0));
                        }
                        return Err(tr!(
                            ctx,
                            "command.sed.error.option_ambiguous",
                            "sed: option '{option}' is ambiguous; possibilities:{possibilities}",
                            option = a.split('=').next().unwrap_or(a),
                            possibilities = m
                        ));
                    }
                    *first
                }
            };
            let (lname, has_arg, code) = entry;
            match has_arg {
                0 => {
                    if val.is_some() {
                        return Err(tr!(
                            ctx,
                            "command.sed.error.option_no_argument",
                            "sed: option '--{option}' doesn't allow an argument",
                            option = lname
                        ));
                    }
                    out.push(Opt::Flag(code, None));
                }
                1 => {
                    let v = match val {
                        Some(v) => v,
                        None => {
                            if i < args.len() {
                                i += 1;
                                args[i - 1].clone()
                            } else {
                                return Err(tr!(
                                    ctx,
                                    "command.sed.error.option_requires_argument",
                                    "sed: option '--{option}' requires an argument",
                                    option = lname
                                ));
                            }
                        }
                    };
                    out.push(Opt::Flag(code, Some(v)));
                }
                _ => out.push(Opt::Flag(code, val)),
            }
            continue;
        }
        // short cluster
        let chars: Vec<char> = a[1..].chars().collect();
        let mut k = 0;
        while k < chars.len() {
            let c = chars[k];
            k += 1;
            match short_arg(c) {
                None => {
                    return Err(tr!(
                        ctx,
                        "command.sed.error.invalid_option",
                        "sed: invalid option -- '{option}'",
                        option = c
                    ))
                }
                Some(0) => out.push(Opt::Flag(c, None)),
                Some(1) => {
                    let rest: String = chars[k..].iter().collect();
                    let v = if !rest.is_empty() {
                        rest
                    } else if i < args.len() {
                        i += 1;
                        args[i - 1].clone()
                    } else {
                        return Err(tr!(
                            ctx,
                            "command.sed.error.short_option_requires_argument",
                            "sed: option requires an argument -- '{option}'",
                            option = c
                        ));
                    };
                    out.push(Opt::Flag(c, Some(v)));
                    break;
                }
                _ => {
                    let rest: String = chars[k..].iter().collect();
                    out.push(Opt::Flag(
                        c,
                        if rest.is_empty() { None } else { Some(rest) },
                    ));
                    break;
                }
            }
        }
    }
    Ok(out)
}

pub fn sed_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    let opts = match getopt(&args, posixly_correct, ctx) {
        Ok(o) => o,
        Err(m) => return usage_error(ctx, io, Some(m)),
    };
    let utf8 = utf8_locale(ctx);
    let mut comp = Compiler::new(
        ctx,
        if posixly_correct {
            Posix::Correct
        } else {
            Posix::Extended
        },
        utf8,
    );
    let mut line_len: i64 = 70;
    if let Some(cols) = ctx.env.get("COLS") {
        let t = atoi(&cols.to_string_lossy());
        if t > 1 {
            line_len = t - 1;
        }
    }
    let mut separate = false;
    let mut in_place: Option<String> = None;
    let mut unbuffered = false;
    let mut follow_symlinks = false;
    let mut have_program = false;
    let mut operands: Vec<String> = Vec::new();

    macro_rules! fatal {
        ($e:expr) => {{
            let f: Fatal = $e;
            let _ = writeln!(io.stderr, "{}", f.msg);
            return Ok(f.status);
        }};
    }

    for o in opts {
        match o {
            Opt::Operand(s) => operands.push(s),
            Opt::Flag(c, val) => match c {
                'n' => comp.no_default_output = true,
                'e' => {
                    have_program = true;
                    if let Err(f) = comp.compile_string(val.unwrap_or_default().as_bytes()) {
                        fatal!(f);
                    }
                }
                'f' => {
                    have_program = true;
                    if let Err(f) = comp.compile_file(&val.unwrap_or_default(), &mut *io.stdin) {
                        fatal!(f);
                    }
                }
                'z' => comp.delim = 0,
                'F' => follow_symlinks = true,
                'i' => {
                    separate = true;
                    in_place = Some(match val {
                        None => "*".to_string(),
                        Some(v) if v.contains('*') => v,
                        Some(v) => format!("*{v}"),
                    });
                }
                'l' => line_len = atoi(&val.unwrap_or_default()),
                'p' => comp.posix = Posix::Basic,
                'b' => {}
                'E' | 'r' => comp.extended = true,
                's' => separate = true,
                'S' => comp.sandbox = true,
                'D' => comp.debug = true,
                'u' => unbuffered = true,
                'v' => {
                    io.stdout.write_all(VERSION.as_bytes())?;
                    return Ok(0);
                }
                'h' => {
                    let usage = i18n::text(ctx, "command.sed.usage", USAGE);
                    io.stdout.write_all(usage.as_bytes())?;
                    let bug_line = i18n::text(ctx, "command.sed.bug_reports", BUG_LINE);
                    io.stdout.write_all(bug_line.as_bytes())?;
                    return Ok(0);
                }
                _ => return usage_error(ctx, io, None),
            },
        }
    }
    let mut operands = operands.into_iter();
    if !have_program {
        match operands.next() {
            Some(script) => {
                if let Err(f) = comp.compile_string(script.as_bytes()) {
                    fatal!(f);
                }
            }
            None => return usage_error(ctx, io, None),
        }
    }
    if let Err(f) = comp.check_final_program() {
        fatal!(f);
    }
    let mut files: Vec<String> = operands.collect();
    if comp.debug {
        let mut b = b"SED PROGRAM:\n".to_vec();
        let mut level = 1usize;
        for pc in 0..comp.prog.cmds.len() {
            exec::debug_print_command(&comp.prog, pc, &mut level, &mut b);
        }
        io.stdout.write_all(&b)?;
    }
    if files.is_empty() {
        if in_place.is_some() {
            let msg = tr!(
                ctx,
                "command.sed.error.no_input_files",
                "sed: no input files"
            );
            let _ = writeln!(io.stderr, "{msg}");
            return Ok(4);
        }
        files.push("-".to_string());
    }
    let settings = exec::Settings {
        no_default_output: comp.no_default_output,
        separate,
        in_place,
        posix: comp.posix,
        delim: comp.delim,
        unbuffered,
        debug: comp.debug,
        line_len,
        follow_symlinks,
        utf8,
        no_regex: comp.no_regex_error(),
    };
    let prog = std::mem::take(&mut comp.prog);
    drop(comp);
    let mut ex = exec::Exec::new(
        ctx,
        prog,
        settings,
        files,
        &mut *io.stdin,
        &mut *io.stdout,
        &mut *io.stderr,
    );
    match ex.run() {
        Ok(st) => Ok(st),
        Err(f) => {
            drop(ex);
            let _ = writeln!(io.stderr, "{}", f.msg);
            Ok(f.status)
        }
    }
}

#[cfg(test)]
mod tests;
