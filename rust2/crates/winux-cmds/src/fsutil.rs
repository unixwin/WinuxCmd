//! Shared filesystem helpers for wave1 commands: GNU-style reason strings
//! for io errors and lexical path splitting (GNU works on `/`-split strings,
//! so we do too — no `PathBuf` component normalization that would swallow
//! empty components or change message text).

use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

use winux_core::{tr, Ctx};

/// Map an io error to the GNU strerror-style reason string.
pub fn reason(e: &io::Error) -> &'static str {
    // Map Win32 raw OS errors before ErrorKind fallback (#2147):
    // - 32/33 (ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION) -> EBUSY
    // - 267 (ERROR_DIRECTORY) -> ENOTDIR
    // - 1921 (ERROR_CANT_RESOLVE_FILENAME) -> ELOOP
    #[cfg(windows)]
    if let Some(code) = e.raw_os_error() {
        match code {
            32 | 33 => return "Device or resource busy",
            267 => return "Not a directory",
            1921 => return "Too many levels of symbolic links",
            _ => {}
        }
    }
    match e.kind() {
        io::ErrorKind::NotFound => "No such file or directory",
        io::ErrorKind::AlreadyExists => "File exists",
        io::ErrorKind::PermissionDenied => "Permission denied",
        io::ErrorKind::NotADirectory => "Not a directory",
        io::ErrorKind::DirectoryNotEmpty => "Directory not empty",
        io::ErrorKind::IsADirectory => "Is a directory",
        io::ErrorKind::InvalidInput => "File name too long",
        io::ErrorKind::StorageFull => "No space left on device",
        _ => "Invalid argument",
    }
}

/// Lexically split a path operand into components on `/` only (GNU
/// semantics; backslash is NOT a separator in GNU string processing).
pub fn split_slashes(p: &str) -> Vec<&str> {
    p.split('/').filter(|c| !c.is_empty()).collect()
}

/// GNU quotef-style quoting for stderr diagnostics: quote with `'...'`
/// when the name is empty or contains characters outside the safe set
/// (`missing.txt` stays bare, `*.txt` and the empty name print as
/// `'*.txt'` / `''` — probed GNU 9.4, WSL + MSYS).
///
/// The rule lives in [`winux_core::quotef`] (one implementation for the
/// whole tree); this name stays because it is the path every fs command
/// already imports.
pub fn quotef(name: &str) -> String {
    winux_core::quotef(name)
}

/// GNU `quoteaf` (always-quoted operand name) for the diagnostics that
/// quote a plain name too — the `tail: invalid number of lines: 'x'` /
/// `cannot stat 'x'` class. The rule lives in
/// [`winux_core::quoteaf`]; this re-export keeps the fs-command spelling.
pub fn quoteaf(name: &str) -> String {
    winux_core::quoteaf(name)
}

/// Open a read operand through the #1038 `!<fifo>` marker bridge when the
/// path names one (the paste/digestsum precedent): a plain open would read
/// the 7-byte marker file and strand the rendezvous writer. Every other
/// operand is a plain binary open.
/// niubash#993 §5: infinite byte stream for the kernel-synthesized
/// devices (/dev/zero, /dev/random, /dev/urandom, and reads of /dev/full
/// — Linux drivers/char/mem.c read_full yields zeros like read_zero).
/// The RNG is a plain xorshift64*: compatibility needs nondeterministic
/// bytes, not a CSPRNG (the C++ side uses mt19937_64 + random_device).
struct SynthDeviceReader {
    kind: winux_core::path::SynthesizedDevice,
    state: u64,
}

impl SynthDeviceReader {
    fn new(kind: winux_core::path::SynthesizedDevice) -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            ^ (std::process::id() as u64) << 32
            | 0x2545_F491_4F6C_DD1D;
        Self {
            kind,
            state: seed | 1, // xorshift's all-zero state must never occur
        }
    }
}

impl std::io::Read for SynthDeviceReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.kind == winux_core::path::SynthesizedDevice::Random {
            for chunk in buf.chunks_mut(8) {
                self.state ^= self.state >> 12;
                self.state ^= self.state << 25;
                self.state ^= self.state >> 27;
                chunk.copy_from_slice(
                    &self.state.wrapping_mul(0x2545_F491_4F6C_DD1D).to_ne_bytes()[..chunk.len()],
                );
            }
        } else {
            buf.fill(0);
        }
        Ok(buf.len())
    }
}

// Linux already provides these devices, including the correct error timing
// for /dev/full (open succeeds, write fails).
fn emulated_device(operand: &str) -> Option<winux_core::path::SynthesizedDevice> {
    if cfg!(target_os = "linux") {
        None
    } else {
        winux_core::path::synthesized_device(operand)
    }
}

/// The write half of the §5 device model: /dev/{zero,random,urandom}
/// discard like NUL; /dev/full fails with ENOSPC (os error 28 formats as
/// "No space left on device (os error 28)", matching GNU's reason).
pub fn open_write_operand(
    ctx: &Ctx,
    operand: &str,
    append: bool,
) -> io::Result<Box<dyn std::io::Write>> {
    match emulated_device(operand) {
        Some(winux_core::path::SynthesizedDevice::Full) => Err(io::Error::from_raw_os_error(28)),
        Some(_) => std::fs::OpenOptions::new()
            .write(true)
            .open("NUL")
            .map(|f| Box::new(f) as Box<dyn std::io::Write>),
        None => std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .append(append)
            .truncate(!append)
            .open(resolve(ctx, operand))
            .map(|f| Box::new(f) as Box<dyn std::io::Write>),
    }
}

