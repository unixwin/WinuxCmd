//! `users` — GNU coreutils users semantics on the Windows value model.
//!
//! GNU users.c prints one login name per USER_PROCESS utmp entry, sorted,
//! space-separated on a single line; duplicate names are kept (one per
//! session). Windows has no utmp; the 1.x C++ applet reads the WTS session
//! table and falls back to the current interactive user when no session is
//! enumerable. This library form follows that model with the environment
//! face (USERNAME) as the session source: one name, sorted trivially.
//! When the environment carries no user name, GNU's no-entries output (a
//! bare newline) is printed.
//!
//! Operand behavior follows GNU users.c: at most one operand (the utmp
//! FILE). GNU 9.4 opens the file for reading and, when it cannot, simply
//! prints no entries (probed: `users nosuch123` prints zero bytes, rc 0
//! under WSL coreutils 9.4) — so the FILE operand never fails here either.
//! A second operand is `users: extra operand 'b'` plus try-help, rc 1.

use std::ffi::OsString;
use std::io::Write;

use crate::{argopt, gnuhelp};
use winux_core::{usage_error, CmdResult, Ctx, Io};

const HELP: &str = "Usage: users [OPTION]... [FILE]
Output who is currently logged in according to FILE.
If FILE is not specified, use /var/run/utmp.  /var/log/wtmp as FILE is common.

      --help        display this help and exit
      --version     output version information and exit

";

