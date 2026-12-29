//! `install` — copy files and set attributes (`#1488`).
//!
//! Ported from `src/commands/install.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use winux_core::{tr, CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::childproc::{self, ChildResolve};
use crate::{fs_win, fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('b'), long: "", takes_value: false },
    OptSpec { short: None, long: "backup", takes_value: true },
    OptSpec { short: Some('c'), long: "", takes_value: false },
    OptSpec { short: Some('C'), long: "compare", takes_value: false },
    OptSpec { short: Some('d'), long: "directory", takes_value: false },
    OptSpec { short: Some('D'), long: "", takes_value: false },
    OptSpec { short: Some('g'), long: "group", takes_value: true },
    OptSpec { short: Some('m'), long: "mode", takes_value: true },
    OptSpec { short: Some('o'), long: "owner", takes_value: true },
    OptSpec { short: Some('p'), long: "preserve-timestamps", takes_value: false },
    OptSpec { short: Some('s'), long: "strip", takes_value: false },
    OptSpec { short: None, long: "debug", takes_value: false },
    OptSpec { short: None, long: "strip-program", takes_value: true },
    OptSpec { short: Some('S'), long: "suffix", takes_value: true },
    OptSpec { short: Some('t'), long: "target-directory", takes_value: true },
    OptSpec { short: Some('T'), long: "no-target-directory", takes_value: false },
    OptSpec { short: Some('v'), long: "verbose", takes_value: false },
    OptSpec { short: None, long: "preserve-context", takes_value: false },
    OptSpec { short: Some('Z'), long: "", takes_value: false },
    OptSpec { short: None, long: "context", takes_value: true },
];

const HELP: &str = "\
Usage: install [OPTION]... [-T] SOURCE DEST
  or:  install [OPTION]... SOURCE... DIRECTORY
  or:  install [OPTION]... -t DIRECTORY SOURCE...
  or:  install [OPTION]... -d DIRECTORY...

This install program copies files (often just compiled) into destination
locations you choose.

  -b                  like --backup but does not accept an argument
      --backup[=CONTROL]  make a backup of each existing destination file
  -c                  (ignored)
  -C, --compare       compare each pair of source and destination files, and
                        in some cases, do not modify the destination at all
  -d, --directory     treat all arguments as directory names; create all
                        components of the specified directories
  -D                  create all leading components of DEST except the last,
                        or all components of --target-directory,
                        then copy SOURCE to DEST
  -g, --group=GROUP   set group ownership, instead of process' current group
  -m, --mode=MODE     set permission mode (as in chmod), instead of rwxr-xr-x
  -o, --owner=OWNER   set ownership (super-user only)
  -p, --preserve-timestamps  apply access/modification times of SOURCE files
                        to corresponding destination files
  -s, --strip         strip symbol tables
      --strip-program=PROGRAM  program used to strip binaries
  -S, --suffix=SUFFIX override the usual backup suffix
  -t, --target-directory=DIRECTORY  copy all SOURCE arguments into DIRECTORY
  -T, --no-target-directory  treat DEST as a normal file
  -v, --verbose       print the name of each directory as it is created
      --preserve-context  preserve SELinux security context
  -Z                      set SELinux security context of destination
                            file and each created directory to default type
      --context[=CTX]     like -Z, or if CTX is specified then set the
                            SELinux or SMACK security context to CTX
      --help          display this help and exit
      --version       output version information and exit
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackupControl {
    None,
    Simple,
    Numbered,
    Existing,
}

fn backup_type_error(ambiguous: bool, raw: &str, from_env: bool) -> String {
    let kind = if ambiguous {
        "ambiguous argument '"
    } else {
        "invalid argument '"
    };
    // GNU names the source of the bad value: a value read from the
    // environment is reported against '$VERSION_CONTROL', an option argument
    // against 'backup type'.
    let origin = if from_env {
        "$VERSION_CONTROL"
    } else {
        "backup type"
    };
    format!(
        "{kind}{raw}' for '{origin}'\n\
         Valid arguments are:\n\
         \x20 - 'none', 'off'\n\
         \x20 - 'simple', 'never'\n\
         \x20 - 'existing', 'nil'\n\
         \x20 - 'numbered', 't'\n\
         Try 'install --help' for more information."
    )
}

fn parse_backup_control(raw: &str, ctx: &Ctx) -> Result<BackupControl, String> {
    parse_backup_control_from(raw, ctx, false)
}

fn parse_backup_control_from(
    raw: &str,
    ctx: &Ctx,
    from_env: bool,
) -> Result<BackupControl, String> {
    const NAMES: &[(&str, BackupControl)] = &[
        ("none", BackupControl::None),
        ("off", BackupControl::None),
        ("simple", BackupControl::Simple),
        ("never", BackupControl::Simple),
        ("existing", BackupControl::Existing),
        ("nil", BackupControl::Existing),
        ("numbered", BackupControl::Numbered),
        ("t", BackupControl::Numbered),
    ];
    for &(name, ctrl) in NAMES {
        if raw == name {
            return Ok(ctrl);
        }
    }
    if raw.is_empty() {
        if let Some(env_val) = ctx.env.get("VERSION_CONTROL") {
            let s = env_val.to_string_lossy();
            if !s.is_empty() {
                return parse_backup_control_from(&s, ctx, true);
            }
        }
        return Ok(BackupControl::Existing);
    }
    let mut matches = 0usize;
    let mut matched = BackupControl::None;
    for &(name, ctrl) in NAMES {
        if name.starts_with(raw) {
            matches += 1;
            matched = ctrl;
        }
    }
    if matches == 1 {
        Ok(matched)
    } else {
        Err(backup_type_error(matches > 1, raw, from_env))
    }
}

fn quote_mode_text(text: &str) -> String {
    let mut out = String::from("'");
    for b in text.bytes() {
        if b < 0x20 || b == 0x7f {
            out.push_str(&format!("\\{b:03o}"));
        } else {
            out.push(b as char);
        }
    }
    out.push('\'');
    out
}

fn parse_install_mode(text: &str) -> Result<u32, String> {
    if text.is_empty() {
        return Ok(0o755);
    }
    // install evaluates symbolic permissions against an empty mode.
    let spec = crate::modemap::parse_mode_spec(text)
        .map_err(|_| format!("invalid mode {}", quote_mode_text(text)))?;
    Ok(crate::modemap::eval_spec(0, false, &spec, 0))
}

fn installed_mode(path: &Path) -> Option<u32> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode() & 0o7777)
    }
    #[cfg(not(unix))]
    {
        Some(crate::modemap::current_mode(path))
    }
}

fn apply_mode_state(ctx: &Ctx, path: &str, mode: u32) -> bool {
    let resolved = fsutil::resolve(ctx, path);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(resolved, fs::Permissions::from_mode(mode)).is_ok()
    }
    #[cfg(not(unix))]
    {
        // Preserve the existing attribute fallback on volumes without ACLs.
        // Record even 0644: an executable suffix would synthesize 0755.
        if crate::modemap::apply_mode_dir(&resolved, mode).is_err() {
            return false;
        }
        let is_dir = resolved.is_dir();
        let _ = fs_win::apply_acl_mode_path(&resolved, mode, is_dir);
        #[cfg(windows)]
        if !is_dir && fs_win::acl_mode_path(&resolved).is_none() {
            // Write the stream before restoring read-only. On FAT both
            // markers can be unavailable, leaving only the attribute.
            if crate::modemap::apply_mode_dir(&resolved, 0o600).is_ok() {
                let _ = fs_win::write_install_mode(&resolved, mode);
            }
            return crate::modemap::apply_mode_dir(&resolved, mode).is_ok();
        }
        true
    }
}