/// Whether `operand` names a directory — the probe the read-side
/// applets (fmt/fold/paste) use to translate a failed open into the
/// GNU error class. Windows refuses to open a directory as a file,
/// and the failure kind depends on the spelling: ERROR_ACCESS_DENIED
/// for an ordinary directory but ERROR_PATH_NOT_FOUND for a drive
/// root ("C:\", probed on a real host, #1872), so the translation
/// cannot gate on the error kind — the attribute decides, through
/// the one operand boundary (fs_win::file_meta / api_path).
pub fn failed_open_is_directory(ctx: &Ctx, operand: &str) -> bool {
    crate::fs_win::file_meta(ctx, operand, true)
        .map(|m| m.is_dir)
        .unwrap_or(false)
}

pub fn open_read_operand(ctx: &Ctx, operand: &str) -> io::Result<Box<dyn std::io::Read>> {
    if let Some(dev) = emulated_device(operand) {
        return Ok(Box::new(SynthDeviceReader::new(dev)));
    }
    let path = resolve(ctx, operand);
    let text = path.to_string_lossy().into_owned();
    if crate::fs_win::is_winux_fifo_path(&text) {
        return crate::fs_win::open_fifo_read(&text).map(|r| Box::new(r) as Box<dyn std::io::Read>);
    }
    let file = std::fs::File::open(path)?;
    // Linux accepts O_RDONLY on directories. Classify the opened file here,
    // before a generic read error bypasses the applet's directory diagnostic.
    #[cfg(target_os = "linux")]
    if file.metadata().is_ok_and(|m| m.is_dir()) {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    Ok(Box::new(file))
}

/// `std::fs::read` for operands: the synthesized /dev/* devices
/// (niubash#993 §5) and fifo bridges never reach a plain File::open.
pub fn read_operand_all(ctx: &Ctx, operand: &str) -> io::Result<Vec<u8>> {
    let mut r = open_read_operand(ctx, operand)?;
    let mut buf = Vec::new();
    r.read_to_end(&mut buf)?;
    Ok(buf)
}

/// GNU strerror for a failed open of a literal operand, recovered from the
/// Windows-native failure: empty names and invalid-name artifacts (literal
/// `*.txt`, trailing `/`) cannot be opened natively, so the operand string
/// plus a metadata probe reconstructs what open(2) reports on GNU — probed
/// byte-identical on WSL 9.4 and MSYS (target/wc2b-probe probes).
///
/// `create` selects the O_CREAT semantics GNU truncate runs with: a missing
/// `name/` is EISDIR because the trailing slash demands a directory, while
/// a plain open (basenc/digest/tac) reports ENOENT for the same operand.
pub fn gnu_open_reason(ctx: &Ctx, operand: &str, e: &io::Error, create: bool) -> String {
    if operand.is_empty() {
        // open("", ...) is ENOENT on GNU; the empty name never resolves
        // to the cwd the way a Windows CreateFile("") would.
        return "No such file or directory".to_string();
    }
    let trimmed = operand.trim_end_matches('/');
    if trimmed.len() < operand.len() {
        let target = if trimmed.is_empty() { "/" } else { trimmed };
        if let Ok(meta) = std::fs::metadata(resolve(ctx, target)) {
            return if meta.is_dir() {
                "Is a directory".to_string()
            } else {
                "Not a directory".to_string()
            };
        }
        return if create {
            "Is a directory".to_string()
        } else {
            "No such file or directory".to_string()
        };
    }
    // A directory operand "opens" on Linux and dies at the read (EISDIR);
    // Windows-native opens fail outright, so recover the reason via a
    // metadata check.
    if std::fs::metadata(resolve(ctx, operand))
        .map(|m| m.is_dir())
        .unwrap_or(false)
    {
        return "Is a directory".to_string();
    }
    if !create && reason(e) == "Invalid argument" {
        // Windows-invalid-name artifact for a target that does not exist:
        // GNU reports ENOENT because open(2) never accepts the name.
        return "No such file or directory".to_string();
    }
    reason(e).to_string()
}

/// Join `base` with a lexical component.
pub fn join_lex(base: &Path, comp: &str) -> PathBuf {
    base.join(comp)
}

/// Absolute (ctx.cwd-anchored) path of a possibly relative operand.
///
/// The shell-namespace boundary (#1488 wave3b, the winux-core port of 1.x
/// native_path.cppm normalize_api_operand_w): POSIX spellings the shell
/// hands its own applets verbatim (/dev/*, /tmp, /var/tmp, /home, /mnt/X,
/// the MSYS /X drive form, and everything under the configured root) map
/// to their native paths here; relative and already-native operands keep
/// the ctx.cwd join exactly as before.
pub fn resolve(ctx: &Ctx, operand: impl AsRef<Path>) -> PathBuf {
    let p = operand.as_ref();
    // #1726: an explicit empty operand is a path, never the cwd (GNU:
    // open("") is ENOENT); the cwd join below used to resolve "" to ctx.cwd.
    if p.as_os_str().is_empty() {
        return PathBuf::new();
    }
    // Linux paths (including /dev/null and literal names like NUL.txt)
    // need neither DOS device aliases nor NT verbatim prefixes. Preserve
    // the shell tree mapping for hosts that explicitly supply a root.
    #[cfg(target_os = "linux")]
    if p.is_relative() || p.starts_with("/dev") || winux_core::path::shell_root(ctx.env).is_none() {
        return winux_core::abs_path(ctx, p);
    }
    if let Some(s) = p.to_str() {
        let mapped = winux_core::path::normalize_operand(ctx.env, &ctx.cwd, s);
        // only a claimed spelling changes the resolution — and only when
        // the result stands on its own (an absolute native path, or a
        // device name Win32 resolves cwd-independently). A RELATIVE
        // rewrite that changed the NAME — the #1283 carrier-colon fold
        // ("C:name" -> the U+F03A carrier file) — still names the
        // operand: it joins the cwd exactly like the C++
        // GetFullPathNameW(normalized) boundary did, never the raw argv
        // spelling (which would lose the fold and stat a different
        // name). A separator-only rewrite (the #1052 trailing-
        // separator restore) keeps the caller's own spelling so the
        // API-level errno surface GNU pins stays intact.
        if mapped != s {
            if Path::new(&mapped).is_absolute()
                || winux_core::path::resolve_pseudo_device(s).is_some()
            {
                return literal_operand_path(&mapped);
            }
            if mapped.trim_end_matches(['/', '\\']) != s.trim_end_matches(['/', '\\']) {
                let joined = ctx.cwd.join(&mapped);
                return literal_operand_path(&joined.to_string_lossy());
            }
        }
    }
    if p.is_absolute() {
        return literal_operand_path(&p.to_string_lossy());
    }
    let joined = ctx.cwd.join(p);
    // the NUL.txt trap (#1333) and the literal trailing-dot/space names
    // (#1283/#1332) resolve through the \\?\ namespace; every other
    // operand keeps the plain cwd join.
    literal_operand_path(&joined.to_string_lossy())
}

/// The \\?\ literal spelling of a native absolute path (UNC through the
/// \\?\UNC\ form) — the #1333 device-stem trap needs it.
fn extended_literal(native_abs: &str) -> PathBuf {
    if let Some(rest) = native_abs.strip_prefix(r"\\?\") {
        return PathBuf::from(format!(r"\\?\{rest}"));
    }
    if let Some(rest) = native_abs.strip_prefix(r"\\") {
        return PathBuf::from(format!(r"\\?\UNC\{rest}"));
    }
    PathBuf::from(format!(r"\\?\{native_abs}"))
}

/// native_path.cppm has_literal_dot_space_component (#1283/#1332): a
/// component whose last character is '.' or ' ' (other than "." / "..")
/// names a literal on-disk entry under the NT namespace, but every plain
/// Win32 path call strips the suffix and reaches a DIFFERENT object — so
/// such operands must open through the \\?\ spelling.
fn has_literal_dot_space_component(native: &str) -> bool {
    native.split(['\\', '/']).any(|component| {
        !component.is_empty()
            && component != "."
            && component != ".."
            && (component.ends_with('.') || component.ends_with(' '))
    })
}

/// Absolute \\?\ (or \\?\UNC\) spelling of `native` with `.`/`..` folded
/// lexically — the extended namespace itself does not normalize them, so the
/// fold is ours (native_path.cppm to_extended_path does the same split).
fn extended_preserving(native: &str) -> PathBuf {
    if native.starts_with(r"\\?\") || native.starts_with(r"\\.\") {
        return PathBuf::from(native);
    }
    use std::path::Component;
    let mut prefix: Option<String> = None;
    let mut parts: Vec<String> = Vec::new();
    for component in Path::new(native).components() {
        match component {
            Component::Prefix(p) => prefix = Some(p.as_os_str().to_string_lossy().into_owned()),
            Component::RootDir => {}
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
        }
    }
    let body = parts.join("\\");
    let Some(prefix) = prefix else {
        // Rooted but prefix-less ("\x"): the caller joined the cwd, so this
        // only happens for a malformed absolute spelling; keep it verbatim.
        return PathBuf::from(native);
    };
    if let Some(unc) = prefix.strip_prefix(r"\\") {
        let rest = if body.is_empty() {
            unc.to_string()
        } else {
            format!("{unc}\\{body}")
        };
        return PathBuf::from(format!(r"\\?\UNC\{rest}"));
    }
    let rest = if body.is_empty() {
        format!("{prefix}\\")
    } else {
        format!("{prefix}\\{body}")
    };
    PathBuf::from(format!(r"\\?\{rest}"))
}

/// Resolve an operand the way the 1.x native_path boundary did: the extended
/// spelling wins only for operands the Win32 plain path cannot address
/// (#1332 trailing dot/space components, #1333 device-stem leaves).
fn literal_operand_path(native: &str) -> PathBuf {
    if has_literal_dot_space_component(native) {
        return extended_preserving(native);
    }
    if winux_core::path::has_device_stem_with_extension(native) {
        return extended_literal(native);
    }
    PathBuf::from(native)
}

/// Lexical normalization used by the `-m` (no existence check) modes:
/// absolutize against ctx.cwd, then collapse `.` and `..` (and duplicated
/// separators) without touching the filesystem.
pub fn normalize_lex(ctx: &Ctx, operand: &str) -> String {
    let (prefix, rest) = if let Some(r) = operand.strip_prefix('/') {
        ("/".to_string(), r)
    } else {
        (format!("{}", ctx.cwd.to_string_lossy()), operand)
    };
    let mut stack: Vec<String> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other.to_string()),
        }
    }
    let mut out = prefix;
    for (i, part) in stack.iter().enumerate() {
        if i > 0 || (out != "/" && !out.ends_with('/') && !out.is_empty()) {
            out.push('/');
        }
        out.push_str(part);
    }
    if out.is_empty() {
        "/".to_string()
    } else {
        out
    }
}

