//! `chroot` — GNU coreutils chroot.c (9.4) surface on Windows, ported for
//! WinuxCmd 2.0 (#1488).
//!
//! Option surface, diagnostics and exit status follow the WSL coreutils 9.4
//! oracle byte-for-byte (`rust2/gate/cases/chroot.tsv`):
//!
//! * GNU 9.4 declares NO short options for chroot (`chroot -g x jail` ->
//!   `invalid option -- 'g'`, rc 125); `--groups`, `--userspec` and
//!   `--skip-chdir` are long-only, and a bare `-h` is
//!   `invalid option -- 'h'` rather than `--help` ([`argopt::H_REJECT_SPEC`]).
//! * Every chroot *own* error exits 125 (`EXIT_CANCELED`), the status the
//!   `argopt` usage errors already use: missing operand, unrecognized
//!   option, missing option argument, non-directory NEWROOT.
//! * NEWROOT diagnostics carry the errno text, not one lumped message:
//!   a nonexistent path is `No such file or directory`, a regular file is
//!   `Not a directory` (probed 2026-12-05, coreutils 9.4).
//! * The `--help` body is the GNU 9.4 text (second usage line, the
//!   `"$SHELL" -i` paragraph, the 125/126/127 `Exit status:` block) plus one
//!   WinuxCmd disclosure paragraph: Windows has no safe POSIX chroot
//!   equivalent, so the port validates the whole GNU command line and then
//!   always refuses with 125 instead of degrading into a fake chroot.
//!   That single extra paragraph is why the gate's `--help`/`--version`
//!   rows are `win` (Rust vs the 1.x C++ dispatcher), not `strict`.
//!
//! Diagnostics and the help body go through the [`tr!`] seam so a locale
//! catalog can translate them; the English fallbacks are the GNU strings.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

/// GNU 9.4 `chroot --help`, captured under WSL coreutils 9.4 (C.UTF-8).
/// Long-only options and the extra usage/paragraph/status lines are the
/// R3 fidelity items; the trailing `WinuxCmd note:` paragraph is the
/// placeholder disclosure (R5) and the only added text.
const CHROOT_HELP_BODY: &str = r#"Usage: chroot [OPTION] NEWROOT [COMMAND [ARG]...]
  or:  chroot OPTION
Run COMMAND with root directory set to NEWROOT.

      --groups=G_LIST        specify supplementary groups as g1,g2,..,gN
      --userspec=USER:GROUP  specify user and group (ID or name) to use
      --skip-chdir           do not change working directory to '/'
      --help        display this help and exit
      --version     output version information and exit

If no command is given, run '"$SHELL" -i' (default: '/bin/sh -i').

Exit status:
  125  if the chroot command itself fails
  126  if COMMAND is found but cannot be invoked
  127  if COMMAND cannot be found
  -    the exit status of COMMAND otherwise

WinuxCmd note: Windows has no safe POSIX chroot equivalent. This command
accepts the GNU command line surface above, then always reports that the
root directory cannot be changed and exits 125.
"#;

/// chroot's own failures use `EXIT_CANCELED` (chroot.c `EXIT_CANCELED`),
/// so the shared option parser reports usage errors with the same status.
const USAGE_STATUS: u32 = 125;

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: None,
        long: "groups",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "userspec",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "skip-chdir",
        takes_value: false,
    },
    // GNU chroot has no -h: reject a bare -h exactly as getopt_long does.
    argopt::H_REJECT_SPEC,
];

