//! `yes` — output a string repeatedly until killed (`#1488`).
//!
//! Ported from `src/commands/yes.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::io::{ErrorKind, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, gnuhelp};

const OPTS: &[OptSpec] = &[argopt::H_REJECT_SPEC];

const HELP: &str = "\
Usage: yes [STRING]...
  or:  yes OPTION
Repeatedly output a line with all specified STRING(s), or 'y'.

      --help        display this help and exit
      --version     output version information and exit

";

const SIGPIPE_DEATH_STATUS: u32 = 128 + 13;

fn repeated_block(line: &str) -> String {
    let unit = format!("{line}\n");
    let mut block = unit.clone();
    const TARGET_SIZE: usize = 8192;
    while block.len() * 2 <= TARGET_SIZE {
        let copy = block.clone();
        block.push_str(&copy);
    }
    while block.len() + unit.len() <= TARGET_SIZE {
        block.push_str(&unit);
    }
    block
}

fn test_repeat_limit(ctx: &Ctx) -> Option<usize> {
    let raw = ctx.env.get("WINUXCMD_YES_REPEAT_LIMIT")?;
    let s = raw.to_string_lossy();
    if s.is_empty() {
        return None;
    }
    s.parse::<usize>().ok()
}

fn classify_write_error(err: &std::io::Error, io: &mut Io) -> u32 {
    if err.kind() == ErrorKind::BrokenPipe {
        return SIGPIPE_DEATH_STATUS;
    }
    let _ = writeln!(io.stderr, "yes: standard output: {}", fsutil::reason(err));
    1
}

pub fn yes_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("yes", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    if let Some(status) = argopt::rejected_short_h(ctx, io, "yes", &parsed, 1) {
        return Ok(status);
    }
    if parsed.has("help") {
        let _ = write!(
            io.stdout,
            "{HELP}{}",
            gnuhelp::footer("yes", "yes invocation")
        );
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("yes", "David MacKenzie")
        );
        return Ok(0);
    }

    let output = if parsed.positionals.is_empty() {
        "y".to_string()
    } else {
        parsed
            .positionals
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    };

    if let Some(limit) = test_repeat_limit(ctx) {
        let line = format!("{output}\n");
        let bytes = line.as_bytes();
        for _ in 0..limit {
            if let Err(e) = io.stdout.write_all(bytes) {
                return Ok(classify_write_error(&e, io));
            }
        }
        return Ok(0);
    }

    let block = repeated_block(&output);
    let bytes = block.as_bytes();
    loop {
        if let Err(e) = io.stdout.write_all(bytes) {
            return Ok(classify_write_error(&e, io));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::yes_cmd;
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn default_y_with_repeat_limit() {
        let mut sc = ScratchCtx::new("yes_default");
        sc.env.set("WINUXCMD_YES_REPEAT_LIMIT", "3");
        let mut io = MemIo::new("");
        let rc = yes_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "y\ny\ny\n");
    }

    #[test]
    fn custom_args_joined_with_spaces() {
        let mut sc = ScratchCtx::new("yes_args");
        sc.env.set("WINUXCMD_YES_REPEAT_LIMIT", "2");
        let args = vec![OsString::from("hello"), OsString::from("world")];
        let mut io = MemIo::new("");
        let rc = yes_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "hello world\nhello world\n");
    }

    fn run(args: &[&str]) -> (u32, String, String) {
        let mut sc = ScratchCtx::new("yes_options");
        sc.env.set("WINUXCMD_YES_REPEAT_LIMIT", "1");
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = yes_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn short_h_is_rejected_like_gnu() {
        let (rc, out, err) = run(&["-h"]);
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "yes: invalid option -- 'h'\nTry 'yes --help' for more information.\n"
        );
    }

    #[test]
    fn gnu_version_precedes_invalid_option() {
        let (rc, out, err) = run(&["--version"]);
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert!(out.starts_with("yes (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by David MacKenzie.\n"));
        assert_eq!(run(&["--version", "--invalid"]), (rc, out, err));
    }

    #[test]
    fn gnu_help_precedes_invalid_option() {
        let (rc, out, err) = run(&["--help"]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("Usage: yes"));
        assert!(out.ends_with("info '(coreutils) yes invocation'\n"));
        assert!(!out.contains("Examples:"));
        assert!(err.is_empty());
        assert_eq!(run(&["--help", "--invalid"]), (rc, out, err));
    }
}