fn create_directories_gnu(
    ctx: &Ctx,
    path: &str,
    created: &mut Vec<String>,
) -> Result<(), std::io::Error> {
    let mut cur = String::new();
    let chars: Vec<char> = path.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        cur.push(ch);
        let at_sep = ch == '/' || ch == '\\';
        let last = idx + 1 == chars.len();
        if !at_sep && !last {
            continue;
        }
        let comp = if at_sep {
            &cur[..cur.len() - ch.len_utf8()]
        } else {
            &cur[..]
        };
        if comp.is_empty() || comp == "." || comp == ".." {
            continue;
        }
        let cb = comp.as_bytes();
        if cb.len() == 2 && cb[1] == b':' {
            continue;
        }
        let resolved = fsutil::resolve(ctx, comp);
        if let Ok(meta) = fs::metadata(&resolved) {
            if !meta.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotADirectory,
                    "Not a directory",
                ));
            }
            continue;
        }
        match fs::create_dir(&resolved) {
            Ok(()) => created.push(comp.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Ok(meta) = fs::metadata(&resolved) {
                    if meta.is_dir() {
                        continue;
                    }
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn is_stdin_alias(source: &str) -> bool {
    matches!(source, "/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
}

fn copy_stdin_to_dest(ctx: &Ctx, io: &mut Io, dest: &str) -> std::io::Result<()> {
    let resolved = fsutil::resolve(ctx, dest);
    let mut out = File::create(&resolved)?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = io.stdin.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
    }
    Ok(())
}

/// GNU copy.c `same_name`: the operands name the same file when their
/// canonicalized absolute spellings match. Canonicalizing resolves symlinks,
/// so a source that reaches the destination through a link *is* the same
/// name; hard links under different names are *not* (canonicalize resolves
/// links, it does not merge distinct directory entries), which is why this
/// compares paths rather than inodes. When either operand cannot be
/// canonicalized (e.g. a not-yet-existing destination), fall back to the
/// folded lexical spelling.
fn same_name(ctx: &Ctx, source: &str, dest: &str) -> bool {
    let resolved_source = fsutil::resolve(ctx, source);
    let resolved_dest = fsutil::resolve(ctx, dest);
    if let (Ok(canon_source), Ok(canon_dest)) = (
        fs::canonicalize(&resolved_source),
        fs::canonicalize(&resolved_dest),
    ) {
        return path_spellings_equal(&canon_source, &canon_dest);
    }
    path_spellings_equal(&resolved_source, &resolved_dest)
}

/// Component-wise comparison of two absolute paths, case-insensitive on
/// Windows.
fn path_spellings_equal(lhs_path: &std::path::Path, rhs_path: &std::path::Path) -> bool {
    let mut lhs = lhs_path.components();
    let mut rhs = rhs_path.components();
    loop {
        match (lhs.next(), rhs.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) => {
                let (a, b) = (a.as_os_str(), b.as_os_str());
                let equal = if cfg!(windows) {
                    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
                } else {
                    a == b
                };
                if !equal {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// GNU install copies through an unlink of an existing destination (unlike a
/// plain overwrite). That is what lets a read-only destination be replaced and
/// what keeps a second hard link to the old inode intact. FILE_ATTRIBUTE_READONLY
/// blocks DeleteFileW, so clear it first (POSIX directory permissions decide,
/// not the file mode).
fn remove_existing_destination(ctx: &Ctx, dest: &str) -> std::io::Result<()> {
    let resolved = fsutil::resolve(ctx, dest);
    let meta = fs::symlink_metadata(&resolved)?;
    if meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Is a directory",
        ));
    }
    if meta.permissions().readonly() {
        let mut perms = meta.permissions();
        perms.set_readonly(false);
        let _ = fs::set_permissions(&resolved, perms);
    }
    fs::remove_file(&resolved)
}

fn files_match(ctx: &Ctx, lhs: &str, rhs: &str) -> bool {
    let lp = fsutil::resolve(ctx, lhs);
    let rp = fsutil::resolve(ctx, rhs);
    let Ok(lmeta) = fs::metadata(&lp) else {
        return false;
    };
    let Ok(rmeta) = fs::metadata(&rp) else {
        return false;
    };
    if lmeta.len() != rmeta.len() {
        return false;
    }
    let Ok(mut lf) = File::open(&lp) else {
        return false;
    };
    let Ok(mut rf) = File::open(&rp) else {
        return false;
    };
    let mut lbuf = [0u8; 64 * 1024];
    let mut rbuf = [0u8; 64 * 1024];
    loop {
        let Ok(lg) = lf.read(&mut lbuf) else {
            return false;
        };
        let Ok(rg) = rf.read(&mut rbuf) else {
            return false;
        };
        if lg != rg || lbuf[..lg] != rbuf[..rg] {
            return false;
        }
        if lg == 0 {
            return true;
        }
    }
}

fn max_numbered_backup(ctx: &Ctx, dest: &str) -> usize {
    let resolved = fsutil::resolve(ctx, dest);
    let dir = match resolved.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let Some(base_os) = resolved.file_name() else {
        return 0;
    };
    let base = base_os.to_string_lossy();
    let prefix = format!("{base}.~");
    let mut max_ver = 0usize;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) || name.len() <= prefix.len() + 1 || !name.ends_with('~') {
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

fn numbered_backup_path(ctx: &Ctx, dest: &str) -> String {
    format!("{dest}.~{}~", max_numbered_backup(ctx, dest) + 1)
}

fn select_backup_path(ctx: &Ctx, dest: &str, ctrl: BackupControl, suffix: &str) -> String {
    match ctrl {
        BackupControl::Numbered => numbered_backup_path(ctx, dest),
        BackupControl::Existing => {
            if max_numbered_backup(ctx, dest) > 0 {
                numbered_backup_path(ctx, dest)
            } else {
                format!("{dest}{suffix}")
            }
        }
        BackupControl::Simple | BackupControl::None => format!("{dest}{suffix}"),
    }
}

fn account_resolves(name: &str) -> bool {
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    #[cfg(windows)]
    {
        return crate::chown::lookup_account(name).is_some();
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

#[cfg(windows)]
fn preserve_timestamps(ctx: &Ctx, source: &str, dest: &str) -> Result<(), String> {
    let meta = fs_win::file_meta(ctx, source, false)
        .map_err(|e| fsutil::reason(&std::io::Error::from_raw_os_error(e as i32)).to_string())?;
    fs_win::set_file_times(
        ctx,
        dest,
        None,
        Some(meta.atime),
        Some(meta.mtime),
        false,
        false,
    )
    .map_err(|e| fsutil::reason(&std::io::Error::from_raw_os_error(e as i32)).to_string())
}

#[cfg(not(windows))]
fn preserve_timestamps(_ctx: &Ctx, _source: &str, _dest: &str) -> Result<(), String> {
    Ok(())
}

/// GNU's `--context` is an `optional_argument` long option (install.c 9.4): the
/// BARE spelling never consumes the next word and lands in the `-Z` face
/// (default context — silent on a kernel without SELinux), while
/// `--context=CTX` with an attached value, an empty one included, names a
/// context and warns (#1987 item 9). argopt only models the attached form,
/// so the bare spelling (and its unambiguous abbreviations, `--con` upwards)
/// is rewritten to `-Z`, which is what GNU treats it as; the attached form
/// reaches the parser unchanged.
///
/// Only option positions are rewritten. getopt hands the word after a
/// value-taking option to that option whatever it looks like, so in
/// `--backup=simple -S --context src dst` the suffix is `--context` and the
/// backup is `dst--context` (probed 9.4); a pre-existing `dst-Z` is not
/// touched. The pass used to rewrite that word too, and the backup became
/// `dst-Z` (#2202 review); `-m --context` was reported as `-Z` as well.
fn normalize_optional_long_args(args: &[OsString]) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len());
    let mut after_dd = false;
    let mut value_next = false;
    for arg in args {
        let s = arg.to_string_lossy();
        if after_dd || value_next {
            // Past `--`, or the word that belongs to the option before it.
            out.push(arg.clone());
            value_next = false;
            continue;
        }
        if s == "--" {
            after_dd = true;
            out.push(arg.clone());
            continue;
        }
        if let Some(rest) = s.strip_prefix("--") {
            if !rest.contains('=') && !rest.is_empty() {
                if "backup".starts_with(rest) {
                    out.push(OsString::from("-b"));
                    continue;
                }
                if rest.len() >= 3 && "context".starts_with(rest) {
                    out.push(OsString::from("-Z"));
                    continue;
                }
            }
        }
        value_next = takes_next_word(&s);
        out.push(arg.clone());
    }
    out
}

/// Whether the word after `token` is that option's argument: a long option
/// with a value and none attached (`--suffix x`, an abbreviation included),
/// or a short one ending a cluster (`-S x`, `-vg x`). `--backup` and
/// `--context` never are: their argument is optional and attached only.
fn takes_next_word(token: &str) -> bool {
    if let Some(rest) = token.strip_prefix("--") {
        if rest.is_empty() || rest.contains('=') {
            return false;
        }
        let mut matches = OPTS.iter().filter(|o| o.long.starts_with(rest));
        let selected = OPTS.iter().find(|o| o.long == rest).or_else(|| {
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        });
        return selected.is_some_and(|o| o.takes_value && !matches!(o.long, "backup" | "context"));
    }
    let Some(short) = token.strip_prefix('-') else {
        return false;
    };
    if short.is_empty() {
        return false;
    }
    let mut chars = short.chars();
    while let Some(c) = chars.next() {
        match OPTS.iter().find(|o| o.short == Some(c)) {
            Some(o) if o.takes_value => return chars.next().is_none(),
            Some(_) => {}
            None => return false,
        }
    }
    false
}

/// GNU's `--debug` copy-mechanism line (`emit_debug`, copy.c 9.4), printed
/// on stdout once per data copy. The three fields are what GNU's *runtime
/// probe* found for the copy it just made, so they are the one part of the
/// line that is platform- rather than program-shaped:
///
/// * `copy offload` — GNU's `yes` means `copy_file_range(2)` carried the
///   data, which is so whenever the kernel can offload for that source: a
///   regular file on ext4, or `/dev/stdin` when stdin is one (both probed
///   9.4); through a pipe it reports `unsupported`. This port copies through
///   Win32 `CopyFileExW` or a plain read/write loop and never asks for a
///   kernel offload, which is that same `unsupported` state.
/// * `reflink` — NTFS has no reflink; GNU prints `unsupported` for ext4
///   for the same reason.
/// * `sparse detection` — install never seeks for holes: `no`.
///
/// The probed oracle prints `copy offload: yes` for every regular-file copy,
/// so a byte comparison against it would fail on that one token; claiming
/// `yes` here would describe WSL's kernel rather than this copy path. The
/// gate therefore scores the debug faces whose stdout carries the line in
/// `exit` mode (the line's placement is unit-pinned instead), and the
/// failed-copy face — `unknown` on both sides — strictly.
///
/// The three fields are bindings of one catalogued sentence, as they are
/// three arguments of one `printf` in GNU.
fn copy_mechanism_line(copied: bool, ctx: &Ctx) -> String {
    // `unknown` throughout when the copy failed before any data moved
    // (probed 9.4: `install --debug s nodir/d`).
    let (offload, reflink, sparse) = if copied {
        ("unsupported", "unsupported", "no")
    } else {
        ("unknown", "unknown", "unknown")
    };
    tr!(
        ctx,
        "command.install.debug.copy_mechanism",
        "copy offload: {offload}, reflink: {reflink}, sparse detection: {sparse}",
        offload = offload,
        reflink = reflink,
        sparse = sparse
    )
}

/// `error (0, errno, _("cannot create regular file %s"), quoteaf (dst_path))`
/// (install.c 9.4): the catalogued sentence, the system reason after it, the
/// program name in front - the three parts GNU's `error` prints too.
fn cannot_create_regular_file(dest: &str, reason: &str, ctx: &Ctx) -> String {
    let message = tr!(
        ctx,
        "command.install.error.cannot_create_regular_file",
        "cannot create regular file '{dest}'",
        dest = dest
    );
    format!("install: {message}: {reason}")
}

pub fn install_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let norm_args = normalize_optional_long_args(args);
    let parsed = match argopt::parse("install", &norm_args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    // The SELinux context faces carry GNU's own per-form wording (probed
    // coreutils 9.4 on a non-SELinux kernel, #1987 item 9), one warning per
    // occurrence and in argv order, exactly as GNU's getopt loop emits them
    // while it walks the options — which is why they come before every other
    // diagnostic below (GNU: `--preserve-context -m bogus` prints the warning
    // and then `invalid mode`):
    //   `--context=CTX` with an attached value (an empty one included) names
    //     a context and warns lowercase;
    //   a bare `--context` is the `-Z` face (rewritten above) and `-Z` is
    //     silent: GNU's `is_selinux_enabled()` gate never fires for either;
    //   `--preserve-context` warns uppercase with its own sentence.
    for event in &parsed.events {
        match event.key.as_str() {
            "context" => {
                let _ = writeln!(
                    io.stderr,
                    "install: {}",
                    tr!(
                        ctx,
                        "command.install.warning.ignoring_context",
                        "warning: ignoring --context; it requires an SELinux-enabled kernel"
                    )
                );
            }
            "preserve-context" => {
                let _ = writeln!(
                    io.stderr,
                    "install: {}",
                    tr!(
                        ctx,
                        "command.install.warning.ignoring_preserve_context",
                        "WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled"
                    )
                );
            }
            // GNU's getopt loop exits at the first --help/--version it meets,
            // so an option after it is never processed.
            "help" | "version" => break,
            _ => {}
        }
    }

    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("install", "WinuxCmd")
        );
        return Ok(0);
    }

    let mut backup_control = BackupControl::None;
    let has_backup_trigger = parsed.has("b")
        || parsed.has("backup")
        || parsed.has("suffix");
    if has_backup_trigger {
        if parsed.has("backup") {
            if let Some(raw) = parsed.value_of("backup") {
                // An explicit empty argument (`--backup=`) behaves like the
                // bare `--backup`: VERSION_CONTROL decides, default existing.
                match parse_backup_control(raw, ctx) {
                    Ok(c) => backup_control = c,
                    Err(e) => {
                        let _ = writeln!(io.stderr, "install: {e}");
                        return Ok(1);
                    }
                }
            }
        } else {
            match parse_backup_control("", ctx) {
                Ok(c) => backup_control = c,
                Err(e) => {
                    let _ = writeln!(io.stderr, "install: {e}");
                    return Ok(1);
                }
            }
        }
    }

    let directory_mode = parsed.has("directory");
    let preserve_timestamps_flag = parsed.has("preserve-timestamps");
    let compare = parsed.has("compare");
    let strip = parsed.has("strip");
    let verbose = parsed.has("verbose") || parsed.has("debug");
    let create_leading_dirs = parsed.has("D");
    let no_target_directory = parsed.has("no-target-directory");
    let group = parsed.value_of("group").unwrap_or("").to_string();
    let mode_str = parsed.value_of("mode").unwrap_or("").to_string();
    let owner = parsed.value_of("owner").unwrap_or("").to_string();
    let strip_program = parsed.value_of("strip-program").unwrap_or("").to_string();

    let backup_suffix = if let Some(sfx) = parsed.value_of("suffix") {
        if !sfx.is_empty() {
            sfx.to_string()
        } else if let Some(env_sfx) = ctx.env.get("SIMPLE_BACKUP_SUFFIX") {
            let es = env_sfx.to_string_lossy();
            if !es.is_empty() {
                es.into_owned()
            } else {
                "~".to_string()
            }
        } else {
            "~".to_string()
        }
    } else if let Some(env_sfx) = ctx.env.get("SIMPLE_BACKUP_SUFFIX") {
        let es = env_sfx.to_string_lossy();
        if !es.is_empty() {
            es.into_owned()
        } else {
            "~".to_string()
        }
    } else {
        "~".to_string()
    };

    let target_dir = parsed.value_of("target-directory").unwrap_or("").to_string();
    let target_dir_count = parsed
        .events
        .iter()
        .filter(|e| e.key == "target-directory")
        .count();
    if target_dir_count > 1 {
        let _ = writeln!(
            io.stderr,
            "install: multiple target directories specified\nTry 'install --help' for more information."
        );
        return Ok(1);
    }
    if !target_dir.is_empty() && no_target_directory {
        let _ = writeln!(
            io.stderr,
            "install: cannot combine --target-directory (-t) and --no-target-directory (-T)\nTry 'install --help' for more information."
        );
        return Ok(1);
    }
    if directory_mode && strip {
        let _ = writeln!(
            io.stderr,
            "install: the strip option may not be used when installing a directory"
        );
        return Ok(1);
    }
    if directory_mode && !target_dir.is_empty() {
        let _ = writeln!(
            io.stderr,
            "install: target directory not allowed when installing a directory"
        );
        return Ok(1);
    }
    if compare && preserve_timestamps_flag {
        let _ = writeln!(
            io.stderr,
            "install: options --compare (-C) and --preserve-timestamps are mutually exclusive\nTry 'install --help' for more information."
        );
        return Ok(1);
    }
    if compare && strip {
        let _ = writeln!(
            io.stderr,
            "install: options --compare (-C) and --strip are mutually exclusive\nTry 'install --help' for more information."
        );
        return Ok(1);
    }

    if !owner.is_empty() && !account_resolves(&owner) {
        let _ = writeln!(io.stderr, "install: invalid user '{owner}'");
        return Ok(1);
    }
    if !group.is_empty() && !account_resolves(&group) {
        let _ = writeln!(io.stderr, "install: invalid group '{group}'");
        return Ok(1);
    }

    if parsed.positionals.is_empty() {
        let _ = writeln!(
            io.stderr,
            "install: missing file operand\nTry 'install --help' for more information."
        );
        return Ok(1);
    }

    let desired_mode = match parse_install_mode(&mode_str) {
        Ok(m) => m,
        Err(e) => {
            let _ = writeln!(io.stderr, "install: {e}");
            return Ok(1);
        }
    };

    if !strip_program.is_empty() && !strip {
        let _ = writeln!(
            io.stderr,
            "install: WARNING: ignoring --strip-program option as -s option was not specified"
        );
    }

    let mut compare_effective = compare;
    if compare && !mode_str.is_empty() {
        let non_permission_bits = if mode_str.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
            let mut val = 0u32;
            for b in mode_str.bytes() {
                val = (val << 3) + u32::from(b - b'0');
            }
            (val & !0o777) != 0
        } else {
            mode_str.contains(['s', 't'])
        };
        if non_permission_bits {
            let _ = writeln!(
                io.stderr,
                "install: the --compare (-C) option is ignored when you specify a mode with non-permission bits"
            );
            compare_effective = false;
        }
    }

    if !group.is_empty() {
        let _ = writeln!(io.stderr, "install: warning: --group is not supported on Windows");
    }
    if !owner.is_empty() {
        let _ = writeln!(io.stderr, "install: warning: --owner is not supported on Windows");
    }

    if directory_mode {
        let mut dir_failure = false;
        for pos in &parsed.positionals {
            let dir = pos.to_string_lossy().into_owned();
            let mut created = Vec::new();
            if let Err(e) = create_directories_gnu(ctx, &dir, &mut created) {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot create directory '{dir}': {}",
                    fsutil::reason(&e)
                );
                dir_failure = true;
                continue;
            }
            if verbose {
                for comp in created {
                    let _ = writeln!(io.stdout, "install: creating directory '{comp}'");
                }
            }
            if !apply_mode_state(ctx, &dir, desired_mode) {
                let _ = writeln!(io.stderr, "install: cannot change permissions of '{dir}'");
                dir_failure = true;
            }
        }
        return Ok(u32::from(dir_failure));
    }

    let mut sources: Vec<String> = Vec::new();
    let target: String;
    if !target_dir.is_empty() {
        for pos in &parsed.positionals {
            let arg = pos.to_string_lossy().into_owned();
            if glob::contains_wildcard(&arg) {
                if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                    if !expanded.is_empty() {
                        sources.extend(expanded);
                        continue;
                    }
                }
            }
            sources.push(arg);
        }
        target = target_dir.clone();
    } else {
        if parsed.positionals.len() == 1 {
            let first = parsed.positionals[0].to_string_lossy();
            let _ = writeln!(
                io.stderr,
                "install: missing destination file operand after '{first}'\nTry 'install --help' for more information."
            );
            return Ok(1);
        }
        for pos in &parsed.positionals[..parsed.positionals.len() - 1] {
            let arg = pos.to_string_lossy().into_owned();
            if glob::contains_wildcard(&arg) {
                if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                    if !expanded.is_empty() {
                        sources.extend(expanded);
                        continue;
                    }
                }
            }
            sources.push(arg);
        }
        target = parsed.positionals.last().unwrap().to_string_lossy().into_owned();
    }

    if no_target_directory && sources.len() > 1 {
        let _ = writeln!(
            io.stderr,
            "install: extra operand '{}'\nTry 'install --help' for more information.",
            sources[1]
        );
        return Ok(1);
    }

    let resolved_target = fsutil::resolve(ctx, &target);
    let mut target_meta = fs::metadata(&resolved_target).ok();
    let mut target_is_dir = !no_target_directory
        && target_meta.as_ref().is_some_and(|m| m.is_dir());

    if !target_dir.is_empty() {
        if !target_is_dir && create_leading_dirs {
            let mut created = Vec::new();
            let _ = create_directories_gnu(ctx, &target, &mut created);
            if verbose {
                for comp in &created {
                    let _ = writeln!(io.stdout, "install: creating directory '{comp}'");
                }
            }
            target_meta = fs::metadata(&resolved_target).ok();
            target_is_dir = target_meta.as_ref().is_some_and(|m| m.is_dir());
        }
        if !target_is_dir {
            let reason = if target_meta.is_none() {
                "No such file or directory"
            } else {
                "Not a directory"
            };
            let _ = writeln!(io.stderr, "install: failed to access '{target}': {reason}");
            return Ok(1);
        }
    }

    if !target_is_dir && sources.len() > 1 {
        let reason = if target_meta.is_none() {
            "No such file or directory"
        } else {
            "Not a directory"
        };
        let _ = writeln!(io.stderr, "install: target '{target}': {reason}");
        return Ok(1);
    }

    if no_target_directory && target_meta.as_ref().is_some_and(|m| m.is_dir()) {
        let _ = writeln!(
            io.stderr,
            "install: cannot overwrite directory '{target}' with non-directory"
        );
        return Ok(1);
    }

    let mut had_failure = false;
    for source in &sources {
        let mut dest = target.clone();
        if target_is_dir {
            let filename = match source.rfind(['/', '\\']) {
                Some(pos) => &source[pos + 1..],
                None => source.as_str(),
            };
            if !dest.is_empty() && !dest.ends_with('/') && !dest.ends_with('\\') {
                // GNU spells the joined destination with '/', never the
                // platform separator: `-v s out` prints 's' -> 'out/s'.
                dest.push('/');
            }
            dest.push_str(filename);
        }

        let resolved_dest = fsutil::resolve(ctx, &dest);
        if compare_effective
            && installed_mode(&resolved_dest) == Some(desired_mode)
            && files_match(ctx, source, &dest)
        {
            // GNU prints NOTHING for a skipped -C destination, not even
            // under `-v` (probed 9.4; the old line was the port's own
            // invention, #1987 item 7).
            continue;
        }

        if create_leading_dirs {
            if let Some(parent) = Path::new(&dest).parent() {
                let parent_str = parent.to_string_lossy();
                if !parent_str.is_empty() {
                    let mut created = Vec::new();
                    if let Err(e) = create_directories_gnu(ctx, &parent_str, &mut created) {
                        let _ = writeln!(
                            io.stderr,
                            "install: cannot create directory '{parent_str}': {}",
                            fsutil::reason(&e)
                        );
                        had_failure = true;
                        continue;
                    }
                    if verbose {
                        for comp in created {
                            let _ = writeln!(io.stdout, "install: creating directory '{comp}'");
                        }
                    }
                }
            }
        }

        let src_is_stdin = is_stdin_alias(source);
        if !src_is_stdin {
            let resolved_src = fsutil::resolve(ctx, source);
            match fs::metadata(&resolved_src) {
                Err(_) => {
                    let _ = writeln!(
                        io.stderr,
                        "install: cannot stat '{source}': No such file or directory"
                    );
                    had_failure = true;
                    continue;
                }
                Ok(m) if m.is_dir() => {
                    let _ = writeln!(io.stderr, "install: omitting directory '{source}'");
                    had_failure = true;
                    continue;
                }
                Ok(_) => {}
            }
        }

        if !src_is_stdin && same_name(ctx, source, &dest) {
            let _ = writeln!(
                io.stderr,
                "install: '{source}' and '{dest}' are the same file"
            );
            had_failure = true;
            continue;
        }

        let mut made_backup_path = String::new();
        if backup_control != BackupControl::None && resolved_dest.exists() {
            let backup_path = select_backup_path(ctx, &dest, backup_control, &backup_suffix);
            let resolved_backup = fsutil::resolve(ctx, &backup_path);
            if resolved_backup.exists() {
                let _ = fs::remove_file(&resolved_backup);
            }
            if let Err(e) = fs::rename(&resolved_dest, &resolved_backup) {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot backup '{dest}': {}",
                    fsutil::reason(&e)
                );
                had_failure = true;
                continue;
            }
            made_backup_path = backup_path;
        }

        // Replacing an existing destination unlinks it first, exactly like GNU.
        // With a backup the rename above already moved it out of the way.
        if made_backup_path.is_empty() && fs::symlink_metadata(&resolved_dest).is_ok() {
            if remove_existing_destination(ctx, &dest).is_ok() && verbose {
                let _ = writeln!(io.stdout, "removed '{dest}'");
            }
        }

        if verbose {
            if made_backup_path.is_empty() {
                let _ = writeln!(io.stdout, "'{source}' -> '{dest}'");
            } else {
                let _ = writeln!(
                    io.stdout,
                    "'{source}' -> '{dest}' (backup: '{made_backup_path}')"
                );
            }
        }

        // One data copy, two sources: the stdin aliases read the injected
        // stdin, everything else is a regular-file copy. GNU reports the copy
        // mechanism after the copy whether it succeeded or not (#1987 item 6):
        // the probe's findings once data moved, `unknown` throughout when the
        // copy failed first.
        let copied = if src_is_stdin {
            if let Err(e) = copy_stdin_to_dest(ctx, io, &dest) {
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    cannot_create_regular_file(&dest, fsutil::reason(&e), ctx)
                );
                false
            } else {
                true
            }
        } else {
            let resolved_src = fsutil::resolve(ctx, source);
            match fs::copy(&resolved_src, &resolved_dest) {
                Ok(_) => true,
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "{}",
                        cannot_create_regular_file(&dest, fsutil::reason(&e), ctx)
                    );
                    false
                }
            }
        };
        if parsed.has("debug") {
            let _ = writeln!(io.stdout, "{}", copy_mechanism_line(copied, ctx));
        }
        if !copied {
            had_failure = true;
            continue;
        }

        if strip {
            let strip_name = if strip_program.is_empty() {
                "strip"
            } else {
                strip_program.as_str()
            };
            let mut strip_failed = false;
            let mut strip_cannot_run = false;
            match childproc::resolve_child(strip_name, ctx) {
                ChildResolve::Found(launch) => {
                    let mut cmd = childproc::build_child_command(&launch, &[dest.clone()], ctx);
                    match cmd.status() {
                        Ok(st) if st.success() => {}
                        Ok(_) => strip_failed = true,
                        Err(_) => {
                            strip_failed = true;
                            strip_cannot_run = true;
                        }
                    }
                }
                _ => {
                    strip_failed = true;
                    strip_cannot_run = true;
                }
            }
            if strip_failed {
                if strip_cannot_run {
                    let _ = writeln!(
                        io.stderr,
                        "install: cannot run '{strip_name}': No such file or directory"
                    );
                }
                let _ = writeln!(io.stderr, "install: strip process terminated abnormally");
                let _ = fs::remove_file(&resolved_dest);
                had_failure = true;
                continue;
            }
        }

        if preserve_timestamps_flag {
            if let Err(reason) = preserve_timestamps(ctx, source, &dest) {
                let _ = writeln!(io.stderr, "install: cannot set timestamps for '{dest}': {reason}");
                had_failure = true;
                continue;
            }
        }

        if !apply_mode_state(ctx, &dest, desired_mode) {
            let _ = writeln!(io.stderr, "install: cannot change permissions of '{dest}'");
            had_failure = true;
            continue;
        }
    }

    Ok(u32::from(had_failure))
}