// ---------------------------------------------------------------------------
// Preserve-root failsafe (the GNU chmod/chown/chgrp contract on Windows
// spellings). Shared by the three commands so every root spelling — POSIX,
// drive, UNC, verbatim, dot-folded, or a shell-namespace alias — hits the
// same boundary.
// ---------------------------------------------------------------------------

/// True when `operand` — with `resolved` already produced by the caller's
/// `resolve(ctx, operand)` — names a filesystem or shell-namespace root
/// that recursive operation must refuse when the command's
/// `--preserve-root` flag is in force.
///
/// Pure lexical + injected-env check: no stat, canonicalize, read_dir,
/// network probe, process env/cwd access, or mutation. Commands pass the
/// ORIGINAL display operand plus the resolved path; this helper never
/// re-resolves and never touches the filesystem.
pub(crate) fn is_preserve_root_operand(ctx: &Ctx, operand: &str, resolved: &Path) -> bool {
    if raw_root_operand(operand) {
        return true;
    }
    let native = normalize_native(resolved);
    is_native_volume_root(&native) || namespace_root_matches(ctx, &native)
}

/// The default-walk safety floor (A1 matrix adjudication, blocker 1):
/// GNU coreutils 9.4 WALKS `/` by default (`bool preserve_root = false` in
/// chmod.c/chgrp.c/chown.c main — refusal is opt-in via --preserve-root),
/// and the shell-namespace sandbox root keeps that walkable-by-default
/// behavior here. But a recursive walk of a REAL native volume root
/// (drive root, share root, a raw separator spelling, or a reparse point
/// resolving onto one) is unrecoverable on Windows, so those identities
/// are refused even without --preserve-root and even with
/// --no-preserve-root. Recorded divergence; namespace roots are exempt.
pub(crate) fn is_native_root_operand(ctx: &Ctx, operand: &str, resolved: &Path) -> bool {
    let native = normalize_native(resolved);
    // The namespace exemption applies ONLY to a CONFIGURED shell root (the
    // injected sandbox is what "/" means to the running shell). The
    // cwd-volume fallback must never exempt the real volume root — that
    // would let a standalone run walk C:\ by default (the A1 incident
    // class, reproduced by the first floor test and fixed 2026-11-14).
    if winux_core::path::shell_root(ctx.env).is_some() && namespace_root_matches(ctx, &native) {
        return false;
    }
    raw_root_operand(operand) || is_native_volume_root(&native)
}

