//! `ln` — GNU coreutils ln semantics on the Windows link APIs.
//!
//! Hard links go through CreateHardLinkW; -s symlinks through
//! CreateSymbolicLinkW with the ALLOW_UNPRIVILEGED_CREATE bit (outside
//! Developer Mode the call fails with ERROR_PRIVILEGE_NOT_HELD, reported
//! with GNU's error shape and errno text `Operation not permitted`, rc 1 —
//! the documented 1.x C++ behavior this port inherits).
//!
//! Operand grammar (ln.c): 2 operands = link src -> dst; more than two =
//! the last operand must be an existing directory (`target 'X': No such
//! file or directory` otherwise); 1 operand + no -t = link into `.`.
//! -t DIR / -T pin the destination. -f first removes a non-directory dst
//! (checking symlink_status so a symlink-to-dir is still removed);
//! -i prompts `ln: replace 'X'? ` on stdin (any leading y replaces);
//! -b/--backup[=CONTROL] and -S rename the old dst first (simple `~`,
//! numbered `.~N~`, existing = numbered-if-present-else-simple); with -i
//! the `replace 'X'?` prompt precedes the backup (GNU ln.c:277-283, backup
//! at :286) and a 'n' answer makes no backup at all.
//! -v reports on stdout: hard `'dst' => 'src'`, symlink `'dst' -> 'src'`
//! (GNU probed). `-` is a plain name (POSIX). Directory hard links are
//! refused with `X: hard link not allowed for directory` (rc 1) — the
//! non-superuser message, which on Windows is every user.
//!
//! A missing SOURCE operand reports `failed to access 'X': ...` and the
//! remaining operands are still processed; with -s the symlink is created
//! dangling instead (GNU creates it without touching SOURCE). rc is 1 if
//! anything failed.

use std::ffi::OsString;

use crate::argopt;
use crate::fs_win;
use winux_core::{usage_error, CmdResult, Ctx, Io};

struct LnOpts {
    force: bool,
    interactive: bool,
    symbolic: bool,
    junction: bool,
    verbose: bool,
    no_dereference: bool,
    directory: bool,
    relative: bool,
    target_dir: Option<String>,
    no_target_dir: bool,
    backup: bool,
    backup_control: Option<String>,
    suffix: String,
}

enum BackupKind {
    None,
    Simple,
    Numbered,
    Existing,
}

fn backup_kind(opts: &LnOpts) -> BackupKind {
    match &opts.backup_control {
        Some(c) => match c.to_ascii_lowercase().as_str() {
            "none" | "off" => BackupKind::None,
            "numbered" | "n" => BackupKind::Numbered,
            "simple" | "never" => BackupKind::Simple,
            "existing" | "nil" => BackupKind::Existing,
            _ => BackupKind::Simple, // GNU would reject; keep simple
        },
        None => {
            if opts.backup {
                BackupKind::Simple
            } else {
                BackupKind::None
            }
        }
    }
}