#[cfg(test)]
mod tests {
    use super::{installed_mode, parse_install_mode};
    use super::install_cmd;
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn context_after_strip_is_an_option_but_values_stay_literal() {
        for (option, expected) in [
            ("--strip", "-Z"),
            ("--strip-program", "--context"),
            ("--strip-p", "--context"),
            ("-S", "--context"),
        ] {
            let args = [OsString::from(option), OsString::from("--context")];
            assert_eq!(super::normalize_optional_long_args(&args)[1], expected);
        }
    }

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin_data: &str) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new(stdin_data);
        let rc = install_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        let (out, err) = (io.out(), io.err());
        (rc, out, err)
    }

    #[test]
    fn copy_single_file_and_verbose() {
        let sc = ScratchCtx::new("install_copy");
        fs::write(sc.path("src.txt"), b"hello install\n").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "src.txt", "dst.txt"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("dst.txt")).unwrap(), b"hello install\n");
        assert!(out.contains("'src.txt' -> 'dst.txt'"), "out={out}");
    }

    #[test]
    fn directory_mode_and_leading_dirs() {
        let sc = ScratchCtx::new("install_dirs");
        let (rc, out, err) = run_in(&sc, &["-d", "-v", "a/b/c"], "");
        assert_eq!(rc, 0, "err={err}");
        assert!(sc.path("a/b/c").is_dir());
        assert!(out.contains("install: creating directory 'a/b/c'"), "out={out}");

        fs::write(sc.path("file.bin"), b"123").unwrap();
        let (rc2, _out2, err2) = run_in(&sc, &["-D", "file.bin", "deep/sub/out.bin"], "");
        assert_eq!(rc2, 0, "err={err2}");
        assert_eq!(fs::read(sc.path("deep/sub/out.bin")).unwrap(), b"123");
    }

    #[test]
    fn readonly_survives_acl_fallback() {
        let sc=ScratchCtx::new("install-readonly-acl");
        let path=sc.path("a");
        std::fs::write(&path,b"a").unwrap();
        assert!(super::apply_mode_state(&sc.ctx(),"a",0o444));
        assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
        assert!(super::apply_mode_state(&sc.ctx(),"a",0o644));
        assert!(!std::fs::metadata(&path).unwrap().permissions().readonly());
    }

    #[test]
    fn compare_uses_all_mode_bits_and_debug_only_reports_copies() {
        let sc = ScratchCtx::new("install-mode-bits");
        assert_eq!(parse_install_mode("u=").unwrap(), 0);
        assert_eq!(parse_install_mode("u=rwx,g=rx,o=rx").unwrap(), 0o755);
        fs::write(sc.path("src"), b"same").unwrap();
        let (rc, out, err) = run_in(&sc, &["--context", "--context=x", "--debug", "src", "dst"], "");
        assert_eq!(rc, 0);
        assert!(out.contains("copy offload: unsupported"));
        assert_eq!(err.matches("ignoring --context").count(), 1);
        for mode in ["644", "444", "400"] {
            let args = ["--debug", "-C", "-m", mode, "src", "dst"];
            let (rc, out, err) = run_in(&sc, &args, "");
            assert_eq!(rc, 0, "{err}");
            assert!(out.contains("removed 'dst'"), "{out}");
            assert_eq!(installed_mode(&sc.path("dst")), Some(parse_install_mode(mode).unwrap()));
            let (rc, out, err) = run_in(&sc, &args, "");
            assert_eq!((rc, out, err), (0, String::new(), String::new()));
        }
    }

    #[test]
    fn failed_copy_has_no_debug_results() {
        let sc = ScratchCtx::new("install-failed-copy");
        fs::write(sc.path("src"), b"data").unwrap();
        let (rc, out, err) = run_in(&sc, &["--debug", "--context=", "src", "missing/dst"], "");
        assert_eq!(rc, 1);
        assert!(err.contains("ignoring --context"), "{err}");
        assert!(out.ends_with("copy offload: unknown, reflink: unknown, sparse detection: unknown\n"), "{out}");
    }

    #[test]
    fn backup_suffix_is_a_literal_even_if_it_looks_like_an_option() {
        for option in ["--suffix", "--suf", "-S", "-bS"] {
            let sc = ScratchCtx::new("install_literal_suffix");
            fs::write(sc.path("src"), b"new").unwrap();
            fs::write(sc.path("dst"), b"old").unwrap();
            let (rc, _, err) = run_in(&sc, &["-b", option, "--context", "src", "dst"], "");
            assert_eq!(rc, 0, "{option}: {err}");
            assert_eq!(fs::read(sc.path("dst--context")).unwrap(), b"old");
            assert!(!sc.path("dst-Z").exists());
        }
    }

    #[test]
    fn exact_strip_does_not_consume_the_next_option() {
        let args = ["--strip", "--backup", "--strip-program", "--context"];
        let args = args.map(OsString::from);
        let expected = ["--strip", "-b", "--strip-program", "--context"];
        assert_eq!(super::normalize_optional_long_args(&args), expected.map(OsString::from));
    }

    #[test]
    fn directory_source_fails_without_creating_a_destination() {
        let sc = ScratchCtx::new("install_directory_source");
        fs::create_dir(sc.path("dir1")).unwrap();
        let (rc, out, err) = run_in(&sc, &["dir1", "dst"], "");
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert_eq!(err, "install: omitting directory 'dir1'\n");
        assert!(!sc.path("dst").exists());
    }

    #[test]
    fn compare_and_backup() {
        let sc = ScratchCtx::new("install_cmp_bak");
        fs::write(sc.path("a.txt"), b"same").unwrap();
        fs::write(sc.path("b.txt"), b"same").unwrap();
        assert!(super::apply_mode_state(&sc.ctx(), "b.txt", 0o644));
        let (rc, out, err) = run_in(&sc, &["-C", "-v", "-m644", "a.txt", "b.txt"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!((out, err), (String::new(), String::new()));

        fs::write(sc.path("a.txt"), b"updated").unwrap();
        let (rc2, _out2, err2) = run_in(&sc, &["--backup=numbered", "a.txt", "b.txt"], "");
        assert_eq!(rc2, 0, "err={err2}");
        assert_eq!(fs::read(sc.path("b.txt")).unwrap(), b"updated");
        assert_eq!(fs::read(sc.path("b.txt.~1~")).unwrap(), b"same");
    }

    /// `--debug` is `-v` plus GNU's copy-mechanism line, printed on stdout
    /// once per data copy after that copy ran (#1987 item 6; placements
    /// probed on coreutils 9.4: after the arrow, after `-D`'s directory
    /// lines, for a stdin-alias source, and — with every field `unknown` —
    /// after a copy that failed). No copy, no line: `-d` only creates
    /// directories, a skipped `-C` destination never reaches the copy, and
    /// neither does a directory source or a same-file error.
    ///
    /// Expected bytes: the failed-copy line is the oracle's own output
    /// (`unknown` throughout when the copy fails). The successful-copy line
    /// carries this port's copy facts instead of the oracle's
    /// `copy offload: yes`, which reports WSL's kernel offload for a
    /// regular-file source and not Win32 `CopyFileExW` (`copy_mechanism_line`
    /// says why).
    #[test]
    fn debug_prints_the_copy_mechanism_line_per_copy() {
        let sc = ScratchCtx::new("install_debug");
        fs::write(sc.path("s"), b"A").unwrap();

        let (rc, out, err) = run_in(&sc, &["--debug", "s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "'s' -> 'd'\ncopy offload: unsupported, reflink: unsupported, sparse detection: no\n"
        );
        assert_eq!(err, "");

        fs::write(sc.path("d2"), b"B").unwrap();
        let (rc, out, err) = run_in(&sc, &["--debug", "s", "d2"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "removed 'd2'\n's' -> 'd2'\ncopy offload: unsupported, reflink: unsupported, sparse detection: no\n");

        let (rc, out, err) = run_in(&sc, &["--debug", "-D", "s", "a/b/d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "install: creating directory 'a'\n\
             install: creating directory 'a/b'\n\
             's' -> 'a/b/d'\n\
             copy offload: unsupported, reflink: unsupported, sparse detection: no\n"
        );

        fs::write(sc.path("d3"), b"B").unwrap();
        let (rc, out, err) = run_in(&sc, &["--debug", "-b", "s", "d3"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "'s' -> 'd3' (backup: 'd3~')\ncopy offload: unsupported, reflink: unsupported, sparse detection: no\n");

        // A stdin-alias source is a data copy too (GNU: `'/dev/stdin' -> 'd'`
        // followed by the line).
        let (rc, out, err) = run_in(&sc, &["--debug", "/dev/stdin", "d4"], "hi\n");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "'/dev/stdin' -> 'd4'\ncopy offload: unsupported, reflink: unsupported, sparse detection: no\n");
        assert_eq!(fs::read(sc.path("d4")).unwrap(), b"hi\n");

        // A failed copy still reports, `unknown` throughout.
        let (rc, out, err) = run_in(&sc, &["--debug", "s", "nodir/d"], "");
        assert_eq!(rc, 1, "out={out}");
        assert_eq!(out, "'s' -> 'nodir/d'\ncopy offload: unknown, reflink: unknown, sparse detection: unknown\n");
        assert!(
            err.contains("cannot create regular file 'nodir/d': No such file or directory"),
            "err={err}"
        );
        let (rc, out, err) = run_in(&sc, &["--debug", "/dev/stdin", "nodir/d"], "hi\n");
        assert_eq!(rc, 1, "out={out}");
        assert_eq!(out, "'/dev/stdin' -> 'nodir/d'\ncopy offload: unknown, reflink: unknown, sparse detection: unknown\n");
        assert!(
            err.contains("cannot create regular file 'nodir/d': No such file or directory"),
            "err={err}"
        );

        // No copy, no line.
        let (rc, out, err) = run_in(&sc, &["--debug", "-d", "x/y"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "install: creating directory 'x'\ninstall: creating directory 'x/y'\n"
        );
        fs::write(sc.path("same1"), b"A").unwrap();
        fs::write(sc.path("same2"), b"A").unwrap();
        // The skip requires matching mode bits even under a restrictive umask.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(sc.path("same2"), fs::Permissions::from_mode(0o644)).unwrap();
        }
        let (rc, out, err) = run_in(&sc, &["--debug", "-C", "-m", "644", "same1", "same2"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "");
        assert_eq!(err, "");
        let (rc, out, _) = run_in(&sc, &["--debug", "-d", "dirsrc"], "");
        assert_eq!(rc, 0, "out={out}");
        let (rc, out, err) = run_in(&sc, &["--debug", "dirsrc", "d"], "");
        assert_eq!(rc, 1, "out={out}");
        assert_eq!(out, "");
        assert!(err.contains("omitting directory 'dirsrc'"), "err={err}");
        let (rc, out, err) = run_in(&sc, &["--debug", "s", "s"], "");
        assert_eq!(rc, 1, "out={out}");
        assert_eq!(out, "");
        assert!(err.contains("'s' and 's' are the same file"), "err={err}");
    }

    /// The strings #1987 added to install go through the catalog seam
    /// (`command.install.warning.*`, `command.install.debug.*`,
    /// `command.install.error.*`): a translation replaces the sentence and
    /// nothing else. The `install: ` prefix, the system reason and the exit
    /// status stay the port's, as GNU's `error` keeps them.
    #[test]
    fn catalog_entries_reach_the_new_install_strings() {
        use winux_core::host::MapHost;
        use winux_core::{Ctx, MapEnv};

        let sc = ScratchCtx::new("install_i18n");
        fs::write(sc.path("s"), b"A").unwrap();
        let mut host = MapHost::default();
        for (key, text) in [
            (
                "command.install.warning.ignoring_context",
                "[ctx] ignoring --context",
            ),
            (
                "command.install.warning.ignoring_preserve_context",
                "[preserve] ignoring --preserve-context",
            ),
            (
                "command.install.debug.copy_mechanism",
                "[mechanism] {offload}/{reflink}/{sparse}",
            ),
            (
                "command.install.error.cannot_create_regular_file",
                "[failed] {dest}",
            ),
        ] {
            host.messages.insert(key.to_string(), text.to_string());
        }
        let env = MapEnv::new();
        let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);
        let run = |args: &[&str]| {
            let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
            let mut io = MemIo::new("");
            let rc = install_cmd(&owned, &mut io.split(), &ctx).unwrap();
            (rc, io.out(), io.err())
        };

        let (rc, out, err) = run(&["--context=x", "--preserve-context", "--debug", "s", "d"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            err,
            "install: [ctx] ignoring --context\ninstall: [preserve] ignoring --preserve-context\n"
        );
        assert_eq!(out, "'s' -> 'd'\n[mechanism] unsupported/unsupported/no\n");

        let (rc, out, err) = run(&["--debug", "s", "nodir/d"]);
        assert_eq!(rc, 1, "err={err}");
        assert_eq!(
            out,
            "'s' -> 'nodir/d'\n[mechanism] unknown/unknown/unknown\n"
        );
        assert!(
            err.starts_with("install: [failed] nodir/d: "),
            "the reason follows the translated sentence: {err}"
        );
    }

    /// The SELinux faces carry GNU's per-form wording on a kernel without
    /// SELinux (#1987 item 9; probed 9.4): `--context=CTX` with an attached
    /// value — an empty one, or an unambiguous abbreviation — warns lowercase;
    /// a bare `--context` is the `-Z` face and, like `-Z`, is silent;
    /// `--preserve-context` warns uppercase with its own sentence. GNU's
    /// getopt loop emits them, so there is one per occurrence, in argv order,
    /// and before every later diagnostic; `--help`/`--version` stop the loop.
    #[test]
    fn selinux_context_warnings_match_gnu_wording_and_order() {
        let sc = ScratchCtx::new("install_selinux");
        fs::write(sc.path("s"), b"A").unwrap();

        for args in [
            ["--context=foo", "s", "d"],
            ["--context=", "s", "d"],
            ["--con=x", "s", "d"],
        ] {
            let (rc, _out, err) = run_in(&sc, &args, "");
            assert_eq!(rc, 0, "{args:?}: err={err}");
            assert_eq!(
                err,
                "install: warning: ignoring --context; it requires an SELinux-enabled kernel\n",
                "{args:?}"
            );
        }
        for args in [
            ["--context", "s", "d"],
            ["--cont", "s", "d"],
            ["-Z", "s", "d"],
        ] {
            let (rc, _out, err) = run_in(&sc, &args, "");
            assert_eq!(rc, 0, "{args:?}: err={err}");
            assert_eq!(err, "", "{args:?}: the -Z face is silent");
        }

        let (rc, _out, err) = run_in(&sc, &["--preserve-context", "s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            err,
            "install: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\n"
        );

        // argv order decides the order of the two sentences...
        let (rc, _, err) = run_in(&sc, &["--preserve-context", "--context=foo", "s", "d"], "");
        assert_eq!(rc, 0);
        assert_eq!(err, "install: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\ninstall: warning: ignoring --context; it requires an SELinux-enabled kernel\n");
        let (rc, _, err) = run_in(&sc, &["--context=foo", "--preserve-context", "s", "d"], "");
        assert_eq!(rc, 0);
        assert_eq!(err, "install: warning: ignoring --context; it requires an SELinux-enabled kernel\ninstall: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\n");

        // ...and every occurrence warns.
        let (rc, _, err) = run_in(
            &sc,
            &["--preserve-context", "--preserve-context", "s", "d"],
            "",
        );
        assert_eq!(rc, 0);
        assert_eq!(err, "install: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\ninstall: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\n");
        let (rc, _, err) = run_in(&sc, &["--context=foo", "--context=bar", "s", "d"], "");
        assert_eq!(rc, 0);
        assert_eq!(err, "install: warning: ignoring --context; it requires an SELinux-enabled kernel\ninstall: warning: ignoring --context; it requires an SELinux-enabled kernel\n");

        // The warnings are getopt's: they precede the diagnostics that follow.
        let (rc, _, err) = run_in(&sc, &["--preserve-context", "-m", "bogus", "s", "d"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "install: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\ninstall: invalid mode 'bogus'\n");
        let (rc, _, err) = run_in(&sc, &["-m", "bogus", "--preserve-context", "s", "d"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "install: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\ninstall: invalid mode 'bogus'\n");
        let (rc, _, err) = run_in(&sc, &["--preserve-context"], "");
        assert_eq!(rc, 1);
        assert!(
            err.starts_with("install: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\n")
                && err.contains("install: missing file operand\n"),
            "err={err}"
        );

        // --help ends the option loop: nothing after it is processed.
        let (rc, out, err) = run_in(&sc, &["--help", "--preserve-context"], "");
        assert_eq!(rc, 0);
        assert!(
            out.starts_with("Usage: install [OPTION]... [-T] SOURCE DEST"),
            "out={out}"
        );
        assert_eq!(err, "");
        let (rc, _out, err) = run_in(&sc, &["--preserve-context", "--help"], "");
        assert_eq!(rc, 0);
        assert_eq!(
            err,
            "install: WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled\n"
        );
    }

    /// getopt hands the word after a value-taking option to that option
    /// whatever it looks like (probed 9.4): `-S --context` is the suffix
    /// `--context`, so the backup is `d--context` and a pre-existing `d-Z`
    /// is not touched. The bare-spelling pass used to rewrite that word
    /// too, and `--backup=simple -S --context` backed up to `d-Z`, removing
    /// what was there (#2202 review).
    #[test]
    fn a_value_word_is_never_rewritten_as_the_bare_option() {
        let sc = ScratchCtx::new("install_value_words");
        for (s, d) in [("s", "d"), ("s2", "d2"), ("s3", "d3"), ("s5", "d5")] {
            fs::write(sc.path(s), b"s\n").unwrap();
            fs::write(sc.path(d), b"d\n").unwrap();
        }
        fs::write(sc.path("d-Z"), b"z\n").unwrap();

        let (rc, out, err) = run_in(
            &sc,
            &["-v", "--backup=simple", "-S", "--context", "s", "d"],
            "",
        );
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "'s' -> 'd' (backup: 'd--context')\n");
        assert_eq!(fs::read(sc.path("d--context")).unwrap(), b"d\n");
        assert_eq!(
            fs::read(sc.path("d-Z")).unwrap(),
            b"z\n",
            "a pre-existing d-Z is not the backup"
        );

        let (rc, out, err) = run_in(&sc, &["-v", "-b", "-S", "--backup", "s2", "d2"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "'s2' -> 'd2' (backup: 'd2--backup')\n");

        let (rc, out, err) = run_in(
            &sc,
            &["-v", "--backup=simple", "--suf", "--context", "s3", "d3"],
            "",
        );
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "'s3' -> 'd3' (backup: 'd3--context')\n");

        // `--` itself can be that word.
        let (rc, out, err) = run_in(&sc, &["-v", "--backup=simple", "-S", "--", "s5", "d5"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "'s5' -> 'd5' (backup: 'd5--')\n");

        // The diagnostics name the word the option was given.
        for (args, message) in [
            (
                vec!["-m", "--context", "s", "d"],
                "install: invalid mode '--context'\n",
            ),
            (
                vec!["-vg", "--context", "s", "d"],
                "install: invalid group '--context'\n",
            ),
            (
                vec!["-t", "--backup", "s"],
                "install: failed to access '--backup': No such file or directory\n",
            ),
        ] {
            let (rc, _out, err) = run_in(&sc, &args, "");
            assert_eq!(rc, 1, "{args:?}: err={err}");
            assert_eq!(err, message, "{args:?}");
        }
    }

    #[test]
    fn dash_is_a_name_and_redirected_input_preserves_control_bytes() {
        let sc = ScratchCtx::new("install-dash");
        assert_eq!(run_in(&sc, &["-", "out"], "pipe").0, 1);
        fs::write(sc.path("-"), b"literal").unwrap();
        assert_eq!(run_in(&sc, &["-", "out"], "pipe").0, 0);
        assert_eq!(fs::read(sc.path("out")).unwrap(), b"literal");
        assert_eq!(run_in(&sc, &["/dev/stdin", "out"], "a\x04\x1ab").0, 0);
        assert_eq!(fs::read(sc.path("out")).unwrap(), b"a\x04\x1ab");
    }

    #[cfg(windows)]
    #[test]
    fn stream_fallback_survives_rename_and_rejects_stale_attributes() {
        let sc = ScratchCtx::new("install-stream");
        let path = sc.path("plain");
        fs::write(&path, b"data").unwrap();
        crate::fs_win::write_install_mode(&path, 0o750).unwrap();
        fs::rename(&path, sc.path("renamed")).unwrap();
        let path = sc.path("renamed");
        assert_eq!(installed_mode(&path), Some(0o750));
        crate::modemap::apply_mode_dir(&path, 0o400).unwrap();
        assert_eq!(crate::fs_win::read_install_mode(&path), None);
    }

    #[test]
    fn mode_readonly_and_stdin_copy() {
        let sc = ScratchCtx::new("install_mode_stdin");
        let (rc, _out, err) = run_in(&sc, &["-m", "0444", "/dev/stdin", "ro.txt"], "from stdin\n");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("ro.txt")).unwrap(), b"from stdin\n");
        assert!(fs::metadata(sc.path("ro.txt")).unwrap().permissions().readonly());
    }

    #[test]
    fn version_control_env_is_validated_and_numbered() {
        let mut sc = ScratchCtx::new("install_env_backup");
        fs::write(sc.path("s"), b"A").unwrap();
        fs::write(sc.path("d"), b"B").unwrap();

        // GNU validates the environment value and names its source.
        sc.env.set("VERSION_CONTROL", "bogus");
        let (rc, out, err) = run_in(&sc, &["-b", "s", "d"], "");
        assert_eq!(rc, 1, "out={out} err={err}");
        assert!(out.is_empty(), "out={out}");
        assert!(
            err.contains("invalid argument 'bogus' for '$VERSION_CONTROL'"),
            "err={err}"
        );

        sc.env.set("VERSION_CONTROL", "n");
        let (rc2, out2, err2) = run_in(&sc, &["--backup=", "s", "d"], "");
        assert_eq!(rc2, 1, "out={out2} err={err2}");
        assert!(out2.is_empty(), "out={out2}");
        assert!(
            err2.contains("ambiguous argument 'n' for '$VERSION_CONTROL'"),
            "err={err2}"
        );

        // An option argument keeps GNU's other label.
        let (rc3, _out3, err3) = run_in(&sc, &["--backup=bogus", "s", "d"], "");
        assert_eq!(rc3, 1);
        assert!(err3.contains("for 'backup type'"), "err={err3}");

        // VERSION_CONTROL=numbered names the backup byte-for-byte like GNU.
        sc.env.set("VERSION_CONTROL", "numbered");
        let (rc4, out4, err4) = run_in(&sc, &["-v", "--backup=", "s", "d"], "");
        assert_eq!(rc4, 0, "err={err4}");
        assert_eq!(out4, "'s' -> 'd' (backup: 'd.~1~')\n");
        assert_eq!(fs::read(sc.path("d.~1~")).unwrap(), b"B");
    }

    #[test]
    fn option_conflicts_fail() {
        let sc = ScratchCtx::new("install_conflicts");
        let (rc1, _, e1) = run_in(&sc, &["-C", "-p", "a", "b"], "");
        assert_eq!(rc1, 1);
        assert!(e1.contains("mutually exclusive"));

        let (rc2, _, e2) = run_in(&sc, &["-d", "-s", "dir"], "");
        assert_eq!(rc2, 1);
        assert!(e2.contains("strip option may not be used"));

        let (rc3, _, e3) = run_in(&sc, &["-t", "dir", "-T", "a"], "");
        assert_eq!(rc3, 1);
        assert!(e3.contains("cannot combine"));
    }

    fn make_symlink(orig: &str, link: &std::path::Path) {
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(orig, link).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(orig, link).unwrap();
    }

    #[test]
    fn symlink_source_back_to_dest_is_same_file() {
        // Regression: same_name was lexical-only, so a source reaching the
        // destination through a symlink slipped past the check; install
        // then unlinked the destination and failed copying through the
        // dangling link, destroying the destination.
        let sc = ScratchCtx::new("install_link_same");
        fs::write(sc.path("f"), b"hi\n").unwrap();
        make_symlink("f", &sc.path("s"));
        let (rc, _out, err) = run_in(&sc, &["s", "f"], "");
        assert_eq!(rc, 1, "err={err}");
        assert!(err.contains("'s' and 'f' are the same file"), "err={err}");
        assert_eq!(fs::read(sc.path("f")).unwrap(), b"hi\n");
    }
}
