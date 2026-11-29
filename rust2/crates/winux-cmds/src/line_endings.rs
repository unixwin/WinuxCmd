//! Line-ending conversion family (`dos2unix`, `d2u`, `unix2dos`, `u2d`).
//!
//! Ported from `src/commands/{dos2unix,d2u,unix2dos,u2d}.cpp` (`#1488`).
//! Pure `std`, explicit `Io` / `Ctx`, zero globals.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[OptSpec {
    short: Some('v'),
    long: "verbose",
    takes_value: false,
}];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    ToUnix,
    ToDos,
}

fn help_text(prog: &str, mode: Mode) -> String {
    match mode {
        Mode::ToUnix => format!(
            "\
Usage: {prog} [OPTION]... [FILE]...
Convert DOS line endings to Unix line endings.

Replace CRLF (\\r\\n) with LF (\\n) in each specified file.
If no FILE is specified, read from standard input and write to standard output.

  -v, --verbose  print a message for each file
      --help     display this help and exit
      --version  output version information and exit

Examples:
  {prog} file.txt
  {prog} -v *.txt
  cat dos_file.txt | {prog} > unix_file.txt
"
        ),
        Mode::ToDos => format!(
            "\
Usage: {prog} [OPTION]... [FILE]...
Convert Unix line endings to DOS line endings.

Replace LF (\\n) with CRLF (\\r\\n) in each specified file.
If no FILE is specified, read from standard input and write to standard output.

  -v, --verbose  print a message for each file
      --help     display this help and exit
      --version  output version information and exit

Examples:
  {prog} file.txt
  {prog} -v *.txt
  cat unix_file.txt | {prog} > dos_file.txt
"
        ),
    }
}

fn convert_bytes(input: &[u8], mode: Mode) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    match mode {
        Mode::ToUnix => {
            let mut i = 0usize;
            while i < input.len() {
                if input[i] == b'\r' && i + 1 < input.len() && input[i + 1] == b'\n' {
                    out.push(b'\n');
                    i += 2;
                } else {
                    out.push(input[i]);
                    i += 1;
                }
            }
        }
        Mode::ToDos => {
            for (i, &b) in input.iter().enumerate() {
                if b == b'\n' && (i == 0 || input[i - 1] != b'\r') {
                    out.push(b'\r');
                }
                out.push(b);
            }
        }
    }
    out
}

fn run_line_endings(prog: &str, mode: Mode, args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse(prog, args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(io.stdout, "{}", help_text(prog, mode));
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(io.stdout, "{}", gnuhelp::coreutils_version(prog, "WinuxCmd"));
        return Ok(0);
    }

    let verbose = parsed.has("verbose");

    if parsed.positionals.is_empty() {
        let mut buf = Vec::new();
        io.stdin.read_to_end(&mut buf)?;
        let out = convert_bytes(&buf, mode);
        io.stdout.write_all(&out)?;
        return Ok(0);
    }

    let mut all_ok = true;
    for pos in &parsed.positionals {
        let file_arg = pos.to_string_lossy();
        let expanded: Vec<String> = if glob::contains_wildcard(&file_arg) {
            match glob::glob_expand_in(ctx, &file_arg) {
                Some(files) if !files.is_empty() => files
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
                _ => vec![file_arg.into_owned()],
            }
        } else {
            vec![file_arg.into_owned()]
        };

        for exp in expanded {
            let resolved = fsutil::resolve(ctx, &exp);
            let Ok(content) = fs::read(&resolved) else {
                let _ = writeln!(
                    io.stderr,
                    "{prog}: cannot open '{exp}': No such file or directory"
                );
                all_ok = false;
                continue;
            };
            let converted = convert_bytes(&content, mode);
            if fs::write(&resolved, &converted).is_err() {
                let _ = writeln!(io.stderr, "{prog}: cannot write to '{exp}'");
                all_ok = false;
                continue;
            }
            if verbose {
                let _ = writeln!(io.stdout, "{prog}: converted '{exp}'");
            }
        }
    }

    Ok(if all_ok { 0 } else { 1 })
}

pub fn dos2unix_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("dos2unix", Mode::ToUnix, args, io, ctx)
}

pub fn d2u_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("d2u", Mode::ToUnix, args, io, ctx)
}

pub fn unix2dos_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("unix2dos", Mode::ToDos, args, io, ctx)
}

pub fn u2d_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run_line_endings("u2d", Mode::ToDos, args, io, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn stdin_conversions() {
        let sc = ScratchCtx::new("line-endings-stdin");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("a\r\nb\r\nc");
        assert_eq!(dos2unix_cmd(&[], &mut io1.split(), &ctx).unwrap(), 0);
        assert_eq!(io1.out(), "a\nb\nc");

        let mut io2 = MemIo::new("a\nb\r\nc\n");
        assert_eq!(unix2dos_cmd(&[], &mut io2.split(), &ctx).unwrap(), 0);
        assert_eq!(io2.out(), "a\r\nb\r\nc\r\n");
    }

    #[test]
    fn inplace_file_and_verbose() {
        let sc = ScratchCtx::new("line-endings-file");
        let ctx = sc.ctx();
        std::fs::write(sc.path("f.txt"), "one\r\ntwo\r\n").unwrap();

        let mut io1 = MemIo::new("");
        let args = vec![OsString::from("-v"), OsString::from("f.txt")];
        assert_eq!(d2u_cmd(&args, &mut io1.split(), &ctx).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(sc.path("f.txt")).unwrap(), "one\ntwo\n");
        assert!(io1.out().contains("d2u: converted 'f.txt'"));

        let mut io2 = MemIo::new("");
        assert_eq!(u2d_cmd(&args, &mut io2.split(), &ctx).unwrap(), 0);
        assert_eq!(
            std::fs::read_to_string(sc.path("f.txt")).unwrap(),
            "one\r\ntwo\r\n"
        );
        assert!(io2.out().contains("u2d: converted 'f.txt'"));
    }
}