pub fn ln_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut opts = LnOpts {
        force: false,
        interactive: false,
        symbolic: false,
        junction: false,
        verbose: false,
        no_dereference: false,
        directory: false,
        relative: false,
        target_dir: None,
        no_target_dir: false,
        backup: false,
        backup_control: None,
        suffix: "~".to_string(),
    };
    let mut operands: Vec<String> = Vec::new();
    let mut idx = 0usize;
    while idx < args.len() {
        let arg = args[idx].to_string_lossy().into_owned();
        if arg == "--" {
            idx += 1;
            for a in &args[idx..] {
                operands.push(a.to_string_lossy().into_owned());
            }
            break;
        }
        if arg == "-" || !arg.starts_with('-') {
            operands.push(arg);
            idx += 1;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (long.to_string(), None),
            };
            match name.as_str() {
                // [GNU] ln.c:506-513: -f and -i are last-wins on the
                // same two flags — -f sets remove_existing_files and
                // clears interactive, -i clears remove_existing_files
                // and sets interactive. getopt_long processes argv in
                // order, so whichever appears last governs the prompt.
                "force" => {
                    opts.force = true;
                    opts.interactive = false;
                }
                "interactive" => {
                    opts.force = false;
                    opts.interactive = true;
                }
                "symbolic" => opts.symbolic = true,
                "junction" => opts.junction = true,
                "verbose" => opts.verbose = true,
                "no-dereference" => opts.no_dereference = true,
                "directory" => opts.directory = true,
                "logical" | "physical" => { /* -L/-P: accepted, no-op for -s */ }
                "backup" => {
                    opts.backup = true;
                    if let Some(v) = inline {
                        opts.backup_control = Some(v);
                    }
                }
                "suffix" => match inline {
                    Some(v) => opts.suffix = v,
                    // bare --suffix has no GNU long form; keep the default
                    None => {}
                },
                "target-directory" => match inline {
                    Some(v) => opts.target_dir = Some(v),
                    None => {
                        idx += 1;
                        match args.get(idx) {
                            Some(v) => opts.target_dir = Some(v.to_string_lossy().into_owned()),
                            None => {
                                let _ = usage_error(
                                    ctx,
                                    io,
                                    "ln",
                                    &argopt::option_requires_argument(ctx, "--target-directory"),
                                );
                                return Ok(1);
                            }
                        }
                    }
                },
                "no-target-directory" => opts.no_target_dir = true,
                "relative" => opts.relative = true,
                "help" | "version" => return Ok(0),
                _ => {
                    let _ = usage_error(ctx, io, "ln", &argopt::unrecognized_option(ctx, &arg));
                    return Ok(1);
                }
            }
            idx += 1;
            continue;
        }
        let chars: Vec<char> = arg.chars().skip(1).collect();
        let mut ci = 0usize;
        let mut consumed_next = false;
        while ci < chars.len() {
            let c = chars[ci];
            match c {
                // [GNU] ln.c:506-513: same last-wins pair as the long
                // forms above; short clusters are walked char by char
                // in order, so -if forces and -fi prompts.
                'f' => {
                    opts.force = true;
                    opts.interactive = false;
                }
                'i' => {
                    opts.force = false;
                    opts.interactive = true;
                }
                's' => opts.symbolic = true,
                'j' => opts.junction = true,
                'v' => opts.verbose = true,
                'n' => opts.no_dereference = true,
                'd' | 'F' => opts.directory = true,
                'L' | 'P' => { /* accepted, no-op for -s */ }
                'b' => opts.backup = true,
                'S' => {
                    let rest: String = chars[ci + 1..].iter().collect();
                    if !rest.is_empty() {
                        opts.suffix = rest;
                        ci = chars.len();
                    } else {
                        match args.get(idx + 1) {
                            Some(v) => {
                                opts.suffix = v.to_string_lossy().into_owned();
                                consumed_next = true;
                                ci = chars.len();
                            }
                            None => {
                                let _ = usage_error(
                                    ctx,
                                    io,
                                    "ln",
                                    &argopt::short_option_requires_argument(ctx, "S"),
                                );
                                return Ok(1);
                            }
                        }
                    }
                }
                't' => {
                    let rest: String = chars[ci + 1..].iter().collect();
                    let v = if !rest.is_empty() {
                        ci = chars.len();
                        rest
                    } else {
                        match args.get(idx + 1) {
                            Some(v) => {
                                consumed_next = true;
                                ci = chars.len();
                                v.to_string_lossy().into_owned()
                            }
                            None => {
                                let _ = usage_error(
                                    ctx,
                                    io,
                                    "ln",
                                    &argopt::short_option_requires_argument(ctx, "t"),
                                );
                                return Ok(1);
                            }
                        }
                    };
                    opts.target_dir = Some(v);
                }
                'T' => opts.no_target_dir = true,
                'r' => opts.relative = true,
                c => {
                    let _ =
                        usage_error(ctx, io, "ln", &argopt::invalid_option(ctx, &c.to_string()));
                    return Ok(1);
                }
            }
            ci += 1;
        }
        idx += if consumed_next { 2 } else { 1 };
    }
    // [GNU] --relative requires --symbolic; checked right after the option
    // walk, before the missing-operand validation (probed in the
    // differential harness against coreutils 9.4: the command fails with
    // the bare `ln: cannot do --relative without --symbolic` line — no
    // "Try" hint — creating nothing; issue #1462 audit, ln.c:571-572, and
    // the 1.x C++ build prints the same shape, which the corpus case
    // corpus/ln/36-relative-without-symbolic pins).
    if opts.junction && opts.symbolic {
        let _ = writeln!(io.stderr, "ln: cannot combine --junction with --symbolic");
        return Ok(1);
    }
    if opts.junction && opts.relative {
        let _ = writeln!(io.stderr, "ln: cannot do --relative with --junction");
        return Ok(1);
    }
    if opts.relative && !opts.symbolic {
        let _ = writeln!(io.stderr, "ln: cannot do --relative without --symbolic");
        return Ok(1);
    }
    // resolve the destination directory
    let dir_mode: Option<String> = if opts.no_target_dir {
        None
    } else if let Some(t) = &opts.target_dir {
        Some(t.clone())
    } else {
        None
    };
    let mut ok = true;
    if let Some(dir) = &dir_mode {
        // all operands are sources, links go into DIR
        if operands.is_empty() {
            let _ = usage_error(ctx, io, "ln", &crate::messages::missing_file_operand(ctx));
            return Ok(1);
        }
        if !std::path::Path::new(&resolve(ctx, dir)).is_dir() {
            let _ = writeln!(
                io.stderr,
                "ln: target '{dir}': {}",
                reason_path(&resolve(ctx, dir))
            );
            return Ok(1);
        }
        for src in &operands {
            let name = basename_of(src);
            if !link_one(io, ctx, &opts, src, &join_lex(&dir, &name), true, &mut ok) {
                ok = false;
            }
        }
        return Ok(if ok { 0 } else { 1 });
    }
    match operands.len() {
        0 => {
            let _ = usage_error(ctx, io, "ln", &crate::messages::missing_file_operand(ctx));
            Ok(1)
        }
        1 => {
            if opts.no_target_dir {
                let _ = usage_error(
                    ctx,
                    io,
                    "ln",
                    &format!("missing destination file operand after '{}'", operands[0]),
                );
                return Ok(1);
            }
            // link into ".": GNU joins the "." directory with the
            // basename; the 1.x C++ build joined natively and byte-parity
            // keeps that shape ("\\aln" in the EEXIST diagnostic).
            let name = basename_of(&operands[0]);
            if !link_one(
                io,
                ctx,
                &opts,
                &operands[0],
                &format!(".\\{name}"),
                true,
                &mut ok,
            ) {
                ok = false;
            }
            Ok(if ok { 0 } else { 1 })
        }
        2 => {
            if opts.no_target_dir || !is_existing_dir(ctx, &operands[1], opts.no_dereference || opts.junction) {
                let dst = &operands[1];
                if !link_one(io, ctx, &opts, &operands[0], dst, false, &mut ok) {
                    ok = false;
                }
                Ok(if ok { 0 } else { 1 })
            } else {
                // dst is a directory: link the source into it
                let name = basename_of(&operands[0]);
                if !link_one(
                    io,
                    ctx,
                    &opts,
                    &operands[0],
                    &join_lex(&operands[1], &name),
                    true,
                    &mut ok,
                ) {
                    ok = false;
                }
                Ok(if ok { 0 } else { 1 })
            }
        }
        _ => {
            // 3+ operands: the last must be an existing directory
            let last = &operands[operands.len() - 1];
            if opts.no_target_dir {
                let _ = usage_error(
                    ctx,
                    io,
                    "ln",
                    &crate::messages::extra_operand(ctx, &operands[1]),
                );
                return Ok(1);
            }
            if !is_existing_dir(ctx, last, opts.no_dereference) {
                let _ = writeln!(
                    io.stderr,
                    "ln: target '{last}': {}",
                    reason_path(&resolve(ctx, last))
                );
                return Ok(1);
            }
            for src in &operands[..operands.len() - 1] {
                let name = basename_of(src);
                if !link_one(io, ctx, &opts, src, &join_lex(last, &name), true, &mut ok) {
                    ok = false;
                }
            }
            Ok(if ok { 0 } else { 1 })
        }
    }
}

fn resolve(ctx: &Ctx, p: &str) -> std::path::PathBuf {
    // Route every operand through the one boundary (fs_win::api_path):
    // POSIX drive dialect folds, the #1283 carrier-colon fold, the
    // dot-segment collapse and the \\?\ extension all happen there, so
    // "C:/...", "/c/...", "C:name" and relative spellings all reach the
    // OS as the same file the 1.x build resolved (the diagnostic layer
    // keeps the user's spelling; this layer keeps the resolution).
    std::path::PathBuf::from(fs_win::api_path(ctx, p))
}

fn is_existing_dir(ctx: &Ctx, p: &str, no_dereference: bool) -> bool {
    let full = resolve(ctx, p);
    if !full.is_dir() {
        return false;
    }
    // symlink-to-dir counts as a directory destination only when not -n
    if no_dereference {
        return !std::fs::symlink_metadata(&full)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
    }
    true
}

fn basename_of(p: &str) -> String {
    // Windows operands arrive in both spellings ("sub/source.txt" and
    // "sub\\source.txt"); the basename splits on both separators and the
    // trailing-separator strip covers both too (the 1.x operand boundary
    // normalized before this split).
    let t = p.trim_end_matches(['/', '\\']);
    match t.rsplit_once(['/', '\\']) {
        Some((_, b)) => b.to_string(),
        None => t.to_string(),
    }
}

fn join_lex(dir: &str, name: &str) -> String {
    let d = dir.trim_end_matches(['/', '\\']);
    if d.is_empty() {
        format!("/{name}")
    } else {
        // native separator shape: the verbose line and diagnostics spell
        // derived destinations like the 1.x build ("dest\\a.txt", the
        // byte-parity shape the corpus pins)
        format!("{d}\\{name}")
    }
}

fn reason_path(p: &std::path::Path) -> &'static str {
    if !p.parent().map(|x| x.exists()).unwrap_or(false) || !p.exists() {
        "No such file or directory"
    } else {
        "Not a directory"
    }
}

/// The -i prompt: `ln: replace 'X'? ` on STDERR (GNU probed), answer read
/// from the injected stdin.
fn prompt_replace(io: &mut Io, dst: &str) -> std::io::Result<bool> {
    write!(io.stderr, "ln: replace '{dst}'? ")?;
    io.stderr.flush()?;
    let mut buf = [0u8; 1];
    let mut answer = Vec::new();
    while let Ok(n) = io.stdin.read(&mut buf) {
        if n == 0 || buf[0] == b'\n' {
            break;
        }
        answer.push(buf[0]);
        if answer.len() > 64 {
            break;
        }
    }
    Ok(answer
        .first()
        .map(|c| c.to_ascii_lowercase() == b'y')
        .unwrap_or(false))
}

