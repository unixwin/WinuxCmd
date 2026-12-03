//! `install` — copy files and set attributes (`#1488`).
//!
//! Ported from `src/commands/install.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).
//!
//! GNU contract (coreutils 9.4 `src/install.c` plus the `copy.c` paths it
//! drives), probed against the WSL coreutils 9.4 oracle for #1987:
//!
//! * Option-loop diagnostics. `--context=CTX` — every spelling that carries
//!   an argument, `--context=` and abbreviations such as `--conte=CTX`
//!   included — warns `warning: ignoring --context; it requires an
//!   SELinux-enabled kernel` once per occurrence, in argv order; the bare
//!   `-Z`/`--context` forms are silent (optarg is NULL). `--preserve-context`
//!   warns `WARNING: ignoring --preserve-context; this kernel is not
//!   SELinux-enabled`. Windows is a non-SELinux kernel, so the oracle's
//!   wording applies verbatim. getopt stops at the first help/version or
//!   option error, so no warning is printed for a context option after one.
//! * Backups. `-b`, `--backup[=CONTROL]` and `-S SUFFIX` all enable backups;
//!   `xget_version` resolves the last non-empty CONTROL, else
//!   `$VERSION_CONTROL` (whose diagnostics name the `$VERSION_CONTROL`
//!   context), else `existing`. `--backup=` is therefore accepted and makes
//!   an `existing`-style backup (`d~`, or `d.~N+1~` when numbered backups
//!   already exist).
//! * Modes. `-m` is compiled by gnulib modechange against 0 with umask 0
//!   (`mode_adjust (0, false, 0, ...)`), so `u=`, `a=` and `=` are valid and
//!   mean mode 0; directories use the `dir=true` evaluation (`+X` applies).
//!   The Windows persistence is the shared [`modemap`] subset: owner-write
//!   maps to the read-only attribute.
//! * Copy. install unlinks an existing destination before creating it
//!   (`unlink_dest_before_opening`), so read-only and hard-linked
//!   destinations are replaced rather than written through, and `-v`
//!   reports the unlink as `removed 'DST'`. The `'SRC' -> 'DST'` line is
//!   printed after the backup/unlink step and before the data copy (a failed
//!   create still shows it). A destination that is the source itself is
//!   refused (`'a' and 'a' are the same file`); a distinct hard link to the
//!   source, or a symlink to it, is replaced. A directory source is
//!   `omitting directory 'D'` and fails the run (rc 1 on the 9.4 oracle).
//!   The data copy is a plain read/write loop into the freshly created
//!   file, so the destination gets a new modification time (`-p` restores
//!   the source's) and does not inherit the source's attributes.
//! * `--debug` implies `-v` and prints the copy-mechanism line after each
//!   data copy. This implementation never uses a copy-offload or reflink
//!   primitive, so it reports `copy offload: unsupported, reflink:
//!   unsupported, sparse detection: no` (GNU on ext4 says `yes` for the
//!   offload it performed).
//! * `-C` copies unless source and destination are both regular files (not
//!   symlinks) of the same size, the destination's mode equals the requested
//!   mode, and the contents match. The destination mode is the shared mode
//!   model's reconstruction (`modemap::current_mode`: read-only attribute
//!   plus the executable-extension heuristic), the same value `stat -c %a`
//!   reports, so `-m 644 -C` over a 0755-model file copies, like GNU.
//!   Ownership is not modelled. A skipped copy is silent even under `-v`.
//!   A mode with setuid/setgid/sticky bits disables `-C` with GNU's warning.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::childproc::{self, ChildResolve};
use crate::{fs_win, fsutil, glob, gnuhelp, modemap};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "backup",
        takes_value: true,
    },
    OptSpec {
        short: Some('c'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('C'),
        long: "compare",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "directory",
        takes_value: false,
    },
    OptSpec {
        short: Some('D'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('g'),
        long: "group",
        takes_value: true,
    },
    OptSpec {
        short: Some('m'),
        long: "mode",
        takes_value: true,
    },
    OptSpec {
        short: Some('o'),
        long: "owner",
        takes_value: true,
    },
    OptSpec {
        short: Some('p'),
        long: "preserve-timestamps",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "strip",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "debug",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "strip-program",
        takes_value: true,
    },
    OptSpec {
        short: Some('S'),
        long: "suffix",
        takes_value: true,
    },
    OptSpec {
        short: Some('t'),
        long: "target-directory",
        takes_value: true,
    },
    OptSpec {
        short: Some('T'),
        long: "no-target-directory",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "preserve-context",
        takes_value: false,
    },
    OptSpec {
        short: Some('Z'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "context",
        takes_value: true,
    },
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

/// GNU `DEFAULT_MODE` (install.c): `S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH
/// | S_IXOTH`, used for files and directories when `-m` is absent.
const DEFAULT_MODE: u32 = 0o755;

const CONTEXT_WARNING: &str = "warning: ignoring --context; it requires an SELinux-enabled kernel";
const PRESERVE_CONTEXT_WARNING: &str =
    "WARNING: ignoring --preserve-context; this kernel is not SELinux-enabled";

/// GNU `emit_debug` line for this implementation's copy mechanism (a plain
/// read/write loop: no copy offload, no reflink, no hole detection).
const DEBUG_LINE: &str = "copy offload: unsupported, reflink: unsupported, sparse detection: no";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BackupControl {
    None,
    Simple,
    Numbered,
    Existing,
}

/// gnulib backupfile.c `backup_args` / `backup_types`, in table order.
const BACKUP_ARGS: [(&str, BackupControl); 8] = [
    ("none", BackupControl::None),
    ("off", BackupControl::None),
    ("simple", BackupControl::Simple),
    ("never", BackupControl::Simple),
    ("existing", BackupControl::Existing),
    ("nil", BackupControl::Existing),
    ("numbered", BackupControl::Numbered),
    ("t", BackupControl::Numbered),
];

/// gnulib `quote()` in the C locale: straight quotes, C escapes for the
/// control characters that have one, octal for the rest.
fn quote(text: &str) -> String {
    let mut out = String::from("'");
    for ch in text.chars() {
        match ch {
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\{:03o}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// GNU `quoteaf` (shell-escape-always quoting) for file names in
/// diagnostics and verbose lines.
fn q(name: &str) -> String {
    crate::ls::shell_escape_quote_display_name(name, true)
}

/// argmatch over [`BACKUP_ARGS`]: exact match, else a prefix that selects
/// exactly one backup type. `Err(true)` = ambiguous, `Err(false)` = invalid.
fn argmatch_backup(value: &str) -> Result<BackupControl, bool> {
    if let Some(&(_, ctrl)) = BACKUP_ARGS.iter().find(|(name, _)| *name == value) {
        return Ok(ctrl);
    }
    let mut found: Option<BackupControl> = None;
    for &(name, ctrl) in &BACKUP_ARGS {
        if name.starts_with(value) {
            match found {
                None => found = Some(ctrl),
                Some(prev) if prev != ctrl => return Err(true),
                Some(_) => {}
            }
        }
    }
    found.ok_or(false)
}

/// `argmatch_die` text (without the `install: ` prefix): the diagnostic,
/// the valid-argument list and the try-help line.
fn backup_type_error(ambiguous: bool, value: &str, context: &str) -> String {
    let kind = if ambiguous { "ambiguous" } else { "invalid" };
    format!(
        "{kind} argument {} for {}\n\
         Valid arguments are:\n\
         \x20 - 'none', 'off'\n\
         \x20 - 'simple', 'never'\n\
         \x20 - 'existing', 'nil'\n\
         \x20 - 'numbered', 't'\n\
         Try 'install --help' for more information.",
        quote(value),
        quote(context)
    )
}

/// gnulib `xget_version (_("backup type"), version)`: a non-empty CONTROL
/// wins; otherwise `$VERSION_CONTROL` (diagnosed under that name); an unset
/// or empty variable means `existing`.
fn xget_version(ctx: &Ctx, version: Option<&str>) -> Result<BackupControl, String> {
    if let Some(v) = version.filter(|v| !v.is_empty()) {
        return argmatch_backup(v).map_err(|amb| backup_type_error(amb, v, "backup type"));
    }
    match ctx.env.get("VERSION_CONTROL") {
        Some(env) if !env.is_empty() => {
            let v = env.to_string_lossy();
            argmatch_backup(&v).map_err(|amb| backup_type_error(amb, &v, "$VERSION_CONTROL"))
        }
        _ => Ok(BackupControl::Existing),
    }
}

/// gnulib `last_component`: skip leading separators, then return the text
/// after the last separator run that is followed by a non-separator.
fn last_component(name: &str) -> &str {
    let is_sep = |c: char| c == '/' || c == '\\';
    let mut base = name.trim_start_matches(is_sep);
    let start = name.len() - base.len();
    let mut last_was_sep = false;
    let mut base_start = start;
    for (i, c) in name[start..].char_indices() {
        if is_sep(c) {
            last_was_sep = true;
        } else if last_was_sep {
            base_start = start + i;
            last_was_sep = false;
        }
    }
    if base_start != start {
        base = &name[base_start..];
    }
    base
}

/// gnulib `file_name_concat (dir, base)`: DIR's trailing separators are
/// dropped and one `/` joins the parts (`out/` + `s` -> `out/s`, probed);
/// a root or drive root keeps its own separator.
fn file_name_concat(dir: &str, base: &str) -> String {
    let is_sep = |c: char| c == '/' || c == '\\';
    let trimmed = dir.trim_end_matches(is_sep);
    if trimmed.is_empty() {
        return if dir.is_empty() {
            base.to_string()
        } else {
            format!("{}{base}", &dir[..1])
        };
    }
    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        // `C:` is drive-relative; `C:\` / `C:/` is the drive root.
        return if trimmed.len() == dir.len() {
            format!("{trimmed}{base}")
        } else {
            format!("{}{base}", &dir[..3])
        };
    }
    format!("{trimmed}/{base}")
}

/// Lexical parent used for `-D` (the directories `mkancesdirs` creates):
/// everything before the last component, or `None` when there is none.
fn ancestor_dirs(path: &str) -> Option<&str> {
    let is_sep = |c: char| c == '/' || c == '\\';
    let trimmed = path.trim_end_matches(is_sep);
    let idx = trimmed.rfind(is_sep)?;
    let parent = trimmed[..idx].trim_end_matches(is_sep);
    if parent.is_empty() {
        None
    } else {
        Some(parent)
    }
}

/// GNU `dir_name` for the same-name check: `.` for a bare name.
fn dir_name(path: &str) -> &str {
    let is_sep = |c: char| c == '/' || c == '\\';
    let trimmed = path.trim_end_matches(is_sep);
    match trimmed.rfind(is_sep) {
        Some(0) => &path[..1],
        Some(i) => &trimmed[..i],
        None => ".",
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

/// Fill `buf` as far as the reader allows (short reads are not EOF).
fn read_full(r: &mut dyn Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0usize;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

/// `have_same_content`: byte-for-byte comparison of two regular files.
fn files_match(lp: &Path, rp: &Path) -> bool {
    let (Ok(mut lf), Ok(mut rf)) = (File::open(lp), File::open(rp)) else {
        return false;
    };
    let mut lbuf = vec![0u8; 64 * 1024];
    let mut rbuf = vec![0u8; 64 * 1024];
    loop {
        let (Ok(lg), Ok(rg)) = (read_full(&mut lf, &mut lbuf), read_full(&mut rf, &mut rbuf))
        else {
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

/// gnulib `set_simple_backup_suffix`: `-S` wins (even when empty), else
/// `$SIMPLE_BACKUP_SUFFIX`; an empty suffix or one that is not a single
/// file-name component falls back to `~`.
fn simple_backup_suffix(ctx: &Ctx, option: Option<&str>) -> String {
    let chosen = match option {
        Some(s) => Some(s.to_string()),
        None => ctx
            .env
            .get("SIMPLE_BACKUP_SUFFIX")
            .map(|v| v.to_string_lossy().into_owned()),
    };
    match chosen {
        Some(s) if !s.is_empty() && last_component(&s) == s => s,
        _ => "~".to_string(),
    }
}

fn account_resolves(name: &str) -> bool {
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    #[cfg(windows)]
    {
        crate::chown::lookup_account(name).is_some()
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

// ---------------------------------------------------------------------------
// Option pre-scan: getopt_long's optional-argument long options.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArgKind {
    None,
    Required,
    Optional,
}

/// install.c `long_options`, in declaration order, plus the implicit
/// help/version entries (getopt_long resolves abbreviations over this set).
const LONGOPTS: &[(&str, ArgKind)] = &[
    ("backup", ArgKind::Optional),
    ("compare", ArgKind::None),
    ("context", ArgKind::Optional),
    ("debug", ArgKind::None),
    ("directory", ArgKind::None),
    ("group", ArgKind::Required),
    ("mode", ArgKind::Required),
    ("no-target-directory", ArgKind::None),
    ("owner", ArgKind::Required),
    ("preserve-timestamps", ArgKind::None),
    ("preserve-context", ArgKind::None),
    ("strip", ArgKind::None),
    ("strip-program", ArgKind::Required),
    ("suffix", ArgKind::Required),
    ("target-directory", ArgKind::Required),
    ("verbose", ArgKind::None),
    ("help", ArgKind::None),
    ("version", ArgKind::None),
];

/// Exact match, else the unique prefix match; `None` when unknown or
/// ambiguous (the shared parser then reports it).
fn resolve_long(name: &str) -> Option<(&'static str, ArgKind)> {
    if let Some(&hit) = LONGOPTS.iter().find(|(n, _)| *n == name) {
        return Some(hit);
    }
    let mut hits = LONGOPTS.iter().filter(|(n, _)| n.starts_with(name));
    let first = *hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    Some(first)
}

#[derive(Default)]
struct Prescan {
    /// The argv handed to the shared parser.
    args: Vec<OsString>,
    /// `--backup=CONTROL` values in argv order (GNU keeps the last).
    backup_values: Vec<String>,
    /// SELinux warnings in argv order.
    warnings: Vec<&'static str>,
}

/// Walk argv the way getopt_long would (permuting, `--` ends options,
/// required values swallow the next token) and lift out what the shared
/// parser cannot express: `--backup[=X]` / `--context[=X]` are
/// `optional_argument` options (only the attached form carries a value),
/// and the SELinux options warn during the option loop. The walk stops at
/// the first help/version or option error, exactly where getopt would end
/// the loop; the remainder passes through untouched for the shared parser
/// to diagnose.
fn prescan(args: &[OsString]) -> Prescan {
    let mut out = Prescan::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let s = arg.to_string_lossy();
        if s == "--" {
            out.args.extend(args[i..].iter().cloned());
            break;
        }
        if let Some(body) = s.strip_prefix("--") {
            let (name, value) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (body, None),
            };
            let Some((long, kind)) = resolve_long(name) else {
                out.args.extend(args[i..].iter().cloned());
                break;
            };
            match (long, value) {
                ("backup", Some(v)) => out.backup_values.push(v.to_string()),
                ("backup", None) => out.args.push(OsString::from("-b")),
                ("context", Some(_)) => out.warnings.push(CONTEXT_WARNING),
                ("context", None) => out.args.push(OsString::from("-Z")),
                ("help" | "version", _) => {
                    out.args.extend(args[i..].iter().cloned());
                    break;
                }
                (_, Some(_)) if kind == ArgKind::None => {
                    // "doesn't allow an argument": the parser reports it.
                    out.args.extend(args[i..].iter().cloned());
                    break;
                }
                (_, None) if kind == ArgKind::Required => {
                    out.args.push(arg.clone());
                    if let Some(next) = args.get(i + 1) {
                        out.args.push(next.clone());
                        i += 2;
                        continue;
                    }
                    break;
                }
                ("preserve-context", None) => {
                    out.warnings.push(PRESERVE_CONTEXT_WARNING);
                    out.args.push(arg.clone());
                }
                _ => out.args.push(arg.clone()),
            }
            i += 1;
            continue;
        }
        if s.len() > 1 && s.starts_with('-') {
            // Short cluster over GNU's optstring "bcCsDdg:m:o:pt:TvS:Z".
            let chars: Vec<char> = s[1..].chars().collect();
            let mut swallow_next = false;
            let mut error = false;
            for (k, c) in chars.iter().enumerate() {
                match c {
                    'g' | 'm' | 'o' | 't' | 'S' => {
                        swallow_next = k + 1 == chars.len();
                        break;
                    }
                    'b' | 'c' | 'C' | 's' | 'D' | 'd' | 'p' | 'T' | 'v' | 'Z' => {}
                    _ => {
                        error = true;
                        break;
                    }
                }
            }
            if error {
                out.args.extend(args[i..].iter().cloned());
                break;
            }
            out.args.push(arg.clone());
            if swallow_next {
                match args.get(i + 1) {
                    Some(next) => {
                        out.args.push(next.clone());
                        i += 2;
                        continue;
                    }
                    None => break,
                }
            }
            i += 1;
            continue;
        }
        out.args.push(arg.clone());
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Copy machinery (install_file_in_file / copy_file / copy_internal subset).
// ---------------------------------------------------------------------------

struct Settings {
    backup: BackupControl,
    suffix: String,
    compare: bool,
    strip: bool,
    strip_program: String,
    preserve_timestamps: bool,
    verbose: bool,
    debug: bool,
    mode: u32,
}

/// Same file identity (volume serial + file index).
fn same_id(a: &fs_win::FileMeta, b: &fs_win::FileMeta) -> bool {
    a.volume_serial == b.volume_serial && a.index == b.index
}

/// gnulib `same_name`: identical last components in the same directory.
/// The component comparison folds case — NTFS names are case-insensitive,
/// so `s` and `S` are one directory entry.
fn same_name(ctx: &Ctx, a: &str, b: &str) -> bool {
    let is_sep = |c: char| c == '/' || c == '\\';
    let ba = last_component(a).trim_end_matches(is_sep);
    let bb = last_component(b).trim_end_matches(is_sep);
    if ba.to_lowercase() != bb.to_lowercase() {
        return false;
    }
    match (
        fs_win::file_meta(ctx, dir_name(a), false),
        fs_win::file_meta(ctx, dir_name(b), false),
    ) {
        (Ok(da), Ok(db)) => same_id(&da, &db),
        _ => false,
    }
}

/// POSIX unlink of a non-directory: the file's own read-only attribute
/// does not protect its name (GNU `unlinkat` needs only directory write
/// access), so a read-only destination is made writable and retried.
// set_readonly(false) clears FILE_ATTRIBUTE_READONLY on Windows; the
// Unix "world-writable" concern of the lint does not apply.
#[allow(clippy::permissions_set_readonly_false)]
fn unlink_dest(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let meta = fs::symlink_metadata(path)?;
            let mut perms = meta.permissions();
            if !perms.readonly() {
                return Err(e);
            }
            perms.set_readonly(false);
            fs::set_permissions(path, perms)?;
            fs::remove_file(path)
        }
        Err(e) => Err(e),
    }
}

/// install.c `need_copy` on the Windows value model.
fn need_copy(ctx: &Ctx, from: &str, to: &str, mode: u32) -> bool {
    if mode & !0o777 != 0 {
        return true;
    }
    let src = fsutil::resolve(ctx, from);
    let dst = fsutil::resolve(ctx, to);
    let (Ok(sm), Ok(dm)) = (fs::symlink_metadata(&src), fs::symlink_metadata(&dst)) else {
        return true;
    };
    if !sm.is_file() || !dm.is_file() || sm.len() != dm.len() {
        return true;
    }
    if modemap::current_mode(&dst) & modemap::ALL_BITS != mode {
        return true;
    }
    !files_match(&src, &dst)
}

/// The `copy_internal` subset install reaches (DEREF_ALWAYS, no recursion,
/// unlink before opening, optional backup).
fn copy_one(st: &Settings, io: &mut Io, ctx: &Ctx, from: &str, to: &str) -> bool {
    let src_is_stdin = is_stdin_alias(from);
    let src_meta = if src_is_stdin {
        None
    } else {
        match fs_win::file_meta(ctx, from, false) {
            Ok(m) => Some(m),
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot stat {}: {}",
                    q(from),
                    fs_win::win32_reason(e)
                );
                return false;
            }
        }
    };
    if src_meta.as_ref().is_some_and(|m| m.is_dir) {
        let _ = writeln!(io.stderr, "install: omitting directory {}", q(from));
        return false;
    }

    let resolved_dest = fsutil::resolve(ctx, to);
    let mut backup_name: Option<String> = None;
    if let Ok(dst_link) = fs_win::file_meta(ctx, to, true) {
        let dst_meta = if dst_link.is_symlink {
            fs_win::file_meta(ctx, to, false).ok()
        } else {
            Some(dst_link.clone())
        };
        if let (Some(sm), Some(dm)) = (src_meta.as_ref(), dst_meta.as_ref()) {
            // same_file_ok with unlink_dest_before_opening: a symlink
            // destination is fine (the link itself is replaced), and so are
            // distinct hard links of the source; the same entry is not.
            let distinct_links = dm.links > 1 && !same_name(ctx, from, to);
            if same_id(sm, dm) && !dst_link.is_symlink && !distinct_links {
                let _ = writeln!(
                    io.stderr,
                    "install: {} and {} are the same file",
                    q(from),
                    q(to)
                );
                return false;
            }
        }
        if dst_meta.as_ref().is_some_and(|m| m.is_dir) {
            let _ = writeln!(
                io.stderr,
                "install: cannot overwrite directory {} with non-directory",
                q(to)
            );
            return false;
        }
        if st.backup != BackupControl::None {
            let backup_path = select_backup_path(ctx, to, st.backup, &st.suffix);
            let resolved_backup = fsutil::resolve(ctx, &backup_path);
            if fs::symlink_metadata(&resolved_backup).is_ok() {
                let _ = unlink_dest(&resolved_backup);
            }
            if let Err(e) = fs::rename(&resolved_dest, &resolved_backup) {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot backup {}: {}",
                    q(to),
                    fsutil::reason(&e)
                );
                return false;
            }
            backup_name = Some(backup_path);
        } else {
            match unlink_dest(&resolved_dest) {
                Ok(()) => {
                    if st.verbose {
                        let _ = writeln!(io.stdout, "removed {}", q(to));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "install: cannot remove {}: {}",
                        q(to),
                        fsutil::reason(&e)
                    );
                    return false;
                }
            }
        }
    }

    if st.verbose {
        match &backup_name {
            Some(b) => {
                let _ = writeln!(io.stdout, "{} -> {} (backup: {})", q(from), q(to), q(b));
            }
            None => {
                let _ = writeln!(io.stdout, "{} -> {}", q(from), q(to));
            }
        }
    }

    let mut src_file = if src_is_stdin {
        None
    } else {
        match File::open(fsutil::resolve(ctx, from)) {
            Ok(f) => Some(f),
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot open {} for reading: {}",
                    q(from),
                    fsutil::reason(&e)
                );
                return false;
            }
        }
    };
    let mut out = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&resolved_dest)
    {
        Ok(f) => f,
        Err(e) => {
            let _ = writeln!(
                io.stderr,
                "install: cannot create regular file {}: {}",
                q(to),
                fsutil::reason(&e)
            );
            return false;
        }
    };
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = match src_file.as_mut() {
            Some(f) => f.read(&mut buf),
            None => io.stdin.read(&mut buf),
        };
        let n = match n {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "install: error reading {}: {}",
                    q(from),
                    fsutil::reason(&e)
                );
                return false;
            }
        };
        if let Err(e) = out.write_all(&buf[..n]) {
            let _ = writeln!(
                io.stderr,
                "install: error writing {}: {}",
                q(to),
                fsutil::reason(&e)
            );
            return false;
        }
    }
    drop(out);
    if st.debug {
        let _ = writeln!(io.stdout, "{DEBUG_LINE}");
    }
    true
}

fn run_strip(st: &Settings, io: &mut Io, ctx: &Ctx, dest: &str) -> bool {
    let strip_name = if st.strip_program.is_empty() {
        "strip"
    } else {
        st.strip_program.as_str()
    };
    let mut strip_failed = false;
    let mut strip_cannot_run = false;
    match childproc::resolve_child(strip_name, ctx) {
        ChildResolve::Found(launch) => {
            let mut cmd = childproc::build_child_command(&launch, &[dest.to_string()], ctx);
            match cmd.status() {
                Ok(status) if status.success() => {}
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
                "install: cannot run {}: No such file or directory",
                q(strip_name)
            );
        }
        let _ = writeln!(io.stderr, "install: strip process terminated abnormally");
    }
    !strip_failed
}

/// install.c `install_file_in_file`.
fn install_file_in_file(st: &Settings, io: &mut Io, ctx: &Ctx, from: &str, to: &str) -> bool {
    if st.preserve_timestamps && !is_stdin_alias(from) {
        if let Err(e) = fs_win::file_meta(ctx, from, false) {
            let _ = writeln!(
                io.stderr,
                "install: cannot stat {}: {}",
                q(from),
                fs_win::win32_reason(e)
            );
            return false;
        }
    }
    // copy_file: -C short-circuits the copy but not the attribute step.
    let copied = !st.compare || need_copy(ctx, from, to, st.mode);
    if copied && !copy_one(st, io, ctx, from, to) {
        return false;
    }
    let resolved_dest = fsutil::resolve(ctx, to);
    if copied && st.strip && !run_strip(st, io, ctx, to) {
        let _ = fs::remove_file(&resolved_dest);
        return false;
    }
    if copied && st.preserve_timestamps {
        if let Err(reason) = preserve_timestamps(ctx, from, to) {
            let _ = writeln!(
                io.stderr,
                "install: cannot set timestamps for {}: {reason}",
                q(to)
            );
            return false;
        }
    }
    if let Err(e) = modemap::apply_mode(&resolved_dest, st.mode) {
        let _ = writeln!(
            io.stderr,
            "install: cannot change permissions of {}: {}",
            q(to),
            fsutil::reason(&e)
        );
        return false;
    }
    true
}

/// `mkancesdirs` for `-D`: create the missing ancestors of `path`,
/// announcing each one under `-v`. GNU's failure diagnostic names the
/// whole operand, not the component that failed.
fn make_ancestors(io: &mut Io, ctx: &Ctx, verbose: bool, path: &str, report: &str) -> bool {
    let Some(parent) = ancestor_dirs(path) else {
        return true;
    };
    let mut created = Vec::new();
    let result = create_directories_gnu(ctx, parent, &mut created);
    if verbose {
        for comp in &created {
            let _ = writeln!(io.stdout, "install: creating directory {}", q(comp));
        }
    }
    if let Err(e) = result {
        let _ = writeln!(
            io.stderr,
            "install: cannot create directory {}: {}",
            q(report),
            fsutil::reason(&e)
        );
        return false;
    }
    true
}

fn expand_operand(ctx: &Ctx, arg: &str, out: &mut Vec<String>) {
    if glob::contains_wildcard(arg) {
        if let Some(expanded) = glob::glob_expand_in(ctx, arg) {
            if !expanded.is_empty() {
                out.extend(expanded);
                return;
            }
        }
    }
    out.push(arg.to_string());
}

fn die(io: &mut Io, msg: &str) -> CmdResult {
    let _ = writeln!(io.stderr, "install: {msg}");
    Ok(1)
}

fn die_usage(io: &mut Io, msg: &str) -> CmdResult {
    let _ = writeln!(io.stderr, "install: {msg}");
    let _ = writeln!(io.stderr, "Try 'install --help' for more information.");
    Ok(1)
}

pub fn install_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let pre = prescan(args);
    for warning in &pre.warnings {
        let _ = writeln!(io.stderr, "install: {warning}");
    }
    let parsed = match argopt::parse("install", &pre.args, OPTS, io, ctx, 1) {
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

    // case 't' dies inside the option loop on the second occurrence.
    let target_dir_count = parsed
        .events
        .iter()
        .filter(|e| e.key == "target-directory")
        .count();
    if target_dir_count > 1 {
        return die(io, "multiple target directories specified");
    }

    let dir_arg = parsed.has("directory");
    let strip = parsed.has("strip");
    let compare = parsed.has("compare");
    let preserve_ts = parsed.has("preserve-timestamps");
    let debug = parsed.has("debug");
    let verbose = parsed.has("verbose") || debug;
    let create_leading = parsed.has("D");
    let no_target_directory = parsed.has("no-target-directory");
    let target_directory = parsed.value_of("target-directory").map(str::to_string);
    let group = parsed.value_of("group").unwrap_or("").to_string();
    let owner = parsed.value_of("owner").unwrap_or("").to_string();
    let specified_mode = parsed.value_of("mode").map(str::to_string);
    let strip_program = parsed.value_of("strip-program").map(str::to_string);

    if dir_arg && strip {
        return die(
            io,
            "the strip option may not be used when installing a directory",
        );
    }
    if dir_arg && target_directory.is_some() {
        return die(
            io,
            "target directory not allowed when installing a directory",
        );
    }

    let make_backups = parsed.has("b") || !pre.backup_values.is_empty() || parsed.has("suffix");
    let backup = if make_backups {
        match xget_version(ctx, pre.backup_values.last().map(String::as_str)) {
            Ok(b) => b,
            Err(msg) => return die(io, &msg),
        }
    } else {
        BackupControl::None
    };
    let suffix = simple_backup_suffix(ctx, parsed.value_of("suffix"));

    // Operands (with the Windows-shell wildcard expansion of sources).
    let raw: Vec<String> = parsed
        .positionals
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let mut files: Vec<String> = Vec::new();
    if dir_arg {
        files = raw;
    } else {
        let expand_last = target_directory.is_some();
        for (i, arg) in raw.iter().enumerate() {
            if i + 1 == raw.len() && !expand_last {
                files.push(arg.clone());
            } else {
                expand_operand(ctx, arg, &mut files);
            }
        }
    }

    let min_files = if dir_arg || target_directory.is_some() {
        1
    } else {
        2
    };
    if files.len() < min_files {
        if files.is_empty() {
            return die_usage(io, "missing file operand");
        }
        return die_usage(
            io,
            &format!("missing destination file operand after {}", q(&files[0])),
        );
    }

    // Target resolution (GNU order: before the mode is compiled).
    let mut target: Option<String> = None;
    let mut target_ready = false;
    if no_target_directory {
        if target_directory.is_some() {
            return die(
                io,
                "cannot combine --target-directory (-t) and --no-target-directory (-T)",
            );
        }
        if files.len() > 2 {
            return die_usage(io, &format!("extra operand {}", q(&files[2])));
        }
    } else if let Some(t) = &target_directory {
        match fs::metadata(fsutil::resolve(ctx, t)) {
            Ok(m) if m.is_dir() => target_ready = true,
            Ok(_) => return die(io, &format!("failed to access {}: Not a directory", q(t))),
            Err(e) if create_leading && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return die(
                    io,
                    &format!("failed to access {}: {}", q(t), fsutil::reason(&e)),
                );
            }
        }
        target = Some(t.clone());
    } else if !dir_arg {
        let last = files.last().cloned().unwrap_or_default();
        match fs::metadata(fsutil::resolve(ctx, &last)) {
            Ok(m) if m.is_dir() => {
                files.pop();
                target = Some(last);
                target_ready = true;
            }
            Ok(_) if files.len() > 2 => {
                return die(io, &format!("target {}: Not a directory", q(&last)));
            }
            Err(e) if files.len() > 2 => {
                return die(io, &format!("target {}: {}", q(&last), fsutil::reason(&e)));
            }
            _ => {}
        }
    }

    // install.c compiles -m against 0 with umask 0 for files and dirs.
    let (mode, dir_mode) = match &specified_mode {
        Some(text) => match modemap::parse_mode_spec(text) {
            Ok(spec) => (
                modemap::eval_spec(0, false, &spec, 0),
                modemap::eval_spec(0, true, &spec, 0),
            ),
            Err(()) => return die(io, &format!("invalid mode {}", quote(text))),
        },
        None => (DEFAULT_MODE, DEFAULT_MODE),
    };

    if strip_program.is_some() && !strip {
        let _ = writeln!(
            io.stderr,
            "install: WARNING: ignoring --strip-program option as -s option was not specified"
        );
    }
    if compare && preserve_ts {
        return die_usage(
            io,
            "options --compare (-C) and --preserve-timestamps are mutually exclusive",
        );
    }
    if compare && strip {
        return die_usage(
            io,
            "options --compare (-C) and --strip are mutually exclusive",
        );
    }
    let mut compare_effective = compare;
    if compare && mode & !0o777 != 0 {
        let _ = writeln!(
            io.stderr,
            "install: the --compare (-C) option is ignored when you specify a mode with non-permission bits"
        );
        compare_effective = false;
    }

    // get_ids
    if !owner.is_empty() && !account_resolves(&owner) {
        return die(io, &format!("invalid user {}", quote(&owner)));
    }
    if !group.is_empty() && !account_resolves(&group) {
        return die(io, &format!("invalid group {}", quote(&group)));
    }
    if !group.is_empty() {
        let _ = writeln!(
            io.stderr,
            "install: warning: --group is not supported on Windows"
        );
    }
    if !owner.is_empty() {
        let _ = writeln!(
            io.stderr,
            "install: warning: --owner is not supported on Windows"
        );
    }

    if dir_arg {
        let mut failure = false;
        for dir in &files {
            let mut created = Vec::new();
            let result = create_directories_gnu(ctx, dir, &mut created);
            if verbose {
                for comp in &created {
                    let _ = writeln!(io.stdout, "install: creating directory {}", q(comp));
                }
            }
            if let Err(e) = result {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot create directory {}: {}",
                    q(dir),
                    fsutil::reason(&e)
                );
                failure = true;
                continue;
            }
            if let Err(e) = modemap::apply_mode_dir(&fsutil::resolve(ctx, dir), dir_mode) {
                let _ = writeln!(
                    io.stderr,
                    "install: cannot change permissions of {}: {}",
                    q(dir),
                    fsutil::reason(&e)
                );
                failure = true;
            }
        }
        return Ok(u32::from(failure));
    }

    let st = Settings {
        backup,
        suffix,
        compare: compare_effective,
        strip,
        strip_program: strip_program.unwrap_or_default(),
        preserve_timestamps: preserve_ts,
        verbose,
        debug,
        mode,
    };

    let Some(target) = target else {
        // install_file_in_file[_parents]
        let (from, to) = (&files[0], &files[1]);
        if create_leading && !make_ancestors(io, ctx, verbose, to, to) {
            return Ok(1);
        }
        return Ok(u32::from(!install_file_in_file(&st, io, ctx, from, to)));
    };

    let mut failure = false;
    for (i, from) in files.iter().enumerate() {
        let to = file_name_concat(&target, last_component(from));
        if !target_ready {
            // install_file_in_dir: only the first file may create the target.
            if !(i == 0 && create_leading) || !make_ancestors(io, ctx, verbose, &to, &to) {
                failure = true;
                continue;
            }
            match fs::metadata(fsutil::resolve(ctx, &target)) {
                Ok(m) if m.is_dir() => target_ready = true,
                Ok(_) => {
                    let _ = writeln!(
                        io.stderr,
                        "install: cannot access {}: Not a directory",
                        q(&target)
                    );
                    failure = true;
                    continue;
                }
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "install: cannot access {}: {}",
                        q(&target),
                        fsutil::reason(&e)
                    );
                    failure = true;
                    continue;
                }
            }
        }
        if !install_file_in_file(&st, io, ctx, from, &to) {
            failure = true;
        }
    }
    Ok(u32::from(failure))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin_data: &str) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new(stdin_data);
        let rc = install_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        let (out, err) = (io.out(), io.err());
        (rc, out, err)
    }

    fn set_readonly(path: &Path, ro: bool) {
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_readonly(ro);
        fs::set_permissions(path, perms).unwrap();
    }

    #[test]
    fn copy_single_file_and_verbose() {
        let sc = ScratchCtx::new("install_copy");
        fs::write(sc.path("src.txt"), b"hello install\n").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "src.txt", "dst.txt"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("dst.txt")).unwrap(), b"hello install\n");
        assert_eq!(out, "'src.txt' -> 'dst.txt'\n");
    }

    #[test]
    fn directory_mode_and_leading_dirs() {
        let sc = ScratchCtx::new("install_dirs");
        let (rc, out, err) = run_in(&sc, &["-d", "-v", "a/b/c"], "");
        assert_eq!(rc, 0, "err={err}");
        assert!(sc.path("a/b/c").is_dir());
        assert_eq!(
            out,
            "install: creating directory 'a'\ninstall: creating directory 'a/b'\n\
             install: creating directory 'a/b/c'\n"
        );

        fs::write(sc.path("file.bin"), b"123").unwrap();
        let (rc2, out2, err2) = run_in(&sc, &["-v", "-D", "file.bin", "deep/sub/out.bin"], "");
        assert_eq!(rc2, 0, "err={err2}");
        assert_eq!(fs::read(sc.path("deep/sub/out.bin")).unwrap(), b"123");
        assert_eq!(
            out2,
            "install: creating directory 'deep'\ninstall: creating directory 'deep/sub'\n\
             'file.bin' -> 'deep/sub/out.bin'\n"
        );
    }

    #[test]
    fn leading_dirs_for_target_directory_are_announced() {
        // GNU 9.4: `install -v -D -t x/y s` announces x and x/y, then copies.
        let sc = ScratchCtx::new("install_dt");
        fs::write(sc.path("s"), b"a").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "-D", "-t", "x/y", "s"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "install: creating directory 'x'\ninstall: creating directory 'x/y'\n\
             's' -> 'x/y/s'\n"
        );
        assert_eq!(fs::read(sc.path("x/y/s")).unwrap(), b"a");
    }

    #[test]
    fn compare_identical_is_silent_even_when_verbose() {
        // #1987 item 7: GNU prints nothing for a skipped -C copy, -v or not.
        let sc = ScratchCtx::new("install_cmp_silent");
        fs::write(sc.path("a.txt"), b"same").unwrap();
        fs::write(sc.path("b.txt"), b"same").unwrap();
        let (rc, out, err) = run_in(&sc, &["-C", "-v", "-m", "644", "a.txt", "b.txt"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "");
        assert_eq!(err, "");
    }

    #[test]
    fn numbered_backup_after_compare_mismatch() {
        let sc = ScratchCtx::new("install_cmp_bak");
        fs::write(sc.path("a.txt"), b"updated").unwrap();
        fs::write(sc.path("b.txt"), b"same").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "--backup=numbered", "a.txt", "b.txt"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("b.txt")).unwrap(), b"updated");
        assert_eq!(fs::read(sc.path("b.txt.~1~")).unwrap(), b"same");
        assert_eq!(out, "'a.txt' -> 'b.txt' (backup: 'b.txt.~1~')\n");
    }

    #[test]
    fn compare_uses_the_full_mode() {
        // #1987 item 4: a 0444-model destination with `-m 400 -C` has the
        // same owner-write bit but a different mode, so GNU copies.
        let sc = ScratchCtx::new("install_cmp_mode");
        fs::write(sc.path("s"), b"same\n").unwrap();
        fs::write(sc.path("d"), b"same\n").unwrap();
        set_readonly(&sc.path("d"), true);
        let (rc, out, err) = run_in(&sc, &["-C", "-v", "-m", "400", "s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "removed 'd'\n's' -> 'd'\n");
        assert!(fs::metadata(sc.path("d")).unwrap().permissions().readonly());

        // Equal model mode (0444) and content: skipped, silently.
        let (rc2, out2, err2) = run_in(&sc, &["-C", "-v", "-m", "444", "s", "d"], "");
        assert_eq!(rc2, 0, "err={err2}");
        assert_eq!(out2, "");

        // A 0644-model destination with the default 0755 mode: copies.
        set_readonly(&sc.path("d"), false);
        let (rc3, out3, _) = run_in(&sc, &["-C", "-v", "s", "d"], "");
        assert_eq!(rc3, 0);
        assert_eq!(out3, "removed 'd'\n's' -> 'd'\n");
    }

    #[test]
    fn compare_ignores_special_bits_with_warning() {
        let sc = ScratchCtx::new("install_cmp_special");
        fs::write(sc.path("s"), b"x").unwrap();
        fs::write(sc.path("d"), b"x").unwrap();
        let (rc, out, err) = run_in(&sc, &["-C", "-v", "-m", "u+s", "s", "d"], "");
        assert_eq!(rc, 0);
        assert_eq!(
            err,
            "install: the --compare (-C) option is ignored when you specify a mode with non-permission bits\n"
        );
        assert_eq!(out, "removed 'd'\n's' -> 'd'\n");
        // o+s is silently dropped by modechange: mode 0, no warning.
        let (rc2, _, err2) = run_in(&sc, &["-C", "-m", "o+s", "s", "d"], "");
        assert_eq!(rc2, 0);
        assert_eq!(err2, "");
    }

    #[test]
    fn verbose_overwrite_reports_the_unlink() {
        // #1987 item 5: `removed 'd'` precedes the copy line.
        let sc = ScratchCtx::new("install_removed");
        fs::write(sc.path("s"), b"new").unwrap();
        fs::write(sc.path("d"), b"old").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "removed 'd'\n's' -> 'd'\n");
        // With a backup the destination is renamed, not removed.
        let (rc2, out2, _) = run_in(&sc, &["-v", "-b", "s", "d"], "");
        assert_eq!(rc2, 0);
        assert_eq!(out2, "'s' -> 'd' (backup: 'd~')\n");
        // Into a directory: the join uses GNU's '/' and the unlink names it.
        fs::create_dir(sc.path("out")).unwrap();
        fs::write(sc.path("out/s"), b"old").unwrap();
        let (rc3, out3, _) = run_in(&sc, &["-v", "s", "out/"], "");
        assert_eq!(rc3, 0);
        assert_eq!(out3, "removed 'out/s'\n's' -> 'out/s'\n");
    }

    #[test]
    fn verbose_line_precedes_a_failed_create() {
        let sc = ScratchCtx::new("install_create_fail");
        fs::write(sc.path("s"), b"new").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "s", "nodir/d"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "'s' -> 'nodir/d'\n");
        assert!(
            err.starts_with("install: cannot create regular file 'nodir/d': "),
            "err={err}"
        );
    }

    #[test]
    fn readonly_destination_is_replaced() {
        // #1987 item 3: GNU unlinks first, so a read-only target is fine.
        let sc = ScratchCtx::new("install_ro_dest");
        fs::write(sc.path("s"), b"new").unwrap();
        fs::write(sc.path("d"), b"old").unwrap();
        set_readonly(&sc.path("d"), true);
        let (rc, _out, err) = run_in(&sc, &["s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("d")).unwrap(), b"new");
        // Default mode 0755 has owner-write: the new file is writable.
        assert!(!fs::metadata(sc.path("d")).unwrap().permissions().readonly());
    }

    #[test]
    fn hard_linked_destination_is_replaced_not_written_through() {
        let sc = ScratchCtx::new("install_hardlink");
        fs::write(sc.path("s"), b"new").unwrap();
        fs::write(sc.path("d"), b"old").unwrap();
        fs::hard_link(sc.path("d"), sc.path("d2")).unwrap();
        let (rc, _out, err) = run_in(&sc, &["s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("d")).unwrap(), b"new");
        assert_eq!(fs::read(sc.path("d2")).unwrap(), b"old");
    }

    #[test]
    fn same_file_is_refused_and_the_source_survives() {
        let sc = ScratchCtx::new("install_same");
        fs::write(sc.path("s"), b"keep").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "s", "s"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(err, "install: 's' and 's' are the same file\n");
        let (rc2, _, err2) = run_in(&sc, &["-b", "s", "./s"], "");
        assert_eq!(rc2, 1);
        assert_eq!(err2, "install: 's' and './s' are the same file\n");
        assert_eq!(fs::read(sc.path("s")).unwrap(), b"keep");
        // A distinct hard link of the source is replaced (GNU: rc 0).
        fs::create_dir(sc.path("sub")).unwrap();
        fs::hard_link(sc.path("s"), sc.path("sub/s")).unwrap();
        let (rc3, out3, err3) = run_in(&sc, &["-v", "s", "sub"], "");
        assert_eq!(rc3, 0, "err={err3}");
        assert_eq!(out3, "removed 'sub/s'\n's' -> 'sub/s'\n");
        assert_eq!(fs::read(sc.path("sub/s")).unwrap(), b"keep");
        assert_eq!(fs::read(sc.path("s")).unwrap(), b"keep");
    }

    #[test]
    fn directory_source_is_omitted_and_fails() {
        // GNU 9.4 oracle: "omitting directory 'dir1'", rc 1; later
        // operands are still installed.
        let sc = ScratchCtx::new("install_dirsrc");
        fs::create_dir(sc.path("dir1")).unwrap();
        fs::create_dir(sc.path("out")).unwrap();
        fs::write(sc.path("f"), b"x").unwrap();
        let (rc, _out, err) = run_in(&sc, &["dir1", "f", "out"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "install: omitting directory 'dir1'\n");
        assert_eq!(fs::read(sc.path("out/f")).unwrap(), b"x");
    }

    #[test]
    fn directory_destination_inside_target_is_refused() {
        let sc = ScratchCtx::new("install_dirdest");
        fs::write(sc.path("s"), b"x").unwrap();
        fs::create_dir_all(sc.path("out/s")).unwrap();
        let (rc, _out, err) = run_in(&sc, &["s", "out"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "install: cannot overwrite directory 'out/s' with non-directory\n"
        );
    }

    #[test]
    fn debug_implies_verbose_and_reports_the_copy() {
        // #1987 item 6.
        let sc = ScratchCtx::new("install_debug");
        fs::write(sc.path("s"), b"data").unwrap();
        let (rc, out, err) = run_in(&sc, &["--debug", "s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, format!("'s' -> 'd'\n{DEBUG_LINE}\n"));
        let (rc2, out2, _) = run_in(&sc, &["--debug", "s", "d"], "");
        assert_eq!(rc2, 0);
        assert_eq!(out2, format!("removed 'd'\n's' -> 'd'\n{DEBUG_LINE}\n"));
        let (rc3, out3, _) = run_in(&sc, &["--debug", "-d", "x/y"], "");
        assert_eq!(rc3, 0);
        assert_eq!(
            out3,
            "install: creating directory 'x'\ninstall: creating directory 'x/y'\n"
        );
    }

    #[test]
    fn empty_backup_argument_is_existing_control() {
        // #1987 item 1: --backup= is accepted and backs up (GNU rc 0).
        let sc = ScratchCtx::new("install_backup_empty");
        fs::write(sc.path("s"), b"new").unwrap();
        fs::write(sc.path("d"), b"old").unwrap();
        let (rc, out, err) = run_in(&sc, &["-v", "--backup=", "s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "'s' -> 'd' (backup: 'd~')\n");
        assert_eq!(fs::read(sc.path("d~")).unwrap(), b"old");
        // `existing`: numbered once a numbered backup exists.
        fs::write(sc.path("d.~1~"), b"older").unwrap();
        let (rc2, _, _) = run_in(&sc, &["--backup=", "s", "d"], "");
        assert_eq!(rc2, 0);
        assert_eq!(fs::read(sc.path("d.~2~")).unwrap(), b"new");
    }

    #[test]
    fn version_control_environment_drives_backups() {
        let mut sc = ScratchCtx::new("install_vc_env");
        sc.env.set("VERSION_CONTROL", "numbered");
        fs::write(sc.path("s"), b"new").unwrap();
        fs::write(sc.path("d"), b"old").unwrap();
        let (rc, _, err) = run_in(&sc, &["--backup=", "s", "d"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("d.~1~")).unwrap(), b"old");

        let mut bad = ScratchCtx::new("install_vc_bad");
        bad.env.set("VERSION_CONTROL", "bogus");
        fs::write(bad.path("s"), b"new").unwrap();
        fs::write(bad.path("d"), b"old").unwrap();
        for args in [
            &["-b", "s", "d"][..],
            &["-S", ".bak", "s", "d"],
            &["--backup", "s", "d"],
        ] {
            let (rc, _, err) = run_in(&bad, args, "");
            assert_eq!(rc, 1, "{args:?}");
            assert!(
                err.starts_with(
                    "install: invalid argument 'bogus' for '$VERSION_CONTROL'\nValid arguments are:\n"
                ),
                "{args:?}: {err}"
            );
            assert!(err.ends_with("Try 'install --help' for more information.\n"));
        }
        // An explicit CONTROL never consults the variable.
        let (rc2, _, err2) = run_in(&bad, &["--backup=numbered", "s", "d"], "");
        assert_eq!(rc2, 0, "err={err2}");
        assert_eq!(fs::read(bad.path("d.~1~")).unwrap(), b"old");

        let mut amb = ScratchCtx::new("install_vc_amb");
        amb.env.set("VERSION_CONTROL", "n");
        let (rc3, _, err3) = run_in(&amb, &["--backup=", "s", "d"], "");
        assert_eq!(rc3, 1);
        assert!(err3.starts_with("install: ambiguous argument 'n' for '$VERSION_CONTROL'\n"));
    }

    #[test]
    fn backup_type_errors_name_the_backup_type() {
        let sc = ScratchCtx::new("install_backup_bad");
        let (rc, _, err) = run_in(&sc, &["--backup=bogus", "a", "b"], "");
        assert_eq!(rc, 1);
        assert!(err.starts_with("install: invalid argument 'bogus' for 'backup type'\n"));
        let (rc2, _, err2) = run_in(&sc, &["--backup=n", "a", "b"], "");
        assert_eq!(rc2, 1);
        assert!(err2.starts_with("install: ambiguous argument 'n' for 'backup type'\n"));
        // The backup type is resolved before the operand count (probed).
        let (rc3, _, err3) = run_in(&sc, &["--backup=bogus"], "");
        assert_eq!(rc3, 1);
        assert!(err3.starts_with("install: invalid argument 'bogus' for 'backup type'\n"));
    }

    #[test]
    fn symbolic_modes_compile_against_zero() {
        // #1987 item 8: u= / a= / = are valid and mean mode 0.
        let sc = ScratchCtx::new("install_modes");
        fs::write(sc.path("s"), b"z").unwrap();
        for m in ["u=", "a=", "=", "+", "u+", "a-w", "u=,a+r"] {
            let (rc, _, err) = run_in(&sc, &["-m", m, "s", "d"], "");
            assert_eq!(rc, 0, "{m}: {err}");
            assert!(
                fs::metadata(sc.path("d")).unwrap().permissions().readonly(),
                "{m}"
            );
        }
        for m in ["u=rw,go=", "ug=rw", "u=rwx,g=u-w", "644", "00000755"] {
            let (rc, _, err) = run_in(&sc, &["-m", m, "s", "d"], "");
            assert_eq!(rc, 0, "{m}: {err}");
            assert!(
                !fs::metadata(sc.path("d")).unwrap().permissions().readonly(),
                "{m}"
            );
        }
        for m in ["17777", "x", "u", "a=r,", ",a=r"] {
            let (rc, _, err) = run_in(&sc, &["-m", m, "s", "d"], "");
            assert_eq!(rc, 1, "{m}");
            assert_eq!(err, format!("install: invalid mode '{m}'\n"));
        }
    }

    #[test]
    fn mode_readonly_and_stdin_copy() {
        let sc = ScratchCtx::new("install_mode_stdin");
        let (rc, _out, err) = run_in(&sc, &["-m", "0444", "/dev/stdin", "ro.txt"], "from stdin\n");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(fs::read(sc.path("ro.txt")).unwrap(), b"from stdin\n");
        assert!(fs::metadata(sc.path("ro.txt"))
            .unwrap()
            .permissions()
            .readonly());
    }

    #[test]
    fn selinux_options_warn_like_a_non_selinux_kernel() {
        // #1987 item 9.
        let sc = ScratchCtx::new("install_selinux");
        fs::write(sc.path("s"), b"z").unwrap();
        for args in [&["-Z", "s", "d"][..], &["--context", "s", "d"]] {
            let (rc, _, err) = run_in(&sc, args, "");
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(err, "", "{args:?}");
        }
        let warn = format!("install: {CONTEXT_WARNING}\n");
        for args in [
            &["--context=foo", "s", "d"][..],
            &["--conte=foo", "s", "d"],
            &["--context=", "s", "d"],
            &["-d", "--context=foo", "x"],
        ] {
            let (rc, _, err) = run_in(&sc, args, "");
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(err, warn, "{args:?}");
        }
        let (rc, _, err) = run_in(&sc, &["-Z", "--context=a", "--context=b", "s", "d"], "");
        assert_eq!(rc, 0);
        assert_eq!(err, format!("{warn}{warn}"));
        let (rc2, _, err2) = run_in(&sc, &["--preserve-context", "s", "d"], "");
        assert_eq!(rc2, 0);
        assert_eq!(err2, format!("install: {PRESERVE_CONTEXT_WARNING}\n"));
        // -S swallows the next token as its value: no warning (probed).
        let (rc3, _, err3) = run_in(&sc, &["-S", "--context=x", "-b", "s", "d"], "");
        assert_eq!(rc3, 0, "err={err3}");
        assert_eq!(err3, "");
        // An option error ends the getopt loop before a later warning.
        let (rc4, _, err4) = run_in(&sc, &["--bogus", "--context=x"], "");
        assert_eq!(rc4, 1);
        assert!(!err4.contains("SELinux"), "err={err4}");
        let (rc5, _, err5) = run_in(&sc, &["--context=x", "--bogus"], "");
        assert_eq!(rc5, 1);
        assert!(err5.starts_with(&warn), "err={err5}");
    }

    #[test]
    fn option_conflicts_fail() {
        let sc = ScratchCtx::new("install_conflicts");
        let (rc1, _, e1) = run_in(&sc, &["-C", "-p", "a", "b"], "");
        assert_eq!(rc1, 1);
        assert_eq!(
            e1,
            "install: options --compare (-C) and --preserve-timestamps are mutually exclusive\n\
             Try 'install --help' for more information.\n"
        );

        let (rc2, _, e2) = run_in(&sc, &["-d", "-s", "dir"], "");
        assert_eq!(rc2, 1);
        assert_eq!(
            e2,
            "install: the strip option may not be used when installing a directory\n"
        );

        // die(): no try-help line (probed).
        let (rc3, _, e3) = run_in(&sc, &["-t", "dir", "-T", "a"], "");
        assert_eq!(rc3, 1);
        assert_eq!(
            e3,
            "install: cannot combine --target-directory (-t) and --no-target-directory (-T)\n"
        );

        // -T: the extra operand is the third one.
        let (rc4, _, e4) = run_in(&sc, &["-T", "a", "b", "c"], "");
        assert_eq!(rc4, 1);
        assert_eq!(
            e4,
            "install: extra operand 'c'\nTry 'install --help' for more information.\n"
        );

        // The mode is compiled before the -C conflicts are judged.
        let (rc5, _, e5) = run_in(&sc, &["-C", "-p", "-m", "bogus", "a", "b"], "");
        assert_eq!(rc5, 1);
        assert_eq!(e5, "install: invalid mode 'bogus'\n");

        let (rc6, _, e6) = run_in(&sc, &["-t", "x", "-t", "y", "a"], "");
        assert_eq!(rc6, 1);
        assert_eq!(e6, "install: multiple target directories specified\n");
    }

    #[test]
    fn helpers_follow_gnulib() {
        assert_eq!(last_component("a/b"), "b");
        assert_eq!(last_component("a/b/"), "b/");
        assert_eq!(last_component("/"), "");
        assert_eq!(last_component("s"), "s");
        assert_eq!(file_name_concat("out", "s"), "out/s");
        assert_eq!(file_name_concat("out/", "s"), "out/s");
        assert_eq!(file_name_concat("out\\", "s"), "out/s");
        assert_eq!(file_name_concat("/", "s"), "/s");
        assert_eq!(file_name_concat("C:\\", "s"), "C:\\s");
        assert_eq!(file_name_concat("C:", "s"), "C:s");
        assert_eq!(ancestor_dirs("a/b/d"), Some("a/b"));
        assert_eq!(ancestor_dirs("x/"), None);
        assert_eq!(ancestor_dirs("d"), None);
        assert_eq!(argmatch_backup("nu"), Ok(BackupControl::Numbered));
        assert_eq!(argmatch_backup("n"), Err(true));
        assert_eq!(argmatch_backup("zz"), Err(false));
        assert_eq!(quote("a\nb"), "'a\\nb'");
    }
}
