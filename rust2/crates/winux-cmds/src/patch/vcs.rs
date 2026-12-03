//! `-g/--get`: fetch the file to patch from RCS or SCCS (GNU patch 2.7.6
//! `util.c` version_controller / version_get). The `co`, `rcsdiff` and
//! `get` programs are looked up on PATH and run directly, without a
//! shell. ClearCase and Perforce are not probed.

use std::path::Path;

use winux_core::{Ctx, Io};

use super::quote::{self, QuoteStyle};
use crate::childproc::{self, ChildResolve};
use crate::fsutil;

pub(super) struct Controlled {
    /// "RCS" or "SCCS".
    pub system: &'static str,
    program: &'static str,
    args: Vec<String>,
    /// The master file (SCCS reads it for the comparison).
    master: String,
}

impl Controlled {
    /// The command as diagnostics show it.
    pub fn command_text(&self) -> String {
        let mut text = self.program.to_string();
        for arg in &self.args {
            text.push(' ');
            text.push_str(&quote::quote(arg, QuoteStyle::Shell));
        }
        text
    }
}

fn split_dir(name: &str) -> (&str, &str) {
    match name.rfind(['/', '\\']) {
        Some(at) => (&name[..at], &name[at + 1..]),
        None => (".", name),
    }
}

/// Look for an RCS or SCCS master of `name`. `readonly` asks for a
/// checkout without a lock.
pub(super) fn controller(ctx: &Ctx, name: &str, readonly: bool) -> Option<Controlled> {
    let (dir, base) = split_dir(name);
    let exists = |candidate: &str| fsutil::resolve(ctx, candidate).exists();
    let operand = if name.starts_with('-') {
        format!("./{name}")
    } else {
        name.to_string()
    };

    for master in [
        format!("{dir}/RCS/{base},v"),
        format!("{dir}/RCS/{base}"),
        format!("{dir}/{base},v"),
    ] {
        if master != format!("{dir}/{base}") && exists(&master) {
            let mut args = Vec::new();
            if !readonly {
                args.push("-l".to_string());
            }
            args.push(operand);
            return Some(Controlled {
                system: "RCS",
                program: "co",
                args,
                master,
            });
        }
    }
    for master in [format!("{dir}/SCCS/s.{base}"), format!("{dir}/s.{base}")] {
        if exists(&master) {
            let mut args = Vec::new();
            if !readonly {
                args.push("-e".to_string());
            }
            args.push(master.clone());
            return Some(Controlled {
                system: "SCCS",
                program: "get",
                args,
                master,
            });
        }
    }
    None
}

fn run(ctx: &Ctx, program: &str, args: &[String]) -> Option<std::process::Output> {
    match childproc::resolve_child(program, ctx) {
        ChildResolve::Found(launch) => childproc::build_child_command(&launch, args, ctx)
            .stdin(std::process::Stdio::null())
            .output()
            .ok(),
        _ => None,
    }
}

/// Run the checkout command; false when it is missing or fails.
pub(super) fn fetch(ctx: &Ctx, io: &mut Io, controlled: &Controlled) -> bool {
    match run(ctx, controlled.program, &controlled.args) {
        Some(output) => {
            let _ = io.stdout.write_all(&output.stdout);
            let _ = io.stderr.write_all(&output.stderr);
            output.status.success()
        }
        None => {
            let _ = writeln!(
                io.stderr,
                "patch: {}: command not found",
                controlled.program
            );
            false
        }
    }
}

/// Whether the working file equals the default version in the master, so
/// that it is safe to check it out again with a lock.
pub(super) fn matches_default(ctx: &Ctx, controlled: &Controlled, name: &str) -> bool {
    if controlled.system == "RCS" {
        run(ctx, "rcsdiff", &[name.to_string()]).is_some_and(|o| o.status.success())
    } else {
        let args = ["-p".to_string(), controlled.master.clone()];
        let path = fsutil::resolve(ctx, name);
        run(ctx, "get", &args).is_some_and(|o| {
            o.status.success() && std::fs::read(Path::new(&path)).is_ok_and(|b| b == o.stdout)
        })
    }
}
