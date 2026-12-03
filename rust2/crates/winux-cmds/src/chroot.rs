//! `chroot` — GNU coreutils compatibility placeholder for WinuxCmd 2.0 (#1488).

use std::ffi::OsString;
use std::path::PathBuf;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('g'), long: "groups", takes_value: true },
    OptSpec { short: Some('u'), long: "userspec", takes_value: true },
    OptSpec { short: None, long: "skip-chdir", takes_value: false },
];

const CHROOT_HELP_BODY: &str = "\
Usage: chroot [OPTION] NEWROOT [COMMAND [ARG]...]
Run COMMAND with root directory set to NEWROOT.

  -g, --groups=G_LIST        specify supplementary groups as g1,g2,..,gN
  -u, --userspec=USER:GROUP  specify user and group (ID or name) to use
      --skip-chdir           do not change working directory to '/'
      --help        display this help and exit
      --version     output version information and exit

";

pub fn chroot_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("chroot", args, OPTS, io, ctx, 125) {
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
                    CHROOT_HELP_BODY,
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
        writeln!(io.stderr, "chroot: missing operand")?;
        writeln!(io.stderr, "Try 'chroot --help' for more information.")?;
        return Ok(125);
    };

    let newroot_raw = first.to_string_lossy();
    let normalized = crate::canon::prepare_operand(ctx, &newroot_raw);
    let candidate = PathBuf::from(&normalized);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        ctx.cwd.join(candidate)
    };

    if !resolved.is_dir() {
        writeln!(
            io.stderr,
            "chroot: cannot change root directory to '{newroot_raw}': no such directory"
        )?;
        return Ok(125);
    }

    writeln!(
        io.stderr,
        "chroot: changing the root directory is not supported on Windows"
    )?;
    Ok(125)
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
        assert!(io.err().contains("no such directory"));
    }

    #[test]
    fn existing_dir_reports_unsupported_and_returns_125() {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("chroot2");
        let jail = sc.dir.join("jail");
        std::fs::create_dir_all(&jail).unwrap();
        let ctx = sc.ctx();
        let args: Vec<OsString> = vec!["--skip-chdir".into(), jail.into_os_string()];
        let r = super::chroot_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 125);
        assert!(io.err().contains("not supported on Windows"));
    }
}
