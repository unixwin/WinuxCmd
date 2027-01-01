//! Native argv and PATH resolution. Leave ELF and shebang interpretation to exec.
use super::{ChildLaunch, ChildResolve};
use std::path::PathBuf;
use std::process::Command;
use std::{ffi::CString, os::unix::ffi::OsStrExt};
use winux_core::Ctx;

pub fn resolve_child(name: impl AsRef<std::ffi::OsStr>, ctx: &Ctx) -> ChildResolve {
    let name = name.as_ref();
    if name.is_empty() {
        return ChildResolve::NotFound;
    }
    let mut denied = false;
    let mut probe = |candidate: PathBuf| {
        let path = ctx.cwd.join(&candidate);
        match std::fs::metadata(&path) {
            Ok(m) if m.is_file() => {
                let raw = CString::new(path.as_os_str().as_bytes()).ok()?;
                // SAFETY: raw is live for the call; check access with the launching identity.
                if unsafe {
                    libc::faccessat(libc::AT_FDCWD, raw.as_ptr(), libc::X_OK, libc::AT_EACCESS)
                } == 0
                {
                    // Command chdirs before exec. Keep relative executable names
                    // relative: a shebang interpreter must be able to reopen the
                    // script after an anchored cwd descriptor closes on exec.
                    Some(ChildResolve::Found(ChildLaunch::Image(
                        if candidate.is_absolute() {
                            candidate
                        } else {
                            PathBuf::from(".").join(candidate)
                        },
                    )))
                } else {
                    denied = true;
                    None
                }
            }
            Ok(_) => {
                denied = true;
                None
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                denied = true;
                None
            }
            Err(_) => None,
        }
    };
    if name.as_bytes().contains(&b'/') {
        if let Some(hit) = probe(PathBuf::from(name)) {
            return hit;
        }
    } else {
        let path = ctx
            .env
            .get("PATH")
            .unwrap_or_else(|| "/bin:/usr/bin".into());
        for dir in std::env::split_paths(&path) {
            if let Some(hit) = probe(dir.join(name)) {
                return hit;
            }
        }
    }
    if denied {
        ChildResolve::NotExecutable
    } else {
        ChildResolve::NotFound
    }
}

pub fn build_child_command(
    launch: &ChildLaunch,
    args: &[impl AsRef<std::ffi::OsStr>],
    ctx: &Ctx,
) -> Command {
    let mut cmd = match launch {
        ChildLaunch::Image(path) => Command::new(path),
        ChildLaunch::Batch(path) => Command::new(path),
        ChildLaunch::Script { argv } => {
            let mut cmd = Command::new(argv.first().map_or("", String::as_str));
            cmd.args(argv.iter().skip(1));
            cmd
        }
    };
    cmd.args(args)
        .current_dir(&ctx.cwd)
        .env_clear()
        .envs(ctx.env.entries());
    cmd
}
