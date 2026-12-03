//! `ps` - procps-ng 4.0.4 semantics on the Windows process table (#1488,
//! WinuxCmd #1965).
//!
//! The upstream command surface is implemented as upstream has it: the
//! SysV/BSD/GNU option parser with its BSD retry pass (parse.rs), every
//! format specifier, macro, AIX descriptor and sort key (format.rs), the
//! selection table, forest, thread rows and column layout engine
//! (output.rs), the six-section help and the `ps from procps-ng 4.0.4`
//! version (help.rs). Windows facts are mapped onto the Linux columns in
//! collect.rs (consoles are the ttys, console process groups the pgids,
//! thread KTHREAD states the STAT letters, priority classes the nice
//! values); Linux-only facts render "-", as upstream does when a value is
//! unavailable.
//!
//! WinuxCmd extension kept from niubash#993 S5: `-W`/`--windows` lists
//! every Windows process in the Cygwin/Git-Bash face
//! (PID PPID PGID WINPID TTY UID STIME COMMAND) unless a format is given.
//!
//! `std`-only + Win32 FFI (winproc.rs) on Windows, explicit `Io`/`Ctx`,
//! zero globals.

mod collect;
mod format;
mod help;
pub(crate) mod model;
mod output;
mod parse;
#[cfg(test)]
mod tests;

use std::ffi::OsString;

use parse::{Env, Outcome, Resolver};
use winux_core::{i18n, tr, CmdResult, Ctx, Io};

/// The usage block printed after a parse error (do_help(NULL, EXIT_FAILURE)).
fn usage_error(ctx: &Ctx, io: &mut Io, msg: &str) -> CmdResult {
    let text = tr!(
        ctx,
        "command.ps.error.prefix",
        "error: {message}",
        message = localize(ctx, msg)
    );
    writeln!(io.stderr, "{text}")?;
    write!(
        io.stderr,
        "{}",
        help::help_text(ctx, parse::Section::Default)
    )?;
    Ok(1)
}

