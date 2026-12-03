//! `reset` — ncurses-compatible terminal reset for WinuxCmd 2.0 (#1488).

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('I'), long: "", takes_value: false },
    OptSpec { short: Some('c'), long: "", takes_value: false },
    OptSpec { short: Some('e'), long: "", takes_value: true },
    OptSpec { short: Some('i'), long: "", takes_value: true },
    OptSpec { short: Some('k'), long: "", takes_value: true },
    OptSpec { short: Some('m'), long: "", takes_value: true },
    OptSpec { short: Some('q'), long: "", takes_value: false },
    OptSpec { short: Some('Q'), long: "", takes_value: false },
    OptSpec { short: Some('r'), long: "", takes_value: false },
    OptSpec { short: Some('s'), long: "", takes_value: false },
    OptSpec { short: Some('V'), long: "", takes_value: false },
    OptSpec { short: Some('w'), long: "", takes_value: false },
];

const RESET_HELP: &str = "\
Usage: reset [options] [terminal]
Reset terminal to its default state.

  -I    do not send initialization strings
  -q    display term only, do no changes
  -Q    do not output control key settings
  -r    display term on stderr
  -s    output TERM set command
  -V    print curses-version
      --help     display this help and exit
      --version  output version information and exit
";

pub fn reset_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("reset", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if p.has("help") {
        write!(io.stdout, "{RESET_HELP}")?;
        return Ok(0);
    }
    if p.has("V") || p.has("version") {
        writeln!(io.stdout, "ncurses 6.6.20251230")?;
        return Ok(0);
    }

    let term = if let Some(first) = p.positionals.first() {
        first.to_string_lossy().into_owned()
    } else if let Some(env_term) = ctx.env.get("TERM") {
        env_term.to_string_lossy().into_owned()
    } else {
        "xterm".to_string()
    };

    if p.has("q") {
        writeln!(io.stdout, "{term}")?;
        return Ok(0);
    }

    // GNU tset/reset aims reset strings at stderr so stdout stays clean for -q / -s.
    write!(io.stderr, "\x1bc")?;
    if p.has("I") {
        write!(io.stderr, "\x1b[?25h\x1b[0m")?;
    }
    if p.has("r") {
        writeln!(io.stderr, "Terminal type is {term}.")?;
    }
    if p.has("s") {
        let is_csh = ctx
            .env
            .get("SHELL")
            .map(|s| s.to_string_lossy().ends_with("csh"))
            .unwrap_or(false);
        if is_csh {
            writeln!(io.stdout, "set noglob;")?;
            writeln!(io.stdout, "setenv TERM {term};")?;
            writeln!(io.stdout, "unset noglob;")?;
        } else {
            writeln!(io.stdout, "TERM={term};")?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};
    use winux_core::{Ctx, MapEnv};

    #[test]
    fn reset_quiet_and_shell_output() {
        let sc = ScratchCtx::new("reset1");
        let mut env = MapEnv::new();
        env.set("TERM", "vt100");
        let ctx = Ctx::new(sc.dir.clone(), &env);

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["-q".into()];
        assert_eq!(super::reset_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.out().trim(), "vt100");
        assert!(io.err().is_empty());

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["-s".into(), "-r".into(), "xterm-256color".into()];
        assert_eq!(super::reset_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.out().trim(), "TERM=xterm-256color;");
        assert!(io.err().contains("\x1bc"));
        assert!(io.err().contains("Terminal type is xterm-256color."));
    }

    #[test]
    fn reset_csh_shell_output() {
        let sc = ScratchCtx::new("reset2");
        let mut env = MapEnv::new();
        env.set("SHELL", "/bin/tcsh");
        env.set("TERM", "xterm");
        let ctx = Ctx::new(sc.dir.clone(), &env);

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["-s".into()];
        assert_eq!(super::reset_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(
            io.out(),
            "set noglob;\nsetenv TERM xterm;\nunset noglob;\n"
        );
    }
}