fn max_numbered_backup(ctx: &Ctx, dst: &str) -> usize {
    let resolved = resolve(ctx, dst);
    let dir = match resolved.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => std::path::Path::new("."),
    };
    let Some(base_os) = resolved.file_name() else {
        return 0;
    };
    let base = base_os.to_string_lossy();
    let prefix = format!("{base}.~");
    let mut max_ver = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix)
            || name.len() <= prefix.len() + 1
            || !name.ends_with('~')
        {
            continue;
        }
        let digits = &name[prefix.len()..name.len() - 1];
        if digits.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(v) = digits.parse::<usize>() {
                max_ver = max_ver.max(v);
            }
        }
    }
    max_ver
}

/// Make the backup of an existing dst; returns the backup path made.
fn make_backup(ctx: &Ctx, opts: &LnOpts, dst: &str) -> Option<String> {
    let kind = backup_kind(opts);
    match kind {
        BackupKind::None => None,
        BackupKind::Simple => {
            let b = format!("{dst}{}", opts.suffix);
            rename(ctx, dst, &b);
            Some(b)
        }
        BackupKind::Numbered => {
            let b = format!("{dst}.~{}~", max_numbered_backup(ctx, dst) + 1);
            rename(ctx, dst, &b);
            Some(b)
        }
        BackupKind::Existing => {
            let max_ver = max_numbered_backup(ctx, dst);
            let b = if max_ver > 0 {
                format!("{dst}.~{}~", max_ver + 1)
            } else {
                format!("{dst}{}", opts.suffix)
            };
            rename(ctx, dst, &b);
            Some(b)
        }
    }
}

fn rename(ctx: &Ctx, from: &str, to: &str) {
    let _ = std::fs::rename(resolve(ctx, from), resolve(ctx, to));
}

enum RemoveOutcome {
    Gone,
    Declined,
    Refused,
    /// -f/-i confirmed the removal but the OS refused (readonly dest):
    /// carries the GNU reason text for "failed to remove 'X': <reason>".
    RemoveFailed(String),
}

/// Remove an existing destination per -f/-i. GNU ln.c:277-283: an
/// interactive 'n' declines SILENTLY and fails the command (`if (!yesno ())
/// return false;` -> rc 1); a plain existing dst without -f is the
/// File-exists error.
fn remove_existing(io: &mut Io, ctx: &Ctx, opts: &LnOpts, dst: &str) -> RemoveOutcome {
    let full = resolve(ctx, dst);
    if std::fs::symlink_metadata(&full).is_err() {
        return RemoveOutcome::Gone; // nothing there
    }
    if opts.interactive {
        match prompt_replace(io, dst) {
            Ok(true) => {}
            Ok(false) => return RemoveOutcome::Declined,
            Err(_) => return RemoveOutcome::Declined,
        }
    } else if !opts.force {
        return RemoveOutcome::Refused;
    }
    // DeleteFileW, not std::fs::remove_file: the std helper clears the
    // read-only attribute before deleting, which would silently unlink
    // the exact case the corpus pins (readonly dest -> "failed to remove
    // 'link.txt': Permission denied", the GNU-on-Windows/MSYS shape)
    if std::fs::symlink_metadata(&full)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
        && std::fs::remove_dir(&full).is_ok()
    {
        return RemoveOutcome::Gone;
    }
    if fs_win::delete_file(ctx, dst).is_ok() {
        RemoveOutcome::Gone
    } else {
        // a remove that was ATTEMPTED and failed (readonly destination ->
        // ERROR_ACCESS_DENIED) reports the removal failure, not File
        // exists (GNU ln -f on an unremovable dest: "failed to remove
        // 'X': <reason>"; probed coreutils 9.4 + the 1.x corpus test)
        let reason = fs_win::delete_file(ctx, dst)
            .err()
            .map(fs_win::win32_reason)
            .unwrap_or("Permission denied");
        RemoveOutcome::RemoveFailed(reason.to_string())
    }
}