/// The catalog face of a parser diagnostic (upstream wording as fallback).
fn localize(ctx: &Ctx, msg: &str) -> String {
    if let Some(x) = msg.strip_prefix("the option is exclusive: ") {
        return tr!(
            ctx,
            "command.ps.error.exclusive",
            "the option is exclusive: {option}",
            option = x
        );
    }
    if let Some(rest) = msg.strip_prefix("unknown user-defined format specifier \"") {
        let spec = rest.strip_suffix('"').unwrap_or(rest);
        return tr!(
            ctx,
            "command.ps.error.unknown_format",
            "unknown user-defined format specifier \"{spec}\"",
            spec = spec
        );
    }
    if let Some(rest) = msg.strip_prefix("option --") {
        if let Some(name) = rest.strip_suffix(" does not take an argument") {
            return tr!(
                ctx,
                "command.ps.error.no_argument",
                "option --{name} does not take an argument",
                name = name
            );
        }
    }
    match msg {
        "garbage option" => i18n::text(ctx, "command.ps.error.garbage_option", "garbage option"),
        "unsupported SysV option" => i18n::text(
            ctx,
            "command.ps.error.unsupported_sysv",
            "unsupported SysV option",
        ),
        "unsupported option (BSD syntax)" => i18n::text(
            ctx,
            "command.ps.error.unsupported_bsd",
            "unsupported option (BSD syntax)",
        ),
        "unknown gnu long option" => i18n::text(
            ctx,
            "command.ps.error.unknown_gnu",
            "unknown gnu long option",
        ),
        "process ID list syntax error" => i18n::text(
            ctx,
            "command.ps.error.pid_syntax",
            "process ID list syntax error",
        ),
        "process ID out of range" => {
            i18n::text(ctx, "command.ps.error.pid_range", "process ID out of range")
        }
        "improper list" => i18n::text(ctx, "command.ps.error.improper_list", "improper list"),
        "user name does not exist" => {
            i18n::text(ctx, "command.ps.error.no_user", "user name does not exist")
        }
        "user ID out of range" => {
            i18n::text(ctx, "command.ps.error.uid_range", "user ID out of range")
        }
        "group name does not exist" => i18n::text(
            ctx,
            "command.ps.error.no_group",
            "group name does not exist",
        ),
        "group ID out of range" => {
            i18n::text(ctx, "command.ps.error.gid_range", "group ID out of range")
        }
        "TTY could not be found" => {
            i18n::text(ctx, "command.ps.error.no_tty", "TTY could not be found")
        }
        "must set personality to get -x option" => i18n::text(
            ctx,
            "command.ps.error.personality_x",
            "must set personality to get -x option",
        ),
        "obsolete W option not supported (you have a /dev/drum?)" => i18n::text(
            ctx,
            "command.ps.error.obsolete_w",
            "obsolete W option not supported (you have a /dev/drum?)",
        ),
        "only one heading option may be specified" => i18n::text(
            ctx,
            "command.ps.error.one_heading",
            "only one heading option may be specified",
        ),
        "embedded '-' among SysV options makes no sense" => i18n::text(
            ctx,
            "command.ps.error.embedded_dash_sysv",
            "embedded '-' among SysV options makes no sense",
        ),
        "embedded '-' among BSD options makes no sense" => i18n::text(
            ctx,
            "command.ps.error.embedded_dash_bsd",
            "embedded '-' among BSD options makes no sense",
        ),
        "thread display conflicts with forest display" => i18n::text(
            ctx,
            "command.ps.error.thread_forest",
            "thread display conflicts with forest display",
        ),
        "thread flags conflict; can't use H with m or -m" => i18n::text(
            ctx,
            "command.ps.error.thread_h_m",
            "thread flags conflict; can't use H with m or -m",
        ),
        "thread flags conflict; can't use both m and -m" => i18n::text(
            ctx,
            "command.ps.error.thread_m_m",
            "thread flags conflict; can't use both m and -m",
        ),
        "thread flags conflict; can't use both -L and -T" => i18n::text(
            ctx,
            "command.ps.error.thread_l_t",
            "thread flags conflict; can't use both -L and -T",
        ),
        "process selection options conflict" => i18n::text(
            ctx,
            "command.ps.error.selection_conflict",
            "process selection options conflict",
        ),
        "conflicting format options" => i18n::text(
            ctx,
            "command.ps.error.format_conflict",
            "conflicting format options",
        ),
        "can not use output modifiers with user-defined output" => i18n::text(
            ctx,
            "command.ps.error.modifiers_user_format",
            "can not use output modifiers with user-defined output",
        ),
        "empty format list" => {
            i18n::text(ctx, "command.ps.error.empty_format", "empty format list")
        }
        "improper format list" => i18n::text(
            ctx,
            "command.ps.error.improper_format",
            "improper format list",
        ),
        "column widths must be unsigned decimal numbers" => i18n::text(
            ctx,
            "command.ps.error.bad_width",
            "column widths must be unsigned decimal numbers",
        ),
        "can not set width for a macro (multi-column) format specifier" => i18n::text(
            ctx,
            "command.ps.error.macro_width",
            "can not set width for a macro (multi-column) format specifier",
        ),
        "unknown sort specifier" => i18n::text(
            ctx,
            "command.ps.error.unknown_sort",
            "unknown sort specifier",
        ),
        "empty sort list" => i18n::text(ctx, "command.ps.error.empty_sort", "empty sort list"),
        "improper sort list" => {
            i18n::text(ctx, "command.ps.error.improper_sort", "improper sort list")
        }
        "multiple sort options" => i18n::text(
            ctx,
            "command.ps.error.multiple_sort",
            "multiple sort options",
        ),
        "bad sorting code" => i18n::text(ctx, "command.ps.error.bad_sort_code", "bad sorting code"),
        "modifier -y without format -l makes no sense" => i18n::text(
            ctx,
            "command.ps.error.y_without_l",
            "modifier -y without format -l makes no sense",
        ),
        "list of process IDs must follow -p" => i18n::text(
            ctx,
            "command.ps.error.need_pid_list",
            "list of process IDs must follow -p",
        ),
        "list of users must follow -u" => i18n::text(
            ctx,
            "command.ps.error.need_user_list",
            "list of users must follow -u",
        ),
        "format specification must follow -o" => i18n::text(
            ctx,
            "command.ps.error.need_format",
            "format specification must follow -o",
        ),
        "long sort specification must follow --sort" => i18n::text(
            ctx,
            "command.ps.error.need_sort",
            "long sort specification must follow --sort",
        ),
        other => other.to_string(),
    }
}

/// Account-name resolution for -u/-U/-G/-g (getpwnam/getgrnam).
fn account_id(name: &str) -> Option<u32> {
    #[cfg(windows)]
    {
        crate::winsys::imp::account_id_from_name(name).and_then(|id| id.parse().ok())
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
}

/// The COMMAND column of the Cygwin face: the shell-mount spelling of the
/// image path when it is inside the shell root, the native path otherwise.
fn cygwin_command(ctx: &Ctx, t: &model::Task) -> String {
    let raw = if t.exe.is_empty() {
        t.comm.as_str()
    } else {
        t.exe.as_str()
    };
    winux_core::path::shell_tree_display(ctx.env, raw, false).unwrap_or_else(|| raw.to_string())
}

pub fn ps_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    ps_run(args, io, ctx, &collect::snapshot, &account_id)
}