pub fn users_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // GNU users has no short options. argopt supplies --help and --version
    // (including unique prefixes) without registering -h or -v as aliases.
    let opts = [argopt::H_REJECT_SPEC];
    let p = match argopt::parse("users", args, &opts, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(status) = argopt::rejected_short_h(ctx, io, "users", &p, 1) {
        return Ok(status);
    }
    if p.has("help") {
        write!(
            io.stdout,
            "{}{}",
            winux_core::i18n::text(ctx, "command.users.help", HELP),
            gnuhelp::footer("users", "users invocation")
        )?;
        return Ok(0);
    }
    if p.has("version") {
        write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("users", "Joseph Arceneaux and David MacKenzie")
        )?;
        return Ok(0);
    }
    let args: Vec<OsString> = p.positionals.clone();
    if args.len() > 1 {
        let _ = usage_error(
            ctx,
            io,
            "users",
            &crate::messages::extra_operand(ctx, &args[1].to_string_lossy()),
        );
        return Ok(1);
    }
    // The FILE operand replaces utmp on this platform: its records are not
    // parsed, and an unreadable file yields zero entries (GNU 9.4 probed).

    if let Some(file) = args.first() {
        let path = crate::fsutil::resolve(ctx, file);
        if !path.is_file() || std::fs::File::open(path).is_err() {
            return Ok(0);
        }
    }

    let mut names: Vec<String> = Vec::new();
    if let Some(user) = ctx.env.get("USERNAME") {
        let user = user.to_string_lossy().into_owned();
        if !user.is_empty() {
            names.push(user);
        }
    }
    names.sort();

    writeln!(io.stdout, "{}", names.join(" "))?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn scratch(tag: &str) -> winux_core::test_support::ScratchCtx {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        winux_core::test_support::ScratchCtx::new(&format!("{}-{}", tag, n))
    }
    use winux_core::test_support::{MemIo, ScratchCtx};
    use winux_core::Ctx;
    use winux_core::MapEnv;

    fn run_with(env: &MapEnv, args: &[&str]) -> (u32, String, String) {
        let mut io = MemIo::new("");
        let sc = scratch("users");
        let ctx = Ctx::new(sc.dir.clone(), env);
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = super::users_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn short_h_is_rejected_like_gnu() {
        let (rc, out, err) = run_with(&MapEnv::new(), &["-h"]);
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "users: invalid option -- 'h'\nTry 'users --help' for more information.\n"
        );
    }

    #[test]
    fn gnu_help_precedes_invalid_option() {
        let env = MapEnv::new();
        let (rc, out, err) = run_with(&env, &["--help"]);
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert!(out.starts_with("Usage: users [OPTION]... [FILE]\n"));
        assert!(out.contains("use /var/run/utmp.  /var/log/wtmp as FILE is common.\n"));
        assert!(out.ends_with("info '(coreutils) users invocation'\n"));
        assert_eq!(run_with(&env, &["--help", "--invalid"]), (rc, out, err));
    }

    #[test]
    fn gnu_version_precedes_invalid_option() {
        let (rc, out, err) = run_with(&MapEnv::new(), &["--version"]);
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert!(out.starts_with("users (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by Joseph Arceneaux and David MacKenzie.\n"));
        assert_eq!(
            run_with(&MapEnv::new(), &["--version", "--invalid"]),
            (rc, out, err)
        );
    }

    #[test]
    fn prints_the_current_user() {
        let mut env = MapEnv::new();
        env.set("USERNAME", "alice");
        let (r, out, _) = run_with(&env, &[]);
        assert_eq!((r, out.as_str()), (0, "alice\n"));
    }

    #[test]
    fn no_entries_prints_bare_newline() {
        let env = MapEnv::new();
        let (r, out, _) = run_with(&env, &[]);
        assert_eq!((r, out.as_str()), (0, "\n"));
    }

    #[test]
    fn missing_file_does_not_report_current_session() {
        let mut env = MapEnv::new();
        env.set("USERNAME", "alice");
        assert_eq!(
            run_with(&env, &["missing"]),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn extra_operand_is_error() {
        let mut env = MapEnv::new();
        env.set("USERNAME", "alice");
        let (r, _, err) = run_with(&env, &["a", "b"]);
        assert_eq!(r, 1);
        assert!(err.contains("users: extra operand 'b'"));
        assert!(err.contains("Try 'users --help' for more information."));
    }

    // Both long options are virtual candidates, so the empty long name
    // (`--=`) has to be judged against that synthesized pair too. GNU 9.4
    // prints both members once each and nothing else. If the virtual help
    // were dropped the list would lose '--help'; if it were synthesized
    // twice it would be repeated.
    #[test]
    fn empty_long_name_lists_the_virtual_help_once_r9c() {
        let env = MapEnv::new();
        let (r, _, err) = run_with(&env, &["--=v"]);
        assert_eq!(r, 1);
        assert_eq!(
            err,
            "users: option '--=v' is ambiguous; possibilities: \
             '--help' '--version'\n\
             Try 'users --help' for more information.\n"
        );
        assert_eq!(err.matches("'--version'").count(), 1, "{err:?}");
        assert_eq!(err.matches("'--help'").count(), 1, "{err:?}");

        // The bare empty name is the same judgement without a value suffix.
        let (r, _, err) = run_with(&env, &["--="]);
        assert_eq!(r, 1);
        assert!(
            err.starts_with("users: option '--=' is ambiguous; possibilities: "),
            "{err:?}"
        );
        assert!(err.contains("'--help' '--version'\n"), "{err:?}");
        assert_eq!(err.matches("'--version'").count(), 1, "{err:?}");
    }

    // The virtual pair supplies the LONG spellings only. users has no -v, so
    // a bare `-v` is an unknown short option and exits 1 (probed GNU 9.4),
    // while `--v`/`--vers` are unambiguous prefixes of --version and print
    // the block. This is the half that a registered `short: 'v'` entry used
    // to break once the dispatcher stopped pre-consuming argv.
    #[test]
    fn short_v_is_not_a_version_short_r9c() {
        let mut env = MapEnv::new();
        env.set("USERNAME", "alice");
        let (r, out, err) = run_with(&env, &["-v"]);
        assert_eq!(r, 1, "{out:?} {err:?}");
        assert!(err.contains("users: invalid option -- 'v'"), "{err:?}");
    }
}