/// Link one source to one destination. `dst_inferred` marks destinations
/// GNU derives by joining a directory (dir target, -t, or the one-operand
/// "." rule): GNU attempts the link there and reports the OS failure
/// instead of running its same-file pre-check (probed coreutils 9.4:
/// `ln f` reports "failed to create hard link '.\\f': File exists", while
/// `ln f f` reports "'f' and 'f' are the same file").
fn link_one(
    io: &mut Io,
    ctx: &Ctx,
    opts: &LnOpts,
    src: &str,
    dst: &str,
    dst_inferred: bool,
    ok: &mut bool,
) -> bool {
    // source must exist for hard links (GNU: failed to access 'X'); a
    // symbolic link may dangle — GNU creates it without touching SOURCE
    // (probed: `ln -s missing sl` succeeds silently, rc 0)
    if opts.junction && is_unc_operand(ctx, src) {
        // [EXTENSION] a junction's reparse point can only name a local
        // volume; mklink /j refuses network targets the same way
        // ("Local volumes are required to complete the operation.").
        let _ = writeln!(
            io.stderr,
            "ln: failed to create junction '{dst}': local path required (UNC paths are not supported)"
        );
        *ok = false;
        return false;
    }
    let src_resolved = resolve(ctx, src);
    // [EXTENSION] -j never probes its target: mklink /j validates
    // nothing about it, so a missing target, a file, or a symlink to a
    // directory all produce a junction (issue #2080). Only the lexical
    // resolution above (relative targets are stored absolute) and the
    // UNC rejection apply. Hard links still stat the source (GNU:
    // failed to access), and -s stats it only for the dir flag.
    let src_is_dir = if opts.junction {
        false
    } else {
        let src_meta = std::fs::symlink_metadata(&src_resolved);
        if src_meta.is_err() {
            if opts.symbolic {
                // dangling symlink: fall through to creation
            } else {
                let _ = writeln!(
                    io.stderr,
                    "ln: failed to access '{src}': No such file or directory"
                );
                *ok = false;
                return false;
            }
        }
        src_meta.map(|m| m.is_dir()).unwrap_or(false)
    };
    if opts.symbolic && src_is_dir {
        // -s to a directory operand: the symlink points at the directory
    }
    if !opts.symbolic && !opts.junction && src_is_dir {
        // hard link to a directory: refused (Windows never allows it)
        let _ = writeln!(io.stderr, "ln: {src}: hard link not allowed for directory");
        *ok = false;
        return false;
    }
    let dst_full = resolve(ctx, dst);
    let dst_exists = std::fs::symlink_metadata(&dst_full).is_ok();
    let dst_is_dir = dst_exists
        && dst_full.is_dir()
        && !std::fs::symlink_metadata(&dst_full)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
    if dst_exists {
        if dst_is_dir && !opts.no_dereference {
            let _ = writeln!(io.stderr, "ln: {dst}: cannot overwrite directory");
            *ok = false;
            return false;
        }
        // [GNU] coreutils 9.4 ln.c: without -f/-b/-i, GNU lets link() fail
        // with EEXIST ("failed to create hard link 'dst': File exists") rather
        // than pre-checking same_file — including `ln a a` and `ln a ./a`
        // (#2219, #2229). Only -f/-b/-i run the same-file pre-check.
        let same_path = resolve(ctx, src) == resolve(ctx, dst);
        let check_same = !dst_inferred && (opts.force || opts.backup || opts.interactive);
        let same = check_same
            && dst_full.exists()
            && src_full_exists(ctx, src)
            && same_file(ctx, src, dst);
        if same {
            // [GNU] ln.c same-file check: a forced link between two
            // different directory entries of the same inode removes the
            // destination and relinks; `ln -f a a` still refuses.
            let force_relink = opts.force && !same_path;
            if !force_relink {
                let _ = writeln!(io.stderr, "ln: '{src}' and '{dst}' are the same file");
                *ok = false;
                return false;
            }
        }
        // [GNU] ln.c:277-283 (prompt) precedes ln.c:286+ (backup): with
        // -b and -i, GNU asks `replace 'dst'?` FIRST and only backs the
        // old dst up after a yes; 'n' declines with no backup made and
        // rc 1 (issue #1675). The backup branch used to rename first and
        // never prompt at all.
        if opts.backup {
            if opts.interactive {
                match prompt_replace(io, dst) {
                    Ok(true) => {}
                    _ => {
                        *ok = false;
                        return false;
                    }
                }
            }
            make_backup(ctx, opts, dst);
        } else {
            match remove_existing(io, ctx, opts, dst) {
                RemoveOutcome::Gone => {}
                // GNU: answering 'n' declines the link and FAILS the
                // command (rc 1), silently
                RemoveOutcome::Declined => {
                    *ok = false;
                    return false;
                }
                RemoveOutcome::Refused => {
                    let _ = writeln!(
                        io.stderr,
                        "ln: failed to create {} '{dst}': File exists",
                        if opts.junction {
                            "junction"
                        } else if opts.symbolic {
                            "symbolic link"
                        } else {
                            "hard link"
                        }
                    );
                    *ok = false;
                    return false;
                }
                RemoveOutcome::RemoveFailed(reason) => {
                    let _ = writeln!(io.stderr, "ln: failed to remove '{dst}': {reason}");
                    *ok = false;
                    return false;
                }
            }
        }
    }
    let rc = if opts.junction {
        let target_abs = src_resolved.to_string_lossy().into_owned();
        fs_win::create_junction(ctx, &target_abs, dst)
    } else if opts.symbolic {
        let dir_flag = src_is_dir;
        let link_target = if opts.relative {
            relative_target(ctx, src, dst)
        } else {
            src.to_string()
        };
        fs_win::create_symlink(ctx, &link_target, dst, dir_flag)
    } else {
        fs_win::hard_link(ctx, src, dst)
    };
    match rc {
        Ok(()) => {
            if opts.verbose {
                let arrow = if opts.symbolic || opts.junction { "->" } else { "=>" };
                let shown = if opts.symbolic && opts.relative {
                    relative_target(ctx, src, dst)
                } else {
                    src.to_string()
                };
                let _ = writeln!(io.stdout, "'{dst}' {arrow} '{shown}'");
            }
            true
        }
        Err(e) => {
            // [#1491] opt-in copy downgrade for hosts without the symlink
            // privilege (the 1.x build's contract): WINUX_LN_FALLBACK=copy
            // downgrades a failed -s creation to a silent plain-file copy.
            // Only a regular-file source can be downgraded; a dangling or
            // directory source keeps the GNU-style refusal (the 1.x
            // checked the same attribute classes). The copy is SILENT:
            // bats-core asserts byte-exact TAP streams, so a notice here
            // breaks the ecosystem the opt-in exists to unblock.
            if opts.symbolic
                && (e == 1314 || e == 1)
                && std::env::var_os("WINUX_LN_FALLBACK")
                    .map(|v| v.to_string_lossy().eq_ignore_ascii_case("copy"))
                    .unwrap_or(false)
            {
                if let Ok(m) = fs_win::file_meta(ctx, src, true) {
                    if !m.is_dir && !m.is_symlink {
                        let from = resolve(ctx, src);
                        let to = resolve(ctx, dst);
                        if std::fs::copy(&from, &to).is_ok() {
                            return true;
                        }
                    }
                }
            }
            let kind = if opts.junction {
                "junction"
            } else if opts.symbolic {
                "symbolic link"
            } else {
                "hard link"
            };
            let _ = writeln!(
                io.stderr,
                "ln: failed to create {kind} '{dst}': {}",
                fs_win::win32_reason(e)
            );
            *ok = false;
            false
        }
    }
}

fn is_unc_operand(ctx: &Ctx, operand: &str) -> bool {
    fn looks_unc(p: &str) -> bool {
        let norm = p.replace('/', "\\");
        if norm.len() >= 8 && norm[..8].eq_ignore_ascii_case(r"\\?\UNC\") {
            return true;
        }
        norm.starts_with(r"\\") && !norm.starts_with(r"\\?\") && !norm.starts_with(r"\\.\")
    }
    looks_unc(operand) || looks_unc(&fs_win::api_path(ctx, operand))
}

fn src_full_exists(ctx: &Ctx, src: &str) -> bool {
    resolve(ctx, src).exists()
}

/// [GNU] -r/--relative rewrites the symlink target into a path relative to
/// the destination's directory (`ln -rs a.txt b.txt` links b.txt -> a.txt;
/// cross-directory sources get the `../` walk). Lexical, no symlink
/// resolution; differing roots fall back to the absolute source.
fn relative_target(ctx: &Ctx, src: &str, dst: &str) -> String {
    fn components(p: &std::path::Path) -> Vec<String> {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect()
    }
    let src_abs = resolve(ctx, src);
    let dst_dir = resolve(ctx, dst)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| resolve(ctx, dst));
    let mut sc = components(&src_abs);
    let mut dc = components(&dst_dir);
    if sc.first() != dc.first() {
        // different roots (drive letters): GNU cannot make it relative either
        return src_abs.to_string_lossy().into_owned();
    }
    let mut i = 0usize;
    while i < sc.len() && i < dc.len() && sc[i] == dc[i] {
        i += 1;
    }
    let mut out: Vec<String> = Vec::new();
    for _ in i..dc.len() {
        out.push("..".to_string());
    }
    out.extend(sc[i..].to_vec());
    if out.is_empty() {
        ".".to_string()
    } else {
        out.join("\\")
    }
}