/// GNU ROOT_DEV_INO_WARN display rule (probed WSL coreutils 9.4, M2/M4
/// matrices): the operand "/" prints plain `'/'; the two-separator
/// spelling "//" prints verbatim with the `(same as '/')` suffix; longer
/// pure-separator spellings fold to plain `/`; every other identity that
/// stats to the root (`/.`, `/tmp/..`, `/proc/self/root`, a -H/-L symlink
/// to the root) prints the operand verbatim with the suffix. Returns
/// (display string, needs the suffix).
pub(crate) fn preserve_root_display(operand: &str) -> (String, bool) {
    let b = operand.as_bytes();
    if !b.is_empty() && b.iter().all(|&c| c == b'/' || c == b'\\') {
        if b.len() == 2 {
            return (operand.to_string(), true);
        }
        return ("/".to_string(), false);
    }
    (operand.to_string(), true)
}

/// The GNU two-line failsafe for `cmd` on `operand` (probed byte shape:
/// `cmd: it is dangerous to operate recursively on 'X'[ (same as '/')]
/// cmd: use --no-preserve-root to override this failsafe`, rc 1).
///
/// Both lines are I18N-keyed per command (`command.<cmd>.error.*`); the
/// English fallbacks are GNU `error()`'s INNER wording and the `cmd: `
/// prefix stays in code, so a catalog template never has to repeat the
/// program name. The operand is a binding, not template text — a brace in
/// a user path is substituted once and never re-scanned.
pub(crate) fn preserve_root_refusal_lines(ctx: &Ctx, cmd: &str, operand: &str) -> [String; 2] {
    let (display, suffix) = preserve_root_display(operand);
    // The "(same as '/')" suffix is part of the sentence, not a data
    // binding: a trailing English fragment glued to a translated clause
    // cannot be localized, so the suffix and non-suffix shapes are distinct
    // keys (GNU prints the operand verbatim either way). tr! needs literal
    // keys, hence the per-command spelling.
    let (danger, hint) = match cmd {
        "chmod" => (
            if suffix {
                tr!(
                    ctx,
                    "command.chmod.error.dangerous_recursive_root",
                    "it is dangerous to operate recursively on '{operand}' (same as '/')",
                    operand = display
                )
            } else {
                tr!(
                    ctx,
                    "command.chmod.error.dangerous_recursive",
                    "it is dangerous to operate recursively on '{operand}'",
                    operand = display
                )
            },
            tr!(
                ctx,
                "command.chmod.error.preserve_root_hint",
                "use --no-preserve-root to override this failsafe"
            ),
        ),
        "chgrp" => (
            if suffix {
                tr!(
                    ctx,
                    "command.chgrp.error.dangerous_recursive_root",
                    "it is dangerous to operate recursively on '{operand}' (same as '/')",
                    operand = display
                )
            } else {
                tr!(
                    ctx,
                    "command.chgrp.error.dangerous_recursive",
                    "it is dangerous to operate recursively on '{operand}'",
                    operand = display
                )
            },
            tr!(
                ctx,
                "command.chgrp.error.preserve_root_hint",
                "use --no-preserve-root to override this failsafe"
            ),
        ),
        _ => (
            if suffix {
                tr!(
                    ctx,
                    "command.chown.error.dangerous_recursive_root",
                    "it is dangerous to operate recursively on '{operand}' (same as '/')",
                    operand = display
                )
            } else {
                tr!(
                    ctx,
                    "command.chown.error.dangerous_recursive",
                    "it is dangerous to operate recursively on '{operand}'",
                    operand = display
                )
            },
            tr!(
                ctx,
                "command.chown.error.preserve_root_hint",
                "use --no-preserve-root to override this failsafe"
            ),
        ),
    };
    [format!("{cmd}: {danger}"), format!("{cmd}: {hint}")]
}

