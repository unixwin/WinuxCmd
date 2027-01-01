//! `users` — Linux utmp login names or the Windows session model.
//!
//! GNU users.c prints one login name per USER_PROCESS utmp entry, sorted,
//! space-separated on a single line; duplicate names are kept (one per
//! session). Windows has no utmp; the 1.x C++ applet reads the WTS session
//! table and falls back to the current interactive user when no session is
//! enumerable. This library form follows that model with the environment
//! face (USERNAME) as the session source: one name, sorted trivially.
//! When no user name is available Windows prints a bare newline. Linux
//! reads utmp and prints zero bytes when there are no logins.
//!
//! Operand behavior follows GNU users.c: at most one operand (the utmp
//! FILE). GNU 9.4 opens the file for reading and, when it cannot, simply
//! prints no entries (probed: `users nosuch123` prints zero bytes, rc 0
//! under WSL coreutils 9.4) — so the FILE operand never fails here either.
//! A second operand is `users: extra operand 'b'` plus try-help, rc 1.

use std::ffi::OsString;

use crate::argopt;
use winux_core::{usage_error, CmdResult, Ctx, Io};

pub fn users_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // getopt: unknown options are usage errors; --help/--version win.
    // users registers NO option in its own longopts — coreutils users.c has an
    // empty table and takes -v/--version and --help from the shared
    // coreutils longopts. argopt synthesizes that virtual pair itself and
    // appends it last, so the table here is deliberately empty.
    //
    // It used to register `short: Some('v'), long: "version"`. That was not
    // inert: once the dispatcher stopped consuming argv ahead of this body
    // (Item200, the product path), the first character of a *cluster* became
    // a real short option, so `users -v` started exiting 0 while GNU rejects
    // it ("users: invalid option -- 'v'", rc 1). Dropping the entry restores
    // that rejection and leaves `--version`/`--vers` resolving through the
    // virtual pair exactly as before (probed GNU 9.4: `users --v` and
    // `users --vers` print the version, `users -v` is invalid).
    let opts: [argopt::OptSpec; 0] = [];
    let p = match argopt::parse("users", args, &opts, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if p.has("help") || p.has("version") {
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
    #[cfg(target_os = "linux")]
    {
        let mut names: Vec<_> = crate::utmp::records(ctx, args.first())
            .filter(crate::utmp::Record::is_user)
            .map(|r| r.login().to_vec())
            .collect();
        names.sort_unstable();
        if !names.is_empty() {
            io.stdout.write_all(&names.join(&b' '))?;
            writeln!(io.stdout)?;
        }
        Ok(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        session_names(&args, io, ctx)
    }
}

#[cfg(not(target_os = "linux"))]
fn session_names(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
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

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn prints_the_current_user() {
        let mut env = MapEnv::new();
        env.set("USERNAME", "alice");
        let (r, out, _) = run_with(&env, &[]);
        assert_eq!((r, out.as_str()), (0, "alice\n"));
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn no_entries_prints_bare_newline() {
        let env = MapEnv::new();
        let (r, out, _) = run_with(&env, &[]);
        assert_eq!((r, out.as_str()), (0, "\n"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn utmp_sorts_logins_and_keeps_duplicate_sessions() {
        let mut sc = ScratchCtx::new("users-utmp");
        sc.env.set("USERNAME", "unrelated");
        let mixed = include_bytes!("../tests/data/ut-mixed");
        let mut data = mixed[6 * 384..].to_vec();
        data.extend(mixed);
        for (bytes, expected) in [(data.as_slice(), "alice bob bob\n"), (&mixed[..383], "")] {
            std::fs::write(sc.path("logins"), bytes).unwrap();
            let mut io = MemIo::new("");
            let status = super::users_cmd(&["logins".into()], &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(
                (status, io.out().as_str(), io.err().as_str()),
                (0, expected, "")
            );
        }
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

    // The UNDECLARED shape: users registers only `-v/--version` and takes its
    // `--help` from the shared virtual candidates, so the empty long name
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
