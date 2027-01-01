//! `yes` — output a string repeatedly until killed (`#1488`).
//!
//! Ported from `src/commands/yes.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::io::{ErrorKind, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, gnuhelp};

const OPTS: &[OptSpec] = &[];

const HELP: &str = "\
Usage: yes [STRING]...
  or:  yes OPTION
Repeatedly output a line with all specified STRING(s), or 'y'.

      --help        display this help and exit
      --version     output version information and exit

";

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

fn classify_write_error(err: std::io::Error, io: &mut Io) -> CmdResult {
    if err.kind() == ErrorKind::BrokenPipe {
        // Unix process pipes raise SIGPIPE. An injected writer can still
        // report BrokenPipe without a signal, so propagate it to the host.
        #[cfg(unix)]
        return Err(err.into());
        #[cfg(not(unix))]
        return Ok(winux_core::SIGPIPE_STATUS);
    }
    let _ = writeln!(io.stderr, "yes: standard output: {}", fsutil::reason(&err));
    Ok(1)
}

pub fn yes_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    #[cfg(unix)]
    ctx.host.use_default_sigpipe()?;

    let parsed = match argopt::parse("yes", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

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
            gnuhelp::coreutils_version("yes", "WinuxCmd")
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
                return classify_write_error(e, io);
            }
        }
        return Ok(0);
    }

    let block = repeated_block(&output);
    let bytes = block.as_bytes();
    loop {
        if let Err(e) = io.stdout.write_all(bytes) {
            return classify_write_error(e, io);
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

    #[test]
    fn help_and_version() {
        let sc = ScratchCtx::new("yes_help");
        let mut io = MemIo::new("");
        let rc = yes_cmd(&[OsString::from("--help")], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().starts_with("Usage: yes"));
        assert!(io.out().ends_with("info '(coreutils) yes invocation'\n"));
        assert!(!io.out().contains("Examples:"));
        assert!(io.err().is_empty());
    }
}
