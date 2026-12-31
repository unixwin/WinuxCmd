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
mod tests;
