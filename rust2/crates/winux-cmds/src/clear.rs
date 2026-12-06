//! `clear` — ncurses-compatible terminal screen clearing for WinuxCmd 2.0 (#1488).

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('x'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('V'),
        long: "",
        takes_value: false,
    },
];

const CLEAR_HELP: &str = "\
Usage: clear [options]
Clear the terminal screen.

  -x    do not try to clear scrollback
  -V    print curses-version
      --help     display this help and exit
      --version  output version information and exit
";

pub fn clear_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("clear", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if p.has("help") {
        write!(io.stdout, "{CLEAR_HELP}")?;
        return Ok(0);
    }
    if p.has("V") || p.has("version") {
        writeln!(io.stdout, "ncurses 6.6.20251230")?;
        return Ok(0);
    }
    write!(io.stdout, "\x1b[H\x1b[2J")?;
    if !p.has("x") {
        write!(io.stdout, "\x1b[3J")?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn clear_default_and_no_scrollback() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("clear1");
        let ctx = sc.ctx();
        let r = super::clear_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(io.out(), "\x1b[H\x1b[2J\x1b[3J");

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["-x".into()];
        let r = super::clear_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(io.out(), "\x1b[H\x1b[2J");
    }

    #[test]
    fn clear_version_and_help() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("clear2");
        let ctx = sc.ctx();
        let args: Vec<OsString> = vec!["-V".into()];
        let r = super::clear_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(io.out().trim(), "ncurses 6.6.20251230");

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["--help".into()];
        let r = super::clear_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(io.out().contains("Usage: clear"));
    }
}