pub fn chroot_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("chroot", args, OPTS, io, ctx, USAGE_STATUS) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(status) = argopt::rejected_short_h(ctx, io, "chroot", &p, USAGE_STATUS) {
        return Ok(status);
    }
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
                    winux_core::i18n::text(ctx, "command.chroot.help", CHROOT_HELP_BODY),
                    gnuhelp::footer("chroot", "chroot invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("chroot", "Roland McGrath")
                )?;
                0
            }
        });
    }

    let Some(first) = p.positionals.first() else {
        // GNU: "chroot: missing operand" + the try-help line, rc 125.
        usage_error(ctx, io, "chroot", &crate::messages::missing_operand(ctx))?;
        return Ok(USAGE_STATUS);
    };

    let newroot_raw = first.to_string_lossy();

    // chroot.c validates the --skip-chdir/NEWROOT pair with a literal
    // string compare BEFORE it touches the filesystem, so
    // `chroot --skip-chdir no_such_dir` reports the option error rather
    // than ENOENT (probed GNU 9.4).
    if p.has("skip-chdir") && &*newroot_raw != "/" {
        writeln!(
            io.stderr,
            "chroot: {}",
            tr!(
                ctx,
                "command.chroot.error.skip_chdir_requires_root",
                "option --skip-chdir only permitted if NEWROOT is old '/'"
            )
        )?;
        writeln!(io.stderr, "{}", winux_core::try_help(ctx, "chroot"))?;
        return Ok(USAGE_STATUS);
    }

    let normalized = crate::canon::prepare_operand(ctx, &newroot_raw);
    let candidate = PathBuf::from(&normalized);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        ctx.cwd.join(candidate)
    };

    // chroot.c chroot_main: the NEWROOT probe reports the errno, so a
    // missing path and a non-directory path are distinct messages. An
    // EMPTY operand is ENOENT in GNU (`chdir("")`), while joining "" onto
    // the cwd would resolve to the cwd itself and look like a directory.
    let reason = if normalized.is_empty() {
        Some(tr!(
            ctx,
            "common.error.no_such_file",
            "No such file or directory"
        ))
    } else {
        match std::fs::metadata(&resolved) {
            Ok(meta) if meta.is_dir() => None,
            Ok(_) => Some(tr!(
                ctx,
                "command.chroot.error.not_a_directory",
                "Not a directory"
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(tr!(
                ctx,
                "common.error.no_such_file",
                "No such file or directory"
            )),
            Err(e) => Some(crate::fsutil::reason(&e).to_string()),
        }
    };
    if let Some(reason) = reason {
        writeln!(
            io.stderr,
            "chroot: {}",
            tr!(
                ctx,
                "command.chroot.error.cannot_change_root",
                "cannot change root directory to '{newroot}': {reason}",
                newroot = &*newroot_raw,
                reason = &reason
            )
        )?;
        return Ok(USAGE_STATUS);
    }

    writeln!(
        io.stderr,
        "chroot: {}",
        tr!(
            ctx,
            "command.chroot.error.unsupported",
            "changing the root directory is not supported on Windows"
        )
    )?;
    Ok(USAGE_STATUS)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn missing_operand_and_missing_dir_return_125() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("chroot1");
        let ctx = sc.ctx();
        let r = super::chroot_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 125);
        assert!(io.err().contains("missing operand"));

        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["nonexistent_jail_dir".into()];
        let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 125);
        // GNU 9.4 (probed): the ENOENT text, not "no such directory".
        assert!(
            io.err().contains(
                "chroot: cannot change root directory to 'nonexistent_jail_dir': \
                 No such file or directory"
            ),
            "{}",
            io.err()
        );
    }

    #[test]
    fn non_directory_newroot_reports_not_a_directory() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("chroot-file");
        std::fs::write(sc.dir.join("reg"), b"x").unwrap();
        let ctx = sc.ctx();
        let args: Vec<OsString> = vec!["reg".into()];
        let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 125);
        assert!(
            io.err()
                .contains("chroot: cannot change root directory to 'reg': Not a directory"),
            "{}",
            io.err()
        );
    }

    #[test]
    fn existing_dir_reports_unsupported_and_returns_125() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("chroot2");
        let jail = sc.dir.join("jail");
        std::fs::create_dir_all(&jail).unwrap();
        let ctx = sc.ctx();
        let args: Vec<OsString> = vec![jail.into_os_string()];
        let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 125);
        assert!(io.err().contains("not supported on Windows"));
    }

    #[test]
    fn skip_chdir_outside_slash_is_an_option_error() {
        // probed GNU 9.4: the pair is rejected before the filesystem probe,
        // so even a nonexistent NEWROOT reports the option message.
        let sc = ScratchCtx::new("chroot-skipchdir");
        std::fs::create_dir_all(sc.dir.join("jail")).unwrap();
        let ctx = sc.ctx();
        for newroot in ["jail", "no_such_jail"] {
            let mut io = MemIo::new("");
            let args: Vec<OsString> = vec!["--skip-chdir".into(), newroot.into()];
            let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(r, 125, "{newroot}");
            assert!(
                io.err()
                    .contains("chroot: option --skip-chdir only permitted if NEWROOT is old '/'"),
                "{newroot}: {}",
                io.err()
            );
            assert!(
                io.err()
                    .contains("Try 'chroot --help' for more information."),
                "{newroot}: {}",
                io.err()
            );
        }
    }

    #[test]
    fn empty_newroot_is_enoent_not_the_cwd() {
        // GNU chdir("") -> ENOENT; joining "" onto the cwd must not make it
        // look like a directory.
        let sc = ScratchCtx::new("chroot-empty");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec![OsString::from("")];
        let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 125);
        assert!(
            io.err()
                .contains("chroot: cannot change root directory to '': No such file or directory"),
            "{}",
            io.err()
        );
    }

    #[test]
    fn gnu_has_no_short_options() {
        // probed GNU 9.4: `chroot -g x jail` / `-u u:g jail` / `-h` are all
        // "invalid option -- 'x'" rc 125 (the C++ meta listed -g/-u as
        // [DIFFERS]; the port follows the oracle).
        let sc = ScratchCtx::new("chroot-short");
        let ctx = sc.ctx();
        for bad in ["-g", "-u", "-h"] {
            let mut io = MemIo::new("");
            let args: Vec<OsString> = vec![bad.into(), "x".into()];
            let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(r, 125, "{bad}");
            assert!(
                io.err()
                    .contains(&format!("invalid option -- '{}'", &bad[1..])),
                "{bad}: {}",
                io.err()
            );
        }
    }

    #[test]
    fn help_body_carries_the_gnu_924_sections_and_the_disclosure() {
        let sc = ScratchCtx::new("chroot-help");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["--help".into()];
        let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        let out = io.out();
        for needle in [
            "  or:  chroot OPTION\n",
            "If no command is given, run '\"$SHELL\" -i' (default: '/bin/sh -i').\n",
            "Exit status:\n",
            "  125  if the chroot command itself fails\n",
            "  126  if COMMAND is found but cannot be invoked\n",
            "  127  if COMMAND cannot be found\n",
            "  -    the exit status of COMMAND otherwise\n",
            "WinuxCmd note:",
            "info '(coreutils) chroot invocation'\n",
        ] {
            assert!(out.contains(needle), "missing {needle:?} in:\n{out}");
        }
        // GNU 9.4 has no short chroot options; the help must not invent them.
        assert!(!out.contains("-g, --groups"), "{out}");
        assert!(!out.contains("-u, --userspec"), "{out}");
    }
}
