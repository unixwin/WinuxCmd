//! `chmod` — GNU coreutils semantics, Windows-permission subset.
//!
//! Argument grammar matches GNU (probed against coreutils 9.4): MODE then
//! files; missing files are reported per file (`cannot access 'X': ...`)
//! and processing continues with aggregate status 1; an invalid mode aborts
//! before any file is touched (`invalid mode: 'X'`, status 1); no operand
//! after MODE is `missing operand after 'MODE'`; with `--reference=RFILE`
//! every positional is a file (`chmod 644 --reference=rf f` reports
//! `cannot access '644'` and still applies the reference mode to `f`).
//!
//! Mode semantics live in `modemap` (full GNU modechange grammar: multi-
//! clause symbolic modes, `X`, copy forms, special bits, umask-excluded
//! omitted-who). NTFS persistence is the documented subset: the read-only
//! attribute tracks owner-write; special/execute bits exist only in the
//! in-memory model that drives `-v` wording.
//!
//! `-v`/`-c` messages follow GNU's shape: `mode of 'f' changed from 0644
//! (rw-r--r--) to 0755 (rwxr-xr-x)` / `mode of 'f' retained as 0755
//! (rwxr-xr-x)` (values come from the reconstructed model; bytes are
//! platform-bound, the gate classifies them exit-mode). `-f` suppresses
//! error diagnostics but not the aggregate status. `-R` walks preorder
//! (directory first — GNU fts order, verified), skips symlink entries, and
//! refuses filesystem roots unless `--no-preserve-root`
//! (`it is dangerous to operate recursively on '/'` / `use
//! --no-preserve-root to override this failsafe`, verified wording).

use std::ffi::OsString;
use std::path::Path;

use crate::argopt::{self, OptSpec};
use crate::fsutil::{
    is_native_root_operand, is_preserve_root_operand, link_target_is_root,
    preserve_root_refusal_lines, resolve,
};
use crate::modemap::{
    apply_mode, current_mode, eval_spec, mode_string, parse_mode_spec, process_umask, ModeSpec,
};
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

/// Registration order mirrors the upstream chmod.c long_options table —
/// ambiguity listings print candidates in table order (probed d8: `--=v`
/// lists changes, recursive, no-preserve-root, preserve-root, quiet,
/// reference, silent, verbose, help, version in exactly that order). The
/// 1.x shorthand longs (--rec/--verb/--cha/--sil) are gone: GNU resolves
/// them as unambiguous abbreviations, and registering them as canonical
/// names polluted the possibility lists (m4-rust d3 listed '--rec').
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('c'),
        long: "changes",
        takes_value: false,
    },
    OptSpec {
        short: Some('R'),
        long: "recursive",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "no-preserve-root",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "preserve-root",
        takes_value: false,
    },
    OptSpec {
        short: Some('f'),
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "reference",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "silent",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
];

/// The mode letters GNU chmod.c declares as optional-argument short
/// options (`"Rcfvr::w::x::X::s::t::u::g::o::a::,::+::=::0::1::2::3::4::
/// 5::6::7::"`). A single-dash token whose first non-{v,c,f,R} character
/// is one of these becomes the MODE word — the whole token, exactly like
/// upstream taking `argv[optind - 1]` (probed Q1/Q5/Q6: `chmod -X 755 f`
/// modes only `f`, and `chmod 755 -X f` demotes `755` to a file operand).
const MODE_OPTION_LETTERS: &[char] = &[
    'r', 'w', 'x', 'X', 's', 't', 'u', 'g', 'o', 'a', ',', '+', '=', '0', '1', '2', '3', '4', '5',
    '6', '7',
];

/// Split GNU dash-mode tokens out of `args` before generic option parsing.
/// Tokens after a bare `--` are literal operands. A token like `-Q` (an
/// invalid short before any mode letter) stays in the stream so argopt
/// still prints `invalid option -- 'Q'` (probed Q2-Q4).
fn split_dash_modes(args: &[OsString]) -> (Vec<String>, Vec<OsString>) {
    let mut modes = Vec::new();
    let mut rest = Vec::new();
    let mut no_more_options = false;
    for arg in args {
        let text = arg.to_string_lossy().into_owned();
        if no_more_options || !text.starts_with('-') || text.len() < 2 || text.starts_with("--") {
            if text == "--" {
                no_more_options = true;
            }
            rest.push(arg.clone());
            continue;
        }
        let mut is_mode = false;
        for c in text[1..].chars() {
            if MODE_OPTION_LETTERS.contains(&c) {
                is_mode = true;
                break;
            }
            if !matches!(c, 'v' | 'c' | 'f' | 'R') {
                break;
            }
        }
        if is_mode {
            modes.push(text);
        } else {
            rest.push(arg.clone());
        }
    }
    (modes, rest)
}