/// Reparse-point identity (blocker 3 mapping): a junction/symlink whose
/// TARGET is a filesystem root carries the root identity through the link.
/// This is the Windows analog of GNU's stat-based (dev,ino) check, which
/// refuses `chmod -RH --preserve-root <symlink-to-root>` upstream (the
/// upstream comment in chown-core.c names exactly that shape, and the M2
/// P8/P10/P12 cells confirm it). Pure lexical: `read_link` + normalize +
/// the injected-namespace comparison — the link is never followed here.
pub(crate) fn link_target_is_root(ctx: &Ctx, path: &Path) -> bool {
    let target = match std::fs::read_link(path) {
        Ok(t) => t,
        Err(_) => return false,
    };
    let anchored = if target.is_absolute() {
        target
    } else if let Some(parent) = path.parent() {
        parent.join(&target)
    } else {
        target
    };
    let native = normalize_native(&anchored);
    is_native_volume_root(&native) || namespace_root_matches(ctx, &native)
}

/// POSIX-spelling half: an all-separator operand ("/", "//", "\\", ...) or
/// a rooted operand whose lexical `.`/`..` fold removes every component
/// ("/.", "/e/..", "///e/../..") names the root; `..` clamps at the root
/// and can never go above it. Exactly two leading separators followed by
/// a component are opted OUT of this raw collapse — the C++ contract
/// treats "//x" as the implementation-defined (UNC-ish) spelling, so
/// "//e/.." must not be protected here; the native checks still get their
/// say through `resolved`.
fn raw_root_operand(operand: &str) -> bool {
    let b = operand.as_bytes();
    if b.is_empty() {
        return false;
    }
    let is_sep = |c: u8| c == b'/' || c == b'\\';
    if b.iter().all(|&c| is_sep(c)) {
        return true;
    }
    let lead = b.iter().take_while(|&&c| is_sep(c)).count();
    if lead == 0 || lead == 2 {
        return false;
    }
    let mut depth = 0usize;
    for comp in operand[lead..].split(|c| c == '/' || c == '\\') {
        match comp {
            "" | "." => {}
            ".." => depth = depth.saturating_sub(1),
            _ => depth += 1,
        }
    }
    depth == 0
}

/// Lexical `.`/`..` fold of an already-resolved native path: the verbatim
/// prefix is stripped first, `.` is dropped, and `..` pops only a Normal
/// component, clamping at the volume/namespace root — a `..` can never
/// escape `C:\` or a UNC share root.
fn normalize_native(p: &Path) -> PathBuf {
    let stripped = winux_core::strip_verbatim(p.to_path_buf());
    let mut kept = Vec::new();
    for c in stripped.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(kept.last(), Some(Component::Normal(_))) {
                    kept.pop();
                }
            }
            other => kept.push(other),
        }
    }
    let mut out = PathBuf::new();
    for c in kept {
        out.push(c.as_os_str());
    }
    out
}

