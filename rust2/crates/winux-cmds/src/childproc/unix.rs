//! Native argv and PATH resolution. Leave ELF and shebang interpretation to exec.
use super::{ChildLaunch, ChildResolve};
use std::path::PathBuf;
use std::process::Command;
use std::{ffi::CString, os::unix::ffi::OsStrExt};
use winux_core::Ctx;

pub fn resolve_child(name: &str, ctx: &Ctx) -> ChildResolve {
    if name.is_empty() {
        return ChildResolve::NotFound;
    }
    let mut denied = false;
    let mut probe = |path: PathBuf| {
        match std::fs::metadata(&path) {
            Ok(m) if m.is_file() => {
                let raw = CString::new(path.as_os_str().as_bytes()).ok()?;
                // SAFETY: raw is live for the call; check access with the launching identity.
                if unsafe {
                    libc::faccessat(libc::AT_FDCWD, raw.as_ptr(), libc::X_OK, libc::AT_EACCESS)
                } == 0
                {
                    Some(ChildResolve::Found(ChildLaunch::Image(
                        path.to_str()?.to_owned(),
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
    if name.contains('/') {
        if let Some(hit) = probe(ctx.cwd.join(name)) {
            return hit;
        }
    } else {
        let path = ctx
            .env
            .get("PATH")
            .unwrap_or_else(|| "/bin:/usr/bin".into());
        for dir in std::env::split_paths(&path) {
            if let Some(hit) = probe(ctx.cwd.join(dir).join(name)) {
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

pub fn build_child_command(launch: &ChildLaunch, args: &[String], ctx: &Ctx) -> Command {
    let mut cmd = match launch {
        ChildLaunch::Image(path) | ChildLaunch::Batch(path) => Command::new(path),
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