struct Apply<'i, 'o, 'c, 'e> {
    /// display prefix as typed by the user (for -v paths)
    verbose: bool,
    changes_only: bool,
    quiet: bool,
    ref_bits: Option<u32>,
    spec: Option<ModeSpec>,
    /// I18N lookup host (error() wording); stdout -v lines stay GNU-strict.
    ctx: &'c Ctx<'e>,
    io: &'i mut Io<'o>,
    failed: bool,
}

impl Apply<'_, '_, '_, '_> {
    fn report(&mut self, name: &str, before: u32, after: u32) {
        let changed = after != before;
        // -v prints every outcome; -c prints changes only
        if !self.verbose && !(self.changes_only && changed) {
            return;
        }
        if changed {
            let _ = writeln!(
                *self.io.stdout,
                "mode of {} changed from {} to {}",
                winux_core::quoteaf(name),
                mode_string(before),
                mode_string(after)
            );
        } else {
            let _ = writeln!(
                *self.io.stdout,
                "mode of {} retained as {}",
                winux_core::quoteaf(name),
                mode_string(after)
            );
        }
    }

    fn apply_path(&mut self, display: &str, path: &Path) {
        let before = current_mode(path);
        let is_dir = std::fs::symlink_metadata(path)
            .map(|m| m.is_dir())
            .unwrap_or(false);
        let after = match &self.ref_bits {
            Some(bits) => bits & crate::modemap::ALL_BITS,
            None => eval_spec(
                before,
                is_dir,
                self.spec.as_ref().expect("spec or ref_bits"),
                process_umask(),
            ),
        };
        match apply_mode(path, after) {
            Ok(()) => self.report(display, before, after),
            Err(_) => {
                if !self.quiet {
                    let _ = writeln!(
                        self.io.stderr,
                        "chmod: {}: Permission denied",
                        tr!(
                            self.ctx,
                            "command.chmod.error.changing_permissions",
                            "changing permissions of {file}",
                            file = winux_core::quoteaf(display)
                        )
                    );
                }
                self.failed = true;
            }
        }
    }
}

