//! `logname` — GNU coreutils semantics (probed against coreutils 9.4).
//!
//! Prints the user's login name and a newline; takes no options beyond
//! --help/--version (both rc 0). Any operand is
//! `logname: extra operand 'X'` + usage on stderr, rc 1 (WinuxCmd #1215
//! parity). An unrecognized option is rc 1, not rc 2.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use crate::winsys;
use winux_core::{usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[];

const LOGNAME_HELP_BODY: &str = r#"Usage: logname [OPTION]...
Print the user's login name.

      --help        display this help and exit
      --version     output version information and exit

"#;

pub fn logname_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    if args.iter().any(|a| a.to_string_lossy() == "-h") {
        let _ = usage_error(ctx, io, "logname", &argopt::invalid_option(ctx, "h"));
        return Ok(1);
    }
    let p = match argopt::parse("logname", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    LOGNAME_HELP_BODY,
                    gnuhelp::footer("logname", "logname invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("logname", "FIXME: unknown")
                )?;
                0
            }
        });
    }
    if let Some(first) = p.positionals.first() {
        let shown = first.to_string_lossy().into_owned();
        let _ = usage_error(
            ctx,
            io,
            "logname",
            &crate::messages::extra_operand(ctx, &shown),
        );
        return Ok(1);
    }
    match winsys::imp::user_name() {
        Some(name) => {
            writeln!(io.stdout, "{name}")?;
            Ok(0)
        }
        None => {
            writeln!(io.stderr, "logname: no login name")?;
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn prints_nonempty_login_name() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("logname1");
        let ctx = sc.ctx();
        let r = super::logname_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(!io.out().trim().is_empty());
        assert!(io.err().is_empty());
    }

    #[test]
    fn extra_operand_rc1() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("logname2");
        let ctx = sc.ctx();
        let args: Vec<OsString> = vec!["extra".into()];
        let r = super::logname_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(io.out().is_empty());
        assert!(io.err().contains("extra operand 'extra'"));
        assert!(io.err().contains("Try 'logname --help'"));
    }

    #[test]
    fn unknown_option_rc1_and_help_version() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("logname3");
        let ctx = sc.ctx();
        let args: Vec<OsString> = vec!["-h".into()];
        let r = super::logname_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["--help".into()];
        let r = super::logname_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(io.out().contains("Usage: logname"));

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["--version".into()];
        let r = super::logname_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(io.out().contains("logname (GNU coreutils) 9.4"));
    }
}