fn same_file(ctx: &Ctx, a: &str, b: &str) -> bool {
    match (
        fs_win::file_meta(ctx, a, false),
        fs_win::file_meta(ctx, b, false),
    ) {
        (Ok(x), Ok(y)) => x.index == y.index && x.volume_serial == y.volume_serial,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_sc(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = ln_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    fn setup(tag: &str) -> ScratchCtx {
        let sc = ScratchCtx::new(tag);
        std::fs::write(sc.path("tgt"), "A1").unwrap();
        std::fs::write(sc.path("a"), "aaa").unwrap();
        std::fs::write(sc.path("b"), "bbb").unwrap();
        std::fs::create_dir(sc.path("dd")).unwrap();
        sc
    }

    fn run(args: &[&str]) -> (u32, String, String) {
        let sc = setup("ln");
        run_sc(&sc, args, "")
    }

    #[test]
    fn hard_link_basics() {
        let sc = setup("ln-basic");
        let (r, out, err) = run_sc(&sc, &["tgt", "lnk"], "");
        assert_eq!((r, out.as_str(), err.as_str()), (0, "", ""));
        let m1 = std::fs::metadata(sc.path("tgt")).unwrap();
        let m2 = std::fs::metadata(sc.path("lnk")).unwrap();
        assert_eq!(m1.len(), 2);
        assert_eq!(m2.len(), 2);
        // content matches
        assert_eq!(std::fs::read_to_string(sc.path("lnk")).unwrap(), "A1");
        // existing dst without -f
        let (r, _, e) = run_sc(&sc, &["a", "b"], "");
        assert_eq!(r, 1);
        assert!(e.contains("failed to create hard link 'b': File exists"));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
        // -f replaces
        let (r, _, _) = run_sc(&sc, &["-f", "a", "b"], "");
        assert_eq!(r, 0);
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        // directory hard link refused
        let (r, _, e) = run_sc(&sc, &["dd", "dl"], "");
        assert_eq!(r, 1);
        assert!(e.contains("hard link not allowed for directory"));
        // missing source
        let (r, _, e) = run_sc(&sc, &["nosuch", "lnk2"], "");
        assert_eq!(r, 1);
        assert!(e.contains("failed to access 'nosuch': No such file or directory"));
    }

    #[test]
    fn issue1726_empty_operands_are_not_the_cwd() {
        // The shared operand boundary (fs_win::api_path) used to
        // absolutize "" onto the cwd, so `ln "" x2` statted the cwd as
        // a directory, `ln -s "" x` created a link to nothing
        // meaningful, and `ln a ""` / `ln -t "" a` resolved the
        // destination onto the cwd (GNU 9.4: ENOENT, rc 1, all shapes).
        let sc = setup("ln-empty");
        let (r, _, e) = run_sc(&sc, &["", "x2"], "");
        assert_eq!(r, 1);
        assert!(e.contains("failed to access '': No such file or directory"));
        assert!(sc.path("x2").symlink_metadata().is_err());
        let (r, _, e) = run_sc(&sc, &["-s", "", "x"], "");
        assert_eq!(r, 1);
        assert!(e.contains("failed to create symbolic link 'x'"));
        assert!(sc.path("x").symlink_metadata().is_err());
        let (r, _, e) = run_sc(&sc, &["a", ""], "");
        assert_eq!(r, 1);
        assert!(e.contains("failed to create hard link ''"));
        assert_eq!(std::fs::read_to_string(sc.path("a")).unwrap(), "aaa");
        let (r, _, e) = run_sc(&sc, &["-t", "", "a"], "");
        assert_eq!(r, 1);
        assert!(e.contains("target ''"));
    }

    #[test]
    fn link_into_directory() {
        let sc = setup("ln-dir");
        let (r, _, _) = run_sc(&sc, &["tgt", "dd"], "");
        assert_eq!(r, 0);
        assert!(sc.path("dd/tgt").exists());
        // 3+ operands, last is a directory
        let (r, _, _) = run_sc(&sc, &["a", "b", "dd"], "");
        assert_eq!(r, 0);
        assert!(sc.path("dd/a").exists());
        assert!(sc.path("dd/b").exists());
        // 3 operands with non-directory target
        let (r, _, e) = run_sc(&sc, &["a", "b", "c"], "");
        assert_eq!(r, 1);
        assert!(e.contains("target 'c': No such file or directory"));
        // -T forbids directory interpretation (rc 1, GNU)
        let (r, _, e) = run_sc(&sc, &["-T", "a", "dd"], "");
        assert_eq!(r, 1);
        assert!(e.contains("cannot overwrite directory"));
        // 1 operand links into .: GNU attempts the link and reports the OS
        // failure with the joined path (probed: `ln solo` -> "failed to
        // create hard link '.\solo': File exists", rc 1); byte-parity keeps
        // the 1.x native-separator shape
        let sc2 = ScratchCtx::new("ln-one");
        std::fs::write(sc2.path("solo"), "x").unwrap();
        let (r, _, e) = run_sc(&sc2, &["solo"], "");
        assert_eq!(r, 1);
        assert!(e.contains(r"failed to create hard link '.\solo': File exists"));
    }

    #[test]
    fn symlink_mode() {
        // symlink creation may fail without Developer Mode; skip softly
        let sc = setup("ln-sym");
        let (r, _, _) = run_sc(&sc, &["-s", "tgt", "sl"], "");
        if sc.path("sl").symlink_metadata().is_err() {
            // privilege expected on non-developer-mode hosts
            return;
        }
        assert_eq!(r, 0);
        assert_eq!(
            std::fs::read_link(sc.path("sl")).unwrap().to_string_lossy(),
            "tgt"
        );
        // -sf replaces an existing symlink
        let (r, _, _) = run_sc(&sc, &["-sf", "a", "sl"], "");
        assert_eq!(r, 0);
        assert_eq!(
            std::fs::read_link(sc.path("sl")).unwrap().to_string_lossy(),
            "a"
        );
        // -s existing name without -f
        let (r, _, e) = run_sc(&sc, &["-s", "tgt", "sl"], "");
        assert_eq!(r, 1);
        assert!(e.contains("failed to create symbolic link 'sl': File exists"));
        // dangling symlinks are allowed
        let (r, _, _) = run_sc(&sc, &["-s", "nowhere", "dang"], "");
        assert_eq!(r, 0);
        // symlink into a directory operand
        let (r, _, _) = run_sc(&sc, &["-s", "tgt", "dd"], "");
        if r == 0 {
            assert!(sc.path("dd/tgt").symlink_metadata().is_ok());
        }
    }

    #[test]
    fn verbose_output() {
        let sc = setup("ln-v");
        let (r, out, _) = run_sc(&sc, &["-v", "tgt", "lv"], "");
        assert_eq!(r, 0);
        assert_eq!(out, "'lv' => 'tgt'\n");
        // symlink verbose (when privileged)
        let (r, out, _) = run_sc(&sc, &["-sv", "tgt", "slv"], "");
        if r == 0 {
            assert_eq!(out, "'slv' -> 'tgt'\n");
        }
    }

    #[test]
    fn interactive_prompt() {
        let sc = setup("ln-i");
        // GNU: 'n' declines on STDERR and fails rc 1
        let (r, out, e) = run_sc(&sc, &["-i", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(out.is_empty());
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
        // answer 'y': replaced
        let (r, _, e) = run_sc(&sc, &["-i", "a", "b"], "y\n");
        assert_eq!(r, 0);
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        // -i with no existing dst: no prompt needed
        let (r, out, _) = run_sc(&sc, &["-i", "a", "fresh"], "");
        assert_eq!(r, 0);
        assert!(out.is_empty());
        assert!(sc.path("fresh").exists());
    }

    #[test]
    fn interactive_force_last_wins() {
        // rubash#1651 / GNU ln.c:506-513: -f clears interactive, -i
        // clears remove_existing_files; getopt order makes the last
        // of the pair govern. Each cell gets a fresh scratch dir so
        // the dst content is an independent witness.
        // -i -f, answer n: force wins — no prompt, replaced, rc 0.
        let sc = setup("ln-if-1");
        let (r, out, e) = run_sc(&sc, &["-i", "-f", "a", "b"], "n");
        assert_eq!(r, 0);
        assert!(out.is_empty());
        assert!(e.is_empty());
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        // -f -i, answer n: interactive wins — prompt, declined, rc 1.
        let sc = setup("ln-if-2");
        let (r, out, e) = run_sc(&sc, &["-f", "-i", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(out.is_empty());
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
        // -f -i, answer y: prompt shown, replaced, rc 0.
        let sc = setup("ln-if-3");
        let (r, _, e) = run_sc(&sc, &["-f", "-i", "a", "b"], "y\n");
        assert_eq!(r, 0);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        // -i -f, answer y: no prompt (force wins), replaced, rc 0.
        let sc = setup("ln-if-4");
        let (r, _, e) = run_sc(&sc, &["-i", "-f", "a", "b"], "y\n");
        assert_eq!(r, 0);
        assert!(e.is_empty());
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        // Short clusters walk char by char: -if forces, -fi prompts.
        let sc = setup("ln-if-5");
        let (r, _, e) = run_sc(&sc, &["-if", "a", "b"], "n");
        assert_eq!(r, 0);
        assert!(e.is_empty());
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        let sc = setup("ln-if-6");
        let (r, _, e) = run_sc(&sc, &["-fi", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
        // Long forms follow the same order.
        let sc = setup("ln-if-7");
        let (r, _, e) = run_sc(&sc, &["--interactive", "--force", "a", "b"], "n");
        assert_eq!(r, 0);
        assert!(e.is_empty());
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        let sc = setup("ln-if-8");
        let (r, _, e) = run_sc(&sc, &["--force", "--interactive", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
    }

    #[test]
    fn backups() {
        let sc = setup("ln-b");
        // -b keeps the old dst as b~
        let (r, _, _) = run_sc(&sc, &["-b", "a", "b"], "");
        assert_eq!(r, 0);
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
        // --backup=numbered makes .~1~
        let sc2 = setup("ln-b2");
        let (r, _, _) = run_sc(&sc2, &["--backup=numbered", "a", "b"], "");
        assert_eq!(r, 0);
        assert_eq!(std::fs::read_to_string(sc2.path("b")).unwrap(), "aaa");
        assert_eq!(std::fs::read_to_string(sc2.path("b.~1~")).unwrap(), "bbb");
        // -S suffix
        let sc3 = setup("ln-b3");
        let (r, _, _) = run_sc(&sc3, &["-b", "-S", ".bak", "a", "b"], "");
        assert_eq!(r, 0);
        assert_eq!(std::fs::read_to_string(sc3.path("b.bak")).unwrap(), "bbb");
        // no dst: no backup file created
        let sc4 = setup("ln-b4");
        let (r, _, _) = run_sc(&sc4, &["-b", "-s", "tgt", "bt"], "");
        if r == 0 {
            assert!(sc4.path("bt~").symlink_metadata().is_err());
        }
    }

    #[test]
    fn backup_interactive_prompt_first() {
        // WinuxCmd #1675 / GNU ln.c:277-283 (prompt) then :286+ (backup):
        // with -b and -i the prompt precedes the backup; 'n' declines
        // with NO backup made and rc 1, 'y' backs up then links. Each
        // cell gets a fresh scratch dir so dst/backup contents are
        // independent witnesses.
        // -b -i, answer n: prompt shown, declined, rc 1, no backup.
        let sc = setup("ln-bi-1");
        let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
        assert!(sc.path("b~").symlink_metadata().is_err());
        // -b -i, answer y: prompt shown, backed up, linked, rc 0.
        let sc = setup("ln-bi-2");
        let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "b"], "y\n");
        assert_eq!(r, 0);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
        assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
        // Short clusters walk char by char: -bi prompts, -ib prompts.
        let sc = setup("ln-bi-3");
        let (r, _, e) = run_sc(&sc, &["-bi", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(e.contains("ln: replace 'b'? "));
        assert!(sc.path("b~").symlink_metadata().is_err());
        let sc = setup("ln-bi-4");
        let (r, _, e) = run_sc(&sc, &["-ib", "a", "b"], "y\n");
        assert_eq!(r, 0);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
        // Long forms behave the same.
        let sc = setup("ln-bi-5");
        let (r, _, e) = run_sc(&sc, &["--backup", "--interactive", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(e.contains("ln: replace 'b'? "));
        assert!(sc.path("b~").symlink_metadata().is_err());
        // --backup=numbered with -i, answer y: numbered backup after yes.
        let sc = setup("ln-bi-6");
        let (r, _, e) = run_sc(&sc, &["--backup=numbered", "-i", "a", "b"], "y\n");
        assert_eq!(r, 0);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b.~1~")).unwrap(), "bbb");
        assert!(sc.path("b~").symlink_metadata().is_err());
        // Symlink mode, answer n: prompt, no backup, dst untouched (the
        // n-path creates nothing, so no symlink privilege is needed).
        let sc = setup("ln-bi-7");
        let (r, _, e) = run_sc(&sc, &["-b", "-i", "-s", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(e.contains("ln: replace 'b'? "));
        assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
        assert!(sc.path("b~").symlink_metadata().is_err());
        // -b -i with no existing dst: no prompt, no backup, link made.
        let sc = setup("ln-bi-8");
        let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "fresh"], "");
        assert_eq!(r, 0);
        assert!(e.is_empty());
        assert!(sc.path("fresh").exists());
        assert!(sc.path("fresh~").symlink_metadata().is_err());
        // Same-file check precedes the prompt (GNU ln.c:255-270 before
        // :277): no prompt, no backup, rc 1.
        let sc = setup("ln-bi-9");
        let (r, _, e) = run_sc(&sc, &["-b", "-i", "b", "b"], "y\n");
        assert_eq!(r, 1);
        assert!(e.contains("are the same file"));
        assert!(!e.contains("replace"));
        assert!(sc.path("b~").symlink_metadata().is_err());
        // Multi-dest into a directory: the fresh dest links silently,
        // the existing one prompts (derived-dest spelling `dd\b`); 'n'
        // declines that one only, rc 1, no backup for it. GNU aggregates
        // each result with `ok &= do_link (...)` (ln.c:673), so one
        // declined dest fails the whole command. dd/b is seeded here
        // (setup() only makes the empty dd directory) so the second dest
        // is genuinely existing and the prompt path is reached.
        let sc = setup("ln-bi-10");
        std::fs::write(sc.path("dd/b"), "ccc").unwrap();
        let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "b", "dd"], "n\n");
        assert_eq!(r, 1);
        assert!(e.contains(r"ln: replace 'dd\b'? "));
        assert!(sc.path("dd/a").exists());
        assert_eq!(std::fs::read_to_string(sc.path("dd/b")).unwrap(), "ccc");
        assert!(sc.path("dd/b~").symlink_metadata().is_err());
        // Last-wins composes with backup: -b -i -f forces (no prompt,
        // backup made, rc 0); -b -f -i prompts (decline, no backup).
        let sc = setup("ln-bi-11");
        let (r, _, e) = run_sc(&sc, &["-b", "-i", "-f", "a", "b"], "n");
        assert_eq!(r, 0);
        assert!(e.is_empty());
        assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
        let sc = setup("ln-bi-12");
        let (r, _, e) = run_sc(&sc, &["-b", "-f", "-i", "a", "b"], "n");
        assert_eq!(r, 1);
        assert!(e.contains("ln: replace 'b'? "));
        assert!(sc.path("b~").symlink_metadata().is_err());
    }

    #[test]
    fn target_directory_option() {
        let sc = setup("ln-t");
        let (r, _, _) = run_sc(&sc, &["-t", "dd", "tgt"], "");
        assert_eq!(r, 0);
        assert!(sc.path("dd/tgt").exists());
        // -t with a non-directory
        let (r, _, e) = run_sc(&sc, &["-t", "tgt", "a"], "");
        assert_eq!(r, 1);
        assert!(e.contains("target 'tgt'"));
        // errors
        assert_eq!(run(&[]).0, 1);
        let (r, _, e) = run(&[]);
        assert!(e.contains("missing file operand"));
        assert_eq!(run(&["--bogus"]).0, 1);
        assert_eq!(run(&["--help"]).0, 0);
        assert_eq!(run(&["--version"]).0, 0);
        // -- ends options
        let sc2 = setup("ln-dd");
        let (r, _, _) = run_sc(&sc2, &["--", "tgt", "afterdash"], "");
        assert_eq!(r, 0);
        assert!(sc2.path("afterdash").exists());
    }

    #[test]
    fn relative_requires_symbolic() {
        let sc = setup("ln-rel");
        // -r without -s: bare GNU error line (no "Try" hint), rc 1, no link
        let (r, _, e) = run_sc(&sc, &["-r", "tgt", "nope"], "");
        assert_eq!(r, 1);
        assert!(e.contains("cannot do --relative without --symbolic"));
        assert!(!e.contains("Try"));
        assert!(!sc.path("nope").exists());
        // --relative long form behaves the same
        let (r, _, e) = run_sc(&sc, &["--relative", "tgt", "nope2"], "");
        assert_eq!(r, 1);
        assert!(e.contains("cannot do --relative without --symbolic"));
        // the check precedes the missing-operand validation (GNU order)
        let (r, _, e) = run_sc(&sc, &["-r"], "");
        assert_eq!(r, 1);
        assert!(e.contains("cannot do --relative without --symbolic"));
        // -rs creates a symlink whose target is relative to the dst dir.
        // Like symlink_mode: symlink creation needs Developer Mode; skip
        // softly where the privilege is absent (rc 1 + the OS reason).
        let (r, out, _) = run_sc(&sc, &["-rs", "-v", "tgt", "rel1"], "");
        if r == 0 {
            assert!(sc.path("rel1").exists());
            assert!(out.contains("-> 'tgt'"));
        } else {
            assert!(out.is_empty());
            assert!(
                !sc.path("rel1").exists(),
                "a failed -rs must not leave a link"
            );
        }
    }

    #[test]
    fn force_relinks_same_inode_under_a_different_name() {
        // GNU: `ln -f a b` where b is the same inode as a succeeds by
        // removing b and relinking; `ln -f a a` still refuses.
        let sc = setup("ln-force-same");
        std::fs::remove_file(sc.path("b")).unwrap();
        std::fs::hard_link(sc.path("a"), sc.path("b")).unwrap();
        let (r, _, e) = run_sc(&sc, &["-f", "a", "b"], "");
        assert_eq!(r, 0, "err={e}");
        assert!(e.is_empty());
        let (r, _, e) = run_sc(&sc, &["-f", "a", "a"], "");
        assert_eq!(r, 1);
        assert!(e.contains("are the same file"));
    }

    #[test]
    fn second_hard_link_same_inode_reports_file_exists() {
        // GNU 9.4 (#2219, #2229): without -f/-b/-i, `ln target hard`,
        // `ln a a`, and `ln a ./a` all fail with EEXIST from link() rather
        // than the same-file pre-check.
        let sc = setup("ln-hard-eexist");
        let (r, _, e) = run_sc(&sc, &["a", "hard"], "");
        assert_eq!(r, 0, "err={e}");
        let (r, _, e) = run_sc(&sc, &["a", "hard"], "");
        assert_eq!(r, 1);
        assert!(
            e.contains("failed to create hard link 'hard': File exists"),
            "err={e}"
        );
        let (r, _, e) = run_sc(&sc, &["a", "a"], "");
        assert_eq!(r, 1);
        assert!(
            e.contains("failed to create hard link 'a': File exists"),
            "err={e}"
        );
        let (r, _, e) = run_sc(&sc, &["a", "./a"], "");
        assert_eq!(r, 1);
        assert!(
            e.contains("failed to create hard link './a': File exists"),
            "err={e}"
        );
    }

    #[test]
    fn junction_rejects_symbolic_relative_and_unc_and_allows_unvalidated_targets() {
        let sc = setup("ln-junction-guards");
        let (r, _, e) = run_sc(&sc, &["-j", "-s", "sub", "j1"], "");
        assert_eq!(r, 1);
        assert!(e.contains("cannot combine --junction with --symbolic"));

        let (r, _, e) = run_sc(&sc, &["-j", "-r", "sub", "j2"], "");
        assert_eq!(r, 1);
        assert!(e.contains("cannot do --relative with --junction"));

        // UNC targets stay refused (junctions name local volumes only),
        // with the mklink-shaped local-path wording (issue #2080)
        let (r, _, e) = run_sc(&sc, &["-j", r"\\server\share\dir", "j4"], "");
        assert_eq!(r, 1);
        assert!(e.contains("local path"), "err={e}");
        assert!(sc.path("j4").symlink_metadata().is_err());
        let (r, _, e) = run_sc(&sc, &["-j", r"\\?\UNC\server\share\dir", "j5"], "");
        assert_eq!(r, 1);
        assert!(e.contains("local path"), "err={e}");
        assert!(sc.path("j5").symlink_metadata().is_err());
    }

    #[cfg(windows)]
    #[test]
    fn junction_target_is_not_validated() {
        // Issue #2080: like mklink /j, -j creates the junction whatever
        // the target is — missing, a file, or a symlink to a directory.
        let sc = setup("ln-junction-dangling");
        // dangling target, and -jv prints exactly one line with the
        // operand spelled as given (no "target does not exist" warning)
        let (r, out, e) = run_sc(&sc, &["-jv", "nowhere", "jlink"], "");
        assert_eq!(r, 0, "err={e}");
        assert_eq!(out, "'jlink' -> 'nowhere'\n");
        assert!(sc.path("jlink").symlink_metadata().is_ok());

        // once the target appears later, the junction resolves into it
        std::fs::create_dir(sc.path("nowhere")).unwrap();
        std::fs::write(sc.path("nowhere/late.txt"), b"late").unwrap();
        assert_eq!(
            std::fs::read_to_string(sc.path("jlink/late.txt")).unwrap(),
            "late"
        );

        // file target: no type check either
        let (r, _, e) = run_sc(&sc, &["-j", "a", "jfile"], "");
        assert_eq!(r, 0, "err={e}");
        assert!(sc.path("jfile").symlink_metadata().is_ok());

        // directory operand still receives the link, as with -s
        let (r, _, e) = run_sc(&sc, &["-j", "nowhere", "dd"], "");
        assert_eq!(r, 0, "err={e}");
        assert!(sc.path("dd/nowhere").symlink_metadata().is_ok());

        // rm -r on a dangling junction removes only the link itself
        let mut rm_io = MemIo::new("");
        let rm_args: Vec<OsString> = vec![OsString::from("-r"), OsString::from("jlink")];
        let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
        assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
        assert!(sc.path("jlink").symlink_metadata().is_err());
    }

    #[cfg(windows)]
    #[test]
    fn junction_to_directory_symlink_and_file_target_rm_r() {
        // A junction whose target is a symlink to a directory is fine
        // (symlink_metadata().is_dir() used to reject it, issue #2080).
        // Creating the directory symlink needs Developer Mode; skip
        // softly where the privilege is absent, like symlink_mode.
        let sc = setup("ln-junction-symlink-target");
        std::fs::create_dir_all(sc.path("realdir")).unwrap();
        std::fs::write(sc.path("realdir/inside.txt"), b"via-link").unwrap();
        let (r, _, _) = run_sc(&sc, &["-s", "realdir", "dirlink"], "");
        if r != 0 || sc.path("dirlink").symlink_metadata().is_err() {
            return;
        }
        let (r, _, e) = run_sc(&sc, &["-j", "dirlink", "jdir"], "");
        assert_eq!(r, 0, "err={e}");
        assert_eq!(
            std::fs::read_to_string(sc.path("jdir/inside.txt")).unwrap(),
            "via-link"
        );

        // rm -r on a junction pointing at a FILE removes only the
        // junction; the file target is untouched (issue #2080 regression)
        let (r, _, e) = run_sc(&sc, &["-j", "a", "jfile"], "");
        assert_eq!(r, 0, "err={e}");
        let mut rm_io = MemIo::new("");
        let rm_args: Vec<OsString> = vec![OsString::from("-r"), OsString::from("jfile")];
        let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
        assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
        assert!(sc.path("jfile").symlink_metadata().is_err());
        assert_eq!(std::fs::read_to_string(sc.path("a")).unwrap(), "aaa");

        #[cfg(windows)]
        {
            // Dangling target: succeeds with rc 0 and -v prints original operand
            let (r, out, e) = run_sc(&sc, &["-jv", "nowhere", "j_dangling"], "");
            assert_eq!(r, 0, "err={e}");
            assert!(out.contains("'j_dangling' -> 'nowhere'"), "out={out}");

            // Regular file target: succeeds with rc 0 (mklink /j parity)
            let (r, out, e) = run_sc(&sc, &["-jv", "a", "j_file"], "");
            assert_eq!(r, 0, "err={e}");
            assert!(out.contains("'j_file' -> 'a'"), "out={out}");

            // Cleanup junctions safely without touching target files
            let mut rm_io = MemIo::new("");
            let rm_args: Vec<OsString> = vec![
                OsString::from("-r"),
                OsString::from("j_dangling"),
                OsString::from("j_file"),
            ];
            let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
            assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
            assert!(sc.path("a").exists());
        }
    }

    #[test]
    fn junction_mount_point_reparse_buffer_layout() {
        let subst: Vec<u16> = r"\??\C:\tmp\dir".encode_utf16().collect();
        let print: Vec<u16> = r"C:\tmp\dir".encode_utf16().collect();
        let buf = fs_win::mount_point_reparse_buffer(&subst, &print);
        let u32_at = |off: usize| u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        let u16_at = |off: usize| u16::from_le_bytes(buf[off..off + 2].try_into().unwrap());
        assert_eq!(u32_at(0), 0xA000_0003);
        assert_eq!(u16_at(4) as usize, 8 + (subst.len() + print.len() + 2) * 2);
        assert_eq!(u16_at(6), 0);
        assert_eq!(u16_at(8), 0);
        assert_eq!(u16_at(10) as usize, subst.len() * 2);
        assert_eq!(u16_at(12) as usize, (subst.len() + 1) * 2);
        assert_eq!(u16_at(14) as usize, print.len() * 2);
    }

    #[cfg(windows)]
    #[test]
    fn junction_creates_directory_link_and_rm_r_preserves_target() {
        let sc = setup("ln-junction-live");
        std::fs::create_dir_all(sc.path("sub")).unwrap();
        std::fs::write(sc.path("sub/inside.txt"), b"keep-me").unwrap();

        let (r, out, e) = run_sc(&sc, &["-j", "-v", "sub", "jdir"], "");
        assert_eq!(r, 0, "err={e}");
        assert!(out.contains("'jdir' -> 'sub'"), "out={out}");
        assert_eq!(
            std::fs::read_to_string(sc.path("jdir/inside.txt")).unwrap(),
            "keep-me"
        );

        // Overwrite existing junction with -jf
        std::fs::create_dir_all(sc.path("sub2")).unwrap();
        std::fs::write(sc.path("sub2/other.txt"), b"second").unwrap();
        let (r, _, e) = run_sc(&sc, &["-jf", "sub2", "jdir"], "");
        assert_eq!(r, 0, "err={e}");
        assert_eq!(
            std::fs::read_to_string(sc.path("jdir/other.txt")).unwrap(),
            "second"
        );

        // rm -r on the junction must delete only the junction, leaving sub2 intact
        let mut rm_io = MemIo::new("");
        let rm_args: Vec<OsString> = vec![OsString::from("-r"), OsString::from("jdir")];
        let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
        assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
        assert!(!sc.path("jdir").exists());
        assert_eq!(
            std::fs::read_to_string(sc.path("sub2/other.txt")).unwrap(),
            "second"
        );
    }

    #[test]
    fn backup_existing_and_numbered_pick_next_version() {
        let sc = setup("ln-2136-backup");
        std::fs::write(sc.path("src"), b"new").unwrap();
        std::fs::write(sc.path("dst"), b"v0").unwrap();
        let (r, _, e) = run_sc(&sc, &["-f", "--backup=existing", "src", "dst"], "");
        assert_eq!(r, 0, "err={e}");
        assert_eq!(std::fs::read_to_string(sc.path("dst~")).unwrap(), "v0");

        std::fs::write(sc.path("dst.~1~"), b"b1").unwrap();
        std::fs::write(sc.path("dst.~2~"), b"b2").unwrap();
        std::fs::remove_file(sc.path("dst")).unwrap();
        std::fs::write(sc.path("dst"), b"v3").unwrap();
        let (r, _, e) = run_sc(&sc, &["-f", "--backup=existing", "src", "dst"], "");
        assert_eq!(r, 0, "err={e}");
        assert_eq!(std::fs::read_to_string(sc.path("dst.~1~")).unwrap(), "b1");
        assert_eq!(std::fs::read_to_string(sc.path("dst.~2~")).unwrap(), "b2");
        assert_eq!(std::fs::read_to_string(sc.path("dst.~3~")).unwrap(), "v3");

        std::fs::remove_file(sc.path("dst")).unwrap();
        std::fs::write(sc.path("dst"), b"v4").unwrap();
        let (r, _, e) = run_sc(&sc, &["-f", "--backup=numbered", "src", "dst"], "");
        assert_eq!(r, 0, "err={e}");
        assert_eq!(std::fs::read_to_string(sc.path("dst.~4~")).unwrap(), "v4");
    }

    #[test]
    fn is_existing_dir_respects_no_dereference() {
        let sc = setup("ln-2138-noderef");
        std::fs::create_dir_all(sc.path("realdir")).unwrap();
        let target = sc.path("realdir");
        let link = sc.path("dirlink");
        #[cfg(unix)]
        let res = std::os::unix::fs::symlink(&target, &link);
        #[cfg(windows)]
        let res = std::os::windows::fs::symlink_dir(&target, &link);
        if res.is_err() {
            return;
        }
        let ctx = sc.ctx();
        assert!(is_existing_dir(&ctx, "dirlink", false));
        assert!(!is_existing_dir(&ctx, "dirlink", true));
    }
}