/// Native volume/share root check on the NORMALIZED resolved path:
/// a bare drive prefix (`D:` — the preexisting policy), prefix+RootDir
/// (`D:\`), a plain RootDir (`\`), or a VALID UNC share root
/// (`\\srv\share`). UNC server/share components that are empty, `.` or
/// `..` are rejected as roots — `\\e\..` is not one — and a bare server
/// without a share never qualifies.
fn is_native_volume_root(p: &Path) -> bool {
    let comps: Vec<Component> = p.components().collect();
    match comps.as_slice() {
        [] => false,
        [Component::Prefix(pre)] => {
            !matches!(pre.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
        }
        [Component::Prefix(pre), Component::RootDir] => match pre.kind() {
            Prefix::UNC(s, sh) | Prefix::VerbatimUNC(s, sh) => {
                valid_unc_component(s) && valid_unc_component(sh)
            }
            _ => true,
        },
        [Component::RootDir] => true,
        _ => false,
    }
}

fn valid_unc_component(s: &OsStr) -> bool {
    let s = s.to_string_lossy();
    !s.is_empty() && s != "." && s != ".."
}

/// Shell-namespace half: the configured root (`__RUBASH_SHELL_ROOT` and
/// its aliases, via winux_core::path::shell_root) is what POSIX `/` means
/// to the shell; without one, the cwd's own volume root is the fallback.
/// Both sides are normalized lexically and compared ASCII
/// case-insensitively — this is what catches `.`, `./`, `././`, `..` and
/// native/case aliases of the namespace root.
fn namespace_root_matches(ctx: &Ctx, native: &Path) -> bool {
    let Some(root) = namespace_root(ctx) else {
        return false;
    };
    let want = path_key(&root);
    !want.is_empty() && want.eq_ignore_ascii_case(&path_key(native))
}

fn namespace_root(ctx: &Ctx) -> Option<PathBuf> {
    if let Some(root) = winux_core::path::shell_root(ctx.env) {
        let native = winux_core::path::nativeize_base(&root);
        let p = Path::new(&native);
        let anchored = if p.is_absolute() {
            p.to_path_buf()
        } else {
            ctx.cwd.join(p)
        };
        return Some(normalize_native(&anchored));
    }
    volume_root_of(&normalize_native(&ctx.cwd))
}

/// The prefix+RootDir portion of a normalized path ("C:\x\y" -> "C:\",
/// "\\srv\share\x" -> "\\srv\share\"). A bare drive prefix still names its
/// volume root ("D:" -> "D:\"). None when the path has no native root —
/// e.g. a relative cwd — which disables the namespace comparison while
/// the raw/native-root guards keep working.
fn volume_root_of(p: &Path) -> Option<PathBuf> {
    let mut it = p.components();
    let mut out = PathBuf::new();
    match it.next() {
        Some(Component::Prefix(pre)) => {
            out.push(pre.as_os_str());
            out.push(Component::RootDir.as_os_str());
            Some(out)
        }
        Some(Component::RootDir) => {
            out.push(Component::RootDir.as_os_str());
            Some(out)
        }
        _ => None,
    }
}

/// Canonical comparison key for a normalized native path: components
/// re-joined with `\` so separator spelling and trailing separators
/// collapse; the caller compares with ASCII case-insensitivity.
fn path_key(p: &Path) -> String {
    let mut key = String::new();
    for c in p.components() {
        match c {
            Component::Prefix(pre) => key.push_str(&pre.as_os_str().to_string_lossy()),
            Component::RootDir => key.push('\\'),
            Component::CurDir | Component::ParentDir => {}
            Component::Normal(n) => {
                if !key.is_empty() && !key.ends_with('\\') {
                    key.push('\\');
                }
                key.push_str(&n.to_string_lossy());
            }
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::{gnu_open_reason, is_preserve_root_operand, normalize_lex, reason};
    use std::io;
    use std::path::{Path, PathBuf};
    use winux_core::test_support::ScratchCtx;
    use winux_core::{Ctx, MapEnv};

    #[test]
    fn lexical_normalization() {
        let sc = ScratchCtx::new("fsutil");
        let ctx = sc.ctx();
        assert_eq!(
            normalize_lex(&ctx, "a/b/../c"),
            format!("{}/a/c", sc.dir.to_string_lossy())
        );
        assert_eq!(normalize_lex(&ctx, "/"), "/");
        assert_eq!(
            normalize_lex(&ctx, "a/./b//c"),
            format!("{}/a/b/c", sc.dir.to_string_lossy())
        );
    }

    #[test]
    fn issue1726_resolve_empty_operand_is_empty() {
        // The shared operand boundary used to join "" onto the cwd, so
        // every fsutil::resolve consumer statted the cwd for an empty
        // operand (GNU: open("") is ENOENT, never the cwd).
        let sc = ScratchCtx::new("fsutil-empty");
        let ctx = sc.ctx();
        assert!(super::resolve(&ctx, "").as_os_str().is_empty());
        assert!(!super::resolve(&ctx, "").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_operands_keep_native_names_and_devices() {
        let sc = ScratchCtx::new("native-operands");
        let ctx = sc.ctx();
        assert_eq!(super::resolve(&ctx, "/dev/null"), Path::new("/dev/null"));
        assert_eq!(super::resolve(&ctx, "NUL.txt"), sc.path("NUL.txt"));
        assert_eq!(super::resolve(&ctx, "a:b"), sc.path("a:b"));
        assert!(super::emulated_device("/dev/zero").is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_read_operand_rejects_directory_handles() {
        let sc = ScratchCtx::new("directory-reader");
        std::os::unix::fs::symlink(".", sc.path("dir-link")).unwrap();
        for name in [".", "dir-link"] {
            let result = super::open_read_operand(&sc.ctx(), name);
            assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::IsADirectory));
        }
    }

    /// The shared preserve-root guard, fed synthetic ctx/env and an
    /// explicit resolved path — never resolve() or touch real paths.
    fn guard(ctx: &Ctx, operand: &str, resolved: &str) -> bool {
        is_preserve_root_operand(ctx, operand, Path::new(resolved))
    }

    #[test]
    fn preserve_root_operand_raw_and_native_roots() {
        // no shell root configured: the namespace fallback is the cwd's
        // own volume root (C:\), so nothing below C:\work matches.
        let env = MapEnv::new();
        let ctx = Ctx::new(PathBuf::from(r"C:\work"), &env);
        // raw all-separator and rooted dot-fold spellings
        for (op, resolved) in [
            ("/", "/"),
            ("//", "//"),
            ("///", "///"),
            ("\\", "\\"),
            ("\\\\", "\\\\"),
            ("/.", r"C:\"),
            ("/./", r"C:\"),
            ("/..", r"C:\"),
            ("/e/..", r"E:\"),
            ("/tmp/..", r"T:\"),
            ("///e/../..", r"E:\"),
        ] {
            assert!(guard(&ctx, op, resolved), "raw root {op:?}");
        }
        // spellings whose RESOLVED form is a native volume/share root;
        // resolved strings keep their '..' unfolded so normalize_native
        // performs the actual ParentDir boundary work.
        for (op, resolved) in [
            ("/e", r"E:\"),
            ("/mnt/e", r"E:\"),
            ("/cygdrive/e", r"E:\"),
            (r"E:\foo\..", r"E:\foo\.."),
            ("C:", "C:"),
            ("D:", "D:"),
            (r"\\server\share", r"\\server\share"),
            (r"\\server\share\dir\..", r"\\server\share\dir\.."),
            (r"\\server\share\..\..", r"\\server\share\..\.."),
            (r"\\?\E:\", r"\\?\E:\"),
            (r"\\?\UNC\server\share", r"\\?\UNC\server\share"),
        ] {
            assert!(guard(&ctx, op, resolved), "native root {op:?}");
        }
        // non-roots: subdirectory, dot below the volume root, plain file,
        // UNC child, a '..' that lands beside the root, and the
        // exactly-two-slash UNC-ish spelling whose share component '..'
        // is not a valid root.
        for (op, resolved) in [
            ("sub", r"C:\work\sub"),
            (".", r"C:\work"),
            ("f", r"C:\work\f"),
            (r"\\server\share\dir", r"\\server\share\dir"),
            (r"E:\foo\..\bar", r"E:\foo\..\bar"),
            ("//e/..", r"\\e\.."),
            (r"E:\foo", r"E:\foo"),
        ] {
            assert!(!guard(&ctx, op, resolved), "non-root {op:?}");
        }
    }

    #[test]
    fn preserve_root_display_rule() {
        // GNU ROOT_DEV_INO_WARN display (M2 P-cells / M4 g-cells): "/" and
        // 3+-separator spellings print plain; "//" and every other root
        // identity print verbatim with the "(same as '/')" suffix.
        use super::preserve_root_display;
        let env = MapEnv::new();
        let ctx = Ctx::new(PathBuf::from("wd"), &env);
        assert_eq!(preserve_root_display("/"), ("/".to_string(), false));
        assert_eq!(preserve_root_display("///"), ("/".to_string(), false));
        assert_eq!(preserve_root_display("////"), ("/".to_string(), false));
        assert_eq!(preserve_root_display("//"), ("//".to_string(), true));
        assert_eq!(preserve_root_display("/."), ("/.".to_string(), true));
        assert_eq!(
            preserve_root_display("/tmp/.."),
            ("/tmp/..".to_string(), true)
        );
        assert_eq!(
            preserve_root_display("/proc/self/root"),
            ("/proc/self/root".to_string(), true)
        );
        let lines = super::preserve_root_refusal_lines(&ctx, "chown", "/tmp/..");
        assert_eq!(
            lines[0],
            "chown: it is dangerous to operate recursively on '/tmp/..' (same as '/')"
        );
        assert_eq!(
            lines[1],
            "chown: use --no-preserve-root to override this failsafe"
        );
        let lines = super::preserve_root_refusal_lines(&ctx, "chmod", "////");
        assert_eq!(
            lines[0],
            "chmod: it is dangerous to operate recursively on '/'"
        );
    }

    #[test]
    fn native_floor_predicate() {
        // The default-walk floor (A1 adjudication): real native volume
        // roots refuse; the exemption applies only to a CONFIGURED shell
        // root, never the cwd-volume fallback (that fallback exemption let
        // the first floor test walk the real C: drive — fixed 2026-11-14).
        use super::is_native_root_operand;
        let env = MapEnv::new();
        let ctx = Ctx::new(PathBuf::from(r"C:\\work"), &env);
        assert!(is_native_root_operand(&ctx, r"C:\\", Path::new(r"C:\\")));
        assert!(is_native_root_operand(&ctx, "/", Path::new("/")));
        assert!(is_native_root_operand(&ctx, "/e/..", Path::new(r"E:\\")));
        assert!(is_native_root_operand(&ctx, "//", Path::new("//")));
        // configured shell root: the sandbox namespace "/" is exempt
        let mut env2 = MapEnv::new();
        env2.set("__RUBASH_SHELL_ROOT", r"T:\\sandbox\\root");
        let ctx2 = Ctx::new(PathBuf::from(r"T:\\sandbox\\root"), &env2);
        assert!(!is_native_root_operand(
            &ctx2,
            "/",
            Path::new(r"T:\\sandbox\\root")
        ));
        assert!(!is_native_root_operand(
            &ctx2,
            ".",
            Path::new(r"T:\\sandbox\\root")
        ));
        // but native roots under a configured root still refuse
        assert!(is_native_root_operand(&ctx2, r"C:\\", Path::new(r"C:\\")));
        // subpaths are never floor roots
        assert!(!is_native_root_operand(
            &ctx,
            "sub",
            Path::new(r"C:\\work\\sub")
        ));
    }

    #[test]
    fn preserve_root_operand_shell_namespace() {
        // configured shell root T:\sandbox\root; cwd sits ON the root.
        let mut env = MapEnv::new();
        env.set("__RUBASH_SHELL_ROOT", r"T:\sandbox\root");
        let ctx = Ctx::new(PathBuf::from(r"T:\sandbox\root"), &env);
        for (op, resolved) in [
            (".", r"T:\sandbox\root"),
            ("./", r"T:\sandbox\root\."),
            ("././", r"T:\sandbox\root\.\."),
            // mixed ASCII case + trailing separators still match
            (".", r"t:\SANDBOX\ROOT\."),
            ("/", r"T:\sandbox\root"),
        ] {
            assert!(guard(&ctx, op, resolved), "namespace root {op:?}");
        }
        // below the root nothing is protected
        for (op, resolved) in [
            ("sub", r"T:\sandbox\root\sub"),
            ("f", r"T:\sandbox\root\f"),
            (r"\\srv\share\dir", r"\\srv\share\dir"),
        ] {
            assert!(!guard(&ctx, op, resolved), "below root {op:?}");
        }
        // cwd one level below: '..' and 'sub\..' fold back onto the root
        let ctx_sub = Ctx::new(PathBuf::from(r"T:\sandbox\root\sub"), &env);
        assert!(guard(&ctx_sub, "..", r"T:\sandbox\root\sub\.."));
        assert!(guard(&ctx_sub, "sub\\..", r"T:\sandbox\root\sub\.."));
        // but '.' from below the root is just a subdirectory
        assert!(!guard(&ctx_sub, ".", r"T:\sandbox\root\sub"));
        // a different injected root changes the verdict — no process state
        let mut env2 = MapEnv::new();
        env2.set("__RUBASH_SHELL_ROOT", r"X:\elsewhere");
        let ctx2 = Ctx::new(PathBuf::from(r"T:\sandbox\root"), &env2);
        assert!(!guard(&ctx2, ".", r"T:\sandbox\root"));
        // UNC-configured namespace root is not a volume root itself
        let mut env3 = MapEnv::new();
        env3.set("__RUBASH_SHELL_ROOT", r"\\srv\share\payload");
        let ctx3 = Ctx::new(PathBuf::from(r"\\srv\share\payload"), &env3);
        assert!(guard(&ctx3, "/", r"\\srv\share\payload"));
        assert!(guard(&ctx3, ".", r"\\srv\share\payload"));
        assert!(!guard(&ctx3, "d", r"\\srv\share\payload\d"));
    }

    #[test]
    fn reason_maps_ebusy_eloop_enotdir_and_trailing_slash_open_reasons() {
        #[cfg(windows)]
        {
            assert_eq!(
                reason(&io::Error::from_raw_os_error(33)),
                "Device or resource busy"
            );
            assert_eq!(
                reason(&io::Error::from_raw_os_error(1921)),
                "Too many levels of symbolic links"
            );
            assert_eq!(
                reason(&io::Error::from_raw_os_error(267)),
                "Not a directory"
            );
        }

        let sc = winux_core::test_support::ScratchCtx::new("fsutil-trailing-slash");
        std::fs::create_dir(sc.path("subdir")).unwrap();
        std::fs::write(sc.path("plain"), b"x").unwrap();
        let ctx = sc.ctx();
        let fallback = io::Error::from(io::ErrorKind::NotFound);

        assert_eq!(
            gnu_open_reason(&ctx, "subdir/", &fallback, false),
            "Is a directory"
        );
        assert_eq!(
            gnu_open_reason(&ctx, "plain/", &fallback, false),
            "Not a directory"
        );
        assert_eq!(
            gnu_open_reason(&ctx, "missing/", &fallback, false),
            "No such file or directory"
        );
    }
}