/// `ps` over an injected process table and account resolver (the unit
/// tests pass synthetic ones; the registry entry passes the live system).
fn ps_run(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    snapshot: &dyn Fn(collect::Needs) -> Option<model::Snapshot>,
    account: &dyn Fn(&str) -> Option<u32>,
) -> CmdResult {
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let env_get = |k: &str| ctx.env.get(k).map(|v| v.to_string_lossy().into_owned());
    // The library's stdout is a buffer the host drains, never a terminal:
    // upstream's non-tty width rules apply (COLUMNS still overrides).
    let env = Env {
        get: &env_get,
        stdout_is_tty: false,
    };
    let user = |n: &str| account(n);
    let any_tty = |_: &str| Some(0u32);
    let probe = Resolver {
        user: &user,
        group: &user,
        tty: &any_tty,
    };

    // First pass (any console name accepted): exits (help/version/listing),
    // option errors, and what the snapshot must collect. The second pass
    // below re-parses against the real console table.
    let needs = match parse::arg_parse(&argv, &env, &probe, 0) {
        Outcome::Run(p) => needs_of(&p.plan),
        other => return finish_outcome(ctx, io, &env, other),
    };

    let Some(snap) = snapshot(needs) else {
        let msg = tr!(ctx, "command.ps.error.reap", "fatal library error, reap");
        writeln!(io.stderr, "{msg}")?;
        return Ok(1);
    };
    let tty = |n: &str| snap.tty_id(n);
    let real = Resolver {
        user: &user,
        group: &user,
        tty: &tty,
    };
    let planbox = match parse::arg_parse(&argv, &env, &real, snap.sys.self_tty) {
        Outcome::Run(p) => p,
        other => return finish_outcome(ctx, io, &env, other),
    };
    run_plan(ctx, io, &snap, &planbox.plan, &planbox.warnings)
}

/// What collect.rs must fetch beyond the base table.
fn needs_of(plan: &parse::Plan) -> collect::Needs {
    collect::Needs {
        environ: plan.bsd_e,
        supgroups: plan
            .format_list
            .iter()
            .any(|n| matches!(n.kind, format::Kind::Supgid | format::Kind::Supgrp)),
    }
}

fn finish_outcome(ctx: &Ctx, io: &mut Io, env: &Env, outcome: Outcome) -> CmdResult {
    match outcome {
        Outcome::Help(section) => {
            write!(io.stdout, "{}", help::help_text(ctx, section))?;
            Ok(0)
        }
        Outcome::Version => {
            write!(io.stdout, "{}", help::VERSION)?;
            Ok(0)
        }
        Outcome::ListFormats => {
            write!(io.stdout, "{}", format::format_specifier_listing())?;
            Ok(0)
        }
        Outcome::Info(_) => {
            write!(io.stderr, "{}", parse::self_info(env))?;
            Ok(0)
        }
        Outcome::Error(msg) => usage_error(ctx, io, &msg),
        Outcome::Conflict(msg) => {
            writeln!(io.stderr, "{}", localize_conflict(ctx, &msg))?;
            Ok(1)
        }
        Outcome::Run(_) => Ok(0),
    }
}

fn localize_conflict(ctx: &Ctx, msg: &str) -> String {
    match msg {
        "q/-q/--quick-pid can only be used once." => i18n::text(
            ctx,
            "command.ps.error.quick_once",
            "q/-q/--quick-pid can only be used once.",
        ),
        "q/-q/--quick-pid cannot be combined with other selection options." => i18n::text(
            ctx,
            "command.ps.error.quick_combined",
            "q/-q/--quick-pid cannot be combined with other selection options.",
        ),
        "q/-q/--quick-pid cannot be used together with forest type listings." => i18n::text(
            ctx,
            "command.ps.error.quick_forest",
            "q/-q/--quick-pid cannot be used together with forest type listings.",
        ),
        "q/-q,--quick-pid cannot be used together with sort options." => i18n::text(
            ctx,
            "command.ps.error.quick_sort",
            "q/-q,--quick-pid cannot be used together with sort options.",
        ),
        "q/-q/--quick-pid cannot be used together with negation switches." => i18n::text(
            ctx,
            "command.ps.error.quick_negate",
            "q/-q/--quick-pid cannot be used together with negation switches.",
        ),
        other => other.to_string(),
    }
}

/// Print the listing for a parsed plan; exit 1 when nothing matched
/// (upstream prints the header and exits 1).
fn run_plan(
    ctx: &Ctx,
    io: &mut Io,
    snap: &model::Snapshot,
    plan: &parse::Plan,
    warnings: &[String],
) -> CmdResult {
    for w in warnings {
        writeln!(io.stderr, "{w}")?;
    }
    let tz = crate::date::effective_zone(false, ctx.env);
    let (bytes, printed) = if plan.cygwin_face {
        output::cygwin_spew(snap, plan, &tz, &|t| cygwin_command(ctx, t))
    } else {
        output::spew(snap, plan, &tz)
    };
    io.stdout.write_all(&bytes)?;
    Ok(if printed { 0 } else { 1 })
}
