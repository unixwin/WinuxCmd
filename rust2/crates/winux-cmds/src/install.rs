//! `install` — copy files and set attributes (`#1488`).
//!
//! Ported from `src/commands/install.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use winux_core::{CmdResult, Ctx, Io};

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

fn normalize_optional_long_args(args: &[OsString]) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len());
    let mut after_dd = false;
    for arg in args {
        let s = arg.to_string_lossy();
        if after_dd {
            out.push(arg.clone());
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
        out.push(arg.clone());
    }
    out
}

pub fn install_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let norm_args = normalize_optional_long_args(args);
    let parsed = match argopt::parse("install", &norm_args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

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
    for event in &parsed.events {
        let warning = match event.key.as_str() {
            "context" => winux_core::i18n::text(ctx, "command.install.warning.context_kernel",
                "warning: ignoring --context; it requires an SELinux-enabled kernel"),
            "preserve-context" => winux_core::i18n::text(ctx, "command.install.warning.preserve_kernel",
                "WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled"),
            _ => continue,
        };
        writeln!(io.stderr, "install: {warning}")?;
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

        if src_is_stdin {
            if copy_stdin_to_dest(ctx, io, &dest).is_err() {
                let _ = writeln!(io.stderr, "install: cannot create regular file '{dest}'");
                had_failure = true;
                continue;
            }
        } else {
            let resolved_src = fsutil::resolve(ctx, source);
            let copy = fs::copy(&resolved_src, &resolved_dest);
            if parsed.has("debug") {
                let detail = winux_core::tr!(
                    ctx, "command.install.debug.copy_result",
                    "copy offload: {offload}, reflink: {reflink}, sparse detection: {sparse}",
                    offload = if copy.is_ok() { "yes" } else { "unknown" },
                    reflink = if copy.is_ok() { "unsupported" } else { "unknown" },
                    sparse = if copy.is_ok() { "no" } else { "unknown" }
                );
                writeln!(io.stdout, "{detail}")?;
            }
            if let Err(e) = copy {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot create regular file '{dest}': {}",
                    fsutil::reason(&e)
                );
                had_failure = true;
                continue;
            }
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
        assert!(out.contains("copy offload: yes"));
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
