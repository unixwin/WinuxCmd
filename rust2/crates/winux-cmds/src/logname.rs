//! `logname` — GNU coreutils semantics, ported for WinuxCmd 2.0 (#1488).
//!
//! GNU coreutils 9.4 (`src/logname.c`) resolution order:
//!
//! ```c
//! char *login = getlogin ();
//! if (login == NULL) {
//!   error (0, 0, _("no login name"));
//!   status = EXIT_FAILURE;
//! } else {
//!   puts (login);           /* stdout is line buffered: flush errors count */
//! }
//! ```
//!
//! So the login name comes from `getlogin()`, never from `$LOGNAME`. On
//! Linux `getlogin()` resolves the tty owner from utmp; when that fails
//! (container, CI, no controlling terminal) GNU exits **1** with
//! `logname: no login name` on stderr — probed 9.4 in WSL:
//! `LC_ALL=C.UTF-8 logname < /dev/null` → rc 1, and notably *without* the
//! "Try 'logname --help'" line (that line belongs to operand errors only).
//!
//! Windows has no utmp. The login name of the session is the account the
//! process token belongs to, which is what `GetUserNameW` reports
//! (`DOMAIN\user`, or just `user` when there is no domain), matching the
//! 1.x C++ applet. Both failure paths keep GNU's byte-exact messages and
//! statuses: `logname: no login name`, exit 1, and no try-help line; the
//! `puts()`/flush failure on stdout is also exit 1 with the errno text.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use crate::winsys;
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[];

const LOGNAME_HELP_BODY: &str = r#"Usage: logname [OPTION]
Print the user's login name.

      --help        display this help and exit
      --version     output version information and exit

"#;

/// Resolve the login name the way `getlogin()` would: the account of the
/// process token, empty names treated as "no login name" (GNU's
/// `getlogin()` returns NULL rather than an empty user).
fn login_name() -> Option<String> {
    winsys::imp::user_name().filter(|name| !name.is_empty())
}

pub fn logname_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // GNU getopt has no short options at all, so `-h` is `invalid option`
    // (the shared parser would otherwise read it as `--help`'s prefix).
    if args
        .iter()
        .any(|a| a == "-h" || a.to_string_lossy().starts_with("-h"))
    {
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
    match login_name() {
        // GNU: `puts (login)`, then the failure/close check. A write error
        // prints "<prog>: <errno text>" and exits 1.
        Some(name) => match writeln!(io.stdout, "{name}").and_then(|()| io.stdout.flush()) {
            Ok(()) => Ok(0),
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "logname: {}",
                    tr!(ctx, "common.error.write_error", "{e}", e = e)
                );
                Ok(1)
            }
        },
        // GNU: `error (EXIT_FAILURE, 0, _("no login name"));` — exit 1, and
        // unlike the operand path there is no emit_try_help here.
        None => {
            let _ = writeln!(
                io.stderr,
                "logname: {}",
                tr!(ctx, "logname.no_login_name", "no login name")
            );
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn logname_help_version_and_extra_operand() {
        let sc = ScratchCtx::new("logname-test");
        let ctx = sc.ctx();

        let mut io_help = MemIo::new("");
        let rc = logname_cmd(&[OsString::from("--help")], &mut io_help.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(io_help.out().starts_with("Usage: logname [OPTION]\n"));
        assert!(io_help.out().contains("Print the user's login name."));

        let mut io_ver = MemIo::new("");
        let rc = logname_cmd(&[OsString::from("--version")], &mut io_ver.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(io_ver.out().starts_with("logname "));

        let mut io_extra = MemIo::new("");
        let rc = logname_cmd(&[OsString::from("extra")], &mut io_extra.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(io_extra.out().is_empty());
        assert!(io_extra.err().contains("extra operand 'extra'"));
        assert!(io_extra.err().contains("Try 'logname --help'"));
    }

    #[test]
    fn logname_rejects_short_h() {
        let sc = ScratchCtx::new("logname-short-h");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let rc = logname_cmd(&[OsString::from("-h")], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(io.err().contains("invalid option -- 'h'"));
        assert!(io.err().contains("Try 'logname --help'"));
    }

    #[test]
    fn logname_prints_login_name_without_trailing_noise() {
        // The only guaranteed contract on every host: either the account
        // name plus a newline, or GNU's `no login name` diagnostic with
        // GNU's status 1 (coreutils 9.4 src/logname.c: error (EXIT_FAILURE)).
        let sc = ScratchCtx::new("logname-plain");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let rc = logname_cmd(&[], &mut io.split(), &ctx).unwrap();
        match login_name() {
            Some(name) => {
                assert_eq!(rc, 0);
                assert_eq!(io.out(), format!("{name}\n"));
                assert!(io.err().is_empty());
            }
            None => {
                assert_eq!(rc, 1);
                assert!(io.out().is_empty());
                assert_eq!(io.err(), "logname: no login name\n");
                // GNU: no try-help line on this path (operands only).
                assert!(!io.err().contains("Try 'logname --help'"));
            }
        }
    }

    #[test]
    fn logname_ignores_logname_env() {
        // getlogin() never consults $LOGNAME: setting it must not change
        // the output (GNU oracle: LOGNAME=bob logname still prints root).
        let mut sc = ScratchCtx::new("logname-env");
        sc.env.set("LOGNAME", "definitely-not-the-login-name");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let rc = logname_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(!io.out().contains("definitely-not-the-login-name"));
    }

    #[test]
    fn logname_rejects_unknown_options_with_status_1() {
        // usage_status must be 1: getopt errors are EXIT_FAILURE even
        // though --help/--version themselves exit 0.
        let sc = ScratchCtx::new("logname-bogus");
        let ctx = sc.ctx();

        let mut io_long = MemIo::new("");
        let rc = logname_cmd(&[OsString::from("--bogus")], &mut io_long.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(io_long.err().contains("unrecognized option '--bogus'"));
        assert!(io_long.err().contains("Try 'logname --help'"));

        let mut io_short = MemIo::new("");
        let rc = logname_cmd(&[OsString::from("-z")], &mut io_short.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(io_short.err().contains("invalid option -- 'z'"));
    }

    #[test]
    fn logname_dashdash_takes_no_operand() {
        let sc = ScratchCtx::new("logname-dashdash");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let rc = logname_cmd(&[OsString::from("--")], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(io.err().is_empty());
    }
}