pub fn chmod_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // GNU dash-mode tokens ("-w", "-X", "-wX", "-R755") are mode words, not
    // options (chmod.c optional-argument short letters); extract them before
    // generic parsing so `-X` is not misread as an invalid option.
    let (dash_modes, rest_args) = split_dash_modes(args);
    let p = match argopt::parse("chmod", &rest_args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if p.has("help") || p.has("version") {
        return Ok(0);
    }
    let recursive = p.has("recursive");
    let verbose = p.has("verbose");
    let changes_only = p.has("changes") && !verbose;
    let quiet = p.has("quiet") || p.has("silent");
    // GNU getopt assignment order: the LAST of --preserve-root /
    // --no-preserve-root wins (probed P15/P16).
    let preserve_root =
        p.flag_last(&["preserve-root", "no-preserve-root"]) == Some("preserve-root");
    let reference = p.value_of("reference").map(|s| s.to_string());

    // GNU grammar: with --reference=RFILE there is NO mode operand; every
    // positional is a file (verified: `chmod 644 --reference=rf f` treats
    // 644 as a missing file and still chmods f).
    let ref_bits = match &reference {
        Some(r) => {
            let rp = resolve(ctx, Path::new(r));
            if rp.exists() {
                Some(current_mode(&rp))
            } else {
                let _ = writeln!(
                    io.stderr,
                    "chmod: {}: {}",
                    tr!(
                        ctx,
                        "command.chmod.error.failed_get_attributes",
                        "failed to get attributes of {file}",
                        file = winux_core::quoteaf(r)
                    ),
                    "No such file or directory"
                );
                return Ok(1);
            }
        }
        None => None,
    };

    // Mode operand: dash-mode tokens win the mode slot outright and demote
    // every positional to a file operand (probed Q5); otherwise the first
    // positional is the mode.
    let mode_word: Option<String> = if reference.is_some() {
        None
    } else if !dash_modes.is_empty() {
        Some(dash_modes.join(","))
    } else {
        None
    };

    let spec: Option<ModeSpec> = if reference.is_some() {
        None
    } else {
        let mode = match &mode_word {
            Some(m) => m.clone(),
            None => {
                if p.positionals.is_empty() {
                    let msg = tr!(
                        ctx,
                        "command.chmod.error.missing_operand",
                        "missing operand"
                    );
                    let _ = usage_error(ctx, io, "chmod", &msg);
                    return Ok(1);
                }
                let m = p.positionals[0].to_string_lossy().into_owned();
                if p.positionals.len() == 1 {
                    let msg = tr!(
                        ctx,
                        "command.chmod.error.missing_operand_after",
                        "missing operand after {operand}",
                        operand = winux_core::quoteaf(&m)
                    );
                    let _ = usage_error(ctx, io, "chmod", &msg);
                    return Ok(1);
                }
                m
            }
        };
        // validate BEFORE touching files (GNU aborts up front)
        match parse_mode_spec(&mode) {
            Ok(s) => Some(s),
            Err(()) => {
                let msg = tr!(
                    ctx,
                    "command.chmod.error.invalid_mode",
                    "invalid mode: {mode}",
                    mode = winux_core::quoteaf(&mode)
                );
                let _ = usage_error(ctx, io, "chmod", &msg);
                return Ok(1);
            }
        }
    };

    let files: Vec<String> = if reference.is_some() || mode_word.is_some() {
        p.positionals
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    } else {
        p.positionals[1..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };

    let mut ap = Apply {
        verbose,
        changes_only,
        quiet,
        ref_bits,
        spec,
        ctx,
        io,
        failed: false,
    };

    for name in &files {
        let path = resolve(ctx, Path::new(name));
        // Explicit GNU failsafe (upstream fires per-traversed-directory via
        // ROOT_DEV_INO_CHECK; refusal order is operand order — probed g7).
        if recursive && preserve_root && is_preserve_root_operand(ctx, name, &path) {
            for line in preserve_root_refusal_lines(ctx, "chmod", name) {
                let _ = writeln!(ap.io.stderr, "{line}");
            }
            ap.failed = true;
            continue;
        }
        // Default-walk safety floor (A1 adjudication): a real native volume
        // root, a raw separator spelling, or a reparse point resolving onto
        // one is refused even without --preserve-root. GNU would walk here;
        // a Windows volume walk is unrecoverable. Flag-independent.
        let link_carries_root = recursive
            && std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            && link_target_is_root(ctx, &path);
        if recursive && (is_native_root_operand(ctx, name, &path) || link_carries_root) {
            for line in preserve_root_refusal_lines(ctx, "chmod", name) {
                let _ = writeln!(ap.io.stderr, "{line}");
            }
            ap.failed = true;
            continue;
        }
        // A dangling command-line symlink carries its own GNU
        // diagnostic (#2007, oracle-probed): `cannot operate on
        // dangling symlink 'X'` on stderr, plus `'X' could not be
        // accessed` on stdout under -v only (-c does not print it).
        // -f silences both lines; the run still fails. Links found
        // during -R traversal are a different shape — silently
        // skipped (walk_chmod).
        let dangling = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
            && !path.exists();
        if dangling {
            if !quiet {
                let _ = writeln!(
                    ap.io.stderr,
                    "chmod: {}",
                    tr!(
                        ap.ctx,
                        "command.chmod.error.cannot_operate_dangling_symlink",
                        "cannot operate on dangling symlink {file}",
                        file = winux_core::quoteaf(name)
                    )
                );
                if verbose {
                    let _ = writeln!(ap.io.stdout, "'{name}' could not be accessed");
                }
            }
            ap.failed = true;
            continue;
        }
        if !path.exists() {
            if !quiet {
                let _ = writeln!(
                    ap.io.stderr,
                    "chmod: {}: {}",
                    tr!(
                        ap.ctx,
                        "command.chmod.error.cannot_access",
                        "cannot access {file}",
                        file = winux_core::quoteaf(name)
                    ),
                    "No such file or directory"
                );
            }
            ap.failed = true;
            continue;
        }
        if recursive && path.is_dir() {
            walk_chmod(&mut ap, name, &path);
        } else {
            ap.apply_path(name, &path);
        }
    }
    Ok(if ap.failed { 1 } else { 0 })
}

/// GNU fts preorder: the directory itself first, then entries (verified
/// `chmod -vR 755 sub`: sub, sub/aa, sub/deep, sub/deep/x). Symlink
/// entries are ignored (GNU chmod ignores symlinks found in traversal).
fn walk_chmod(ap: &mut Apply, display: &str, dir: &Path) {
    ap.apply_path(display, dir);
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => {
            if !ap.quiet {
                let _ = writeln!(
                    ap.io.stderr,
                    "chmod: {}: Permission denied",
                    tr!(
                        ap.ctx,
                        "command.chmod.error.cannot_read_directory",
                        "cannot read directory {file}",
                        file = winux_core::quoteaf(display)
                    )
                );
            }
            ap.failed = true;
            return;
        }
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        let child_display = format!(
            "{}/{}",
            display.trim_end_matches('/'),
            entry.file_name().to_string_lossy()
        );
        if ft.is_symlink() {
            // GNU FTS_PHYSICAL: symlink entries are never chmodded during
            // traversal; -v prints the skip diagnostic (probed C1).
            if ap.verbose {
                let _ = writeln!(
                    *ap.io.stdout,
                    "neither symbolic link '{child_display}' nor referent has been changed"
                );
            }
            continue;
        }
        if ft.is_dir() {
            walk_chmod(ap, &child_display, &p);
        } else {
            ap.apply_path(&child_display, &p);
        }
    }
}

#[cfg(test)]
#[path = "chmod/tests.rs"]
mod tests;
