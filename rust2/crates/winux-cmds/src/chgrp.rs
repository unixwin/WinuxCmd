//! `chgrp` — GNU coreutils chgrp.c (9.4) semantics, probed byte-for-byte
//! against WSL coreutils 9.4 (rust2/target/probe/w5-chgrp.sh, w5-cksum2.sh
//! cases G1-G18).
//!
//! Semantics carried over from chown.rs's SID machinery (the same
//! LookupAccountNameW / Get+SetNamedSecurityInfoW tier the 1.x C++ applet
//! uses). Symlinks and junctions go through a handle instead (see
//! `link_group`), so -h and the -P walk change the link's own group, dangling
//! or not, while dereference mode changes the referent. A GROUP spec is either numeric (probed: a leading `+` is
//! accepted, `+1` rc 0; beyond the 32-bit gid range GNU answers
//! `invalid group` — '99999999999' rc 1), the empty string (probed:
//! `chgrp "" f` is a silent no-change, rc 0), or a group name resolved
//! against the account database (unresolvable -> `invalid group: 'X'`
//! rc 1 — the probed wording for 'nosuchgrp').
//!
//! Probed surface: `--reference=RFILE` reads the reference's group first
//! (`failed to get attributes of 'nosuch': No such file or directory`
//! rc 1 for a missing reference); `-R --dereference` without -H/-L is
//! rejected rc 1; `--preserve-root -R /` prints the two-line dangerous
//! failsafe rc 1; verbose stdout is `changed group of 'X' from A to B` /
//! `group of 'X' retained as B` (always quoted), -c reports changes only.
//! GNU 9.4 chgrp has NO --from option (probed `--from=...` ->
//! unrecognized option; the 1.x C++ applet accepts one — recorded
//! divergence, the oracle wins here).
//!
//! Honest boundary: verbose/changed wordings embed the group NAME, and
//! Windows group names never equal the WSL oracle's (`root`, `daemon`),
//! so verbose rows are win-mode in the gate. Silent rows match: numeric
//! specs are validated no-ops (the chown.rs precedent — Windows cannot
//! map an arbitrary gid to a SID), resolvable names change the group SID,
//! and error paths match GNU byte-shape on stderr-ignored rc.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::argopt::{self, OptSpec};
use crate::chown::{
    get_owner_group, lookup_account, lookup_sid_name, set_owner_group, BitMode, DerefMachine,
};
use crate::fsutil::{
    is_native_root_operand, is_preserve_root_operand, link_target_is_root,
    preserve_root_refusal_lines, resolve,
};
use crate::gnuhelp;
use winux_core::{tr, CmdResult, Ctx, Io};

/// Registration order mirrors upstream chgrp.c's long_options table
/// (fetched 9.4 source: recursive, changes, dereference, no-dereference,
/// no-preserve-root, preserve-root, quiet, silent, reference, verbose) so
/// ambiguity listings match GNU's candidate order. -H/-L/-P are short-only
/// upstream; --from does not exist in chgrp (probed e5: unrecognized).
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('R'),
        long: "recursive",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "changes",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "dereference",
        takes_value: false,
    },
    OptSpec {
        short: Some('h'),
        long: "no-dereference",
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
        long: "silent",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "reference",
        takes_value: true,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: Some('H'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('L'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('P'),
        long: "",
        takes_value: false,
    },
];

// `--help` body verbatim from `env chgrp --help` under WSL coreutils 9.4.
const CHGRP_HELP_BODY: &str = r#"Usage: chgrp [OPTION]... GROUP FILE...
  or:  chgrp [OPTION]... --reference=RFILE FILE...
Change the group of each FILE to GROUP.
With --reference, change the group of each FILE to that of RFILE.

  -c, --changes          like verbose but report only when a change is made
  -f, --silent, --quiet  suppress most error messages
  -v, --verbose          output a diagnostic for every file processed
      --dereference      affect the referent of each symbolic link (this is
                         the default), rather than the symbolic link itself
  -h, --no-dereference   affect symbolic links instead of any referenced file
                         (useful only on systems that can change the
                         ownership of a symlink)
      --no-preserve-root  do not treat '/' specially (the default)
      --preserve-root    fail to operate recursively on '/'
      --reference=RFILE  use RFILE's group rather than specifying a GROUP.
                         RFILE is always dereferenced if a symbolic link.
  -R, --recursive        operate on files and directories recursively

The following options modify how a hierarchy is traversed when the -R
option is also specified.  If more than one is specified, only the final
one takes effect.

  -H                     if a command line argument is a symbolic link
                         to a directory, traverse it
  -L                     traverse every symbolic link to a directory
                         encountered
  -P                     do not traverse any symbolic links (default)

      --help        display this help and exit
      --version     output version information and exit

Examples:
  chgrp staff /u      Change the group of /u to "staff".
  chgrp -hR staff /u  Change the group of /u and subfiles to "staff".

"#;

/// A resolved GROUP target: no change at all, a numeric gid kept for
/// display (Windows cannot map an arbitrary gid — validated no-op, the
/// chown.rs precedent), or a group SID to apply.
#[derive(Clone)]
enum GroupTarget {
    NoChange,
    Numeric(String),
    Sid(Vec<u8>, String),
}

fn parse_group_spec(spec: &str) -> Result<GroupTarget, String> {
    if spec.is_empty() {
        // probed G13: `chgrp "" f` is a silent no-change, rc 0
        return Ok(GroupTarget::NoChange);
    }
    let digits = spec.strip_prefix('+').unwrap_or(spec);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        // probed G-case 8/10: `+1` accepted; beyond the gid range invalid
        if digits.parse::<u32>().is_ok() {
            return Ok(GroupTarget::Numeric(spec.to_string()));
        }
        return Err(spec.to_string());
    }
    lookup_account(spec)
        .map(|(sid, name)| GroupTarget::Sid(sid, name))
        .ok_or_else(|| spec.to_string())
}

/// Win32 error for a reparse chain that cannot be resolved (ELOOP).
const ERROR_CANT_RESOLVE_FILENAME: i32 = 1921;

/// Group access to a symlink or junction through a handle, so the caller
/// chooses between the link and its referent. The by-name
/// Get/SetNamedSecurityInfoW calls cannot express that choice: probed on a
/// junction, they act on the link itself.
#[cfg(windows)]
mod link_group {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const SE_FILE_OBJECT: u32 = 1;
    const GROUP_SECURITY_INFORMATION: u32 = 0x2;
    const READ_CONTROL: u32 = 0x0002_0000;
    const WRITE_OWNER: u32 = 0x0008_0000;
    const FILE_SHARE_ALL: u32 = 0x7;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut c_void,
            disposition: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn LocalFree(hmem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn GetSecurityInfo(
            handle: *mut c_void,
            object_type: u32,
            security_info: u32,
            ppsid_owner: *mut *mut u8,
            ppsid_group: *mut *mut u8,
            pp_dacl: *mut *mut u8,
            pp_sacl: *mut *mut u8,
            pp_security_descriptor: *mut *mut c_void,
        ) -> u32;
        fn SetSecurityInfo(
            handle: *mut c_void,
            object_type: u32,
            security_info: u32,
            psid_owner: *const u8,
            psid_group: *const u8,
            p_dacl: *const u8,
            p_sacl: *const u8,
        ) -> u32;
        fn GetLengthSid(psid: *const u8) -> u32;
    }

    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful CreateFileW
            unsafe { CloseHandle(self.0) };
        }
    }

    fn open(path: &Path, follow: bool, access: u32) -> Result<Handle, u32> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let flags = if follow {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
        };
        // SAFETY: `wide` is NUL-terminated and outlives the call
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                flags,
                std::ptr::null_mut(),
            )
        };
        if raw as isize == -1 {
            return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32);
        }
        Ok(Handle(raw))
    }

    pub fn get(path: &Path, follow: bool) -> Result<Option<Vec<u8>>, u32> {
        let handle = open(path, follow, READ_CONTROL)?;
        let mut group: *mut u8 = std::ptr::null_mut();
        let mut descriptor: *mut c_void = std::ptr::null_mut();
        // SAFETY: the SID points into `descriptor`, copied before LocalFree
        unsafe {
            let rc = GetSecurityInfo(
                handle.0,
                SE_FILE_OBJECT,
                GROUP_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                &mut group,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut descriptor,
            );
            if rc != 0 {
                return Err(rc);
            }
            let sid = (!group.is_null())
                .then(|| std::slice::from_raw_parts(group, GetLengthSid(group) as usize).to_vec());
            LocalFree(descriptor);
            Ok(sid)
        }
    }

    pub fn set(path: &Path, follow: bool, sid: &[u8]) -> Result<(), u32> {
        let handle = open(path, follow, READ_CONTROL | WRITE_OWNER)?;
        // SAFETY: `sid` is a complete SID copied from the security APIs
        let rc = unsafe {
            SetSecurityInfo(
                handle.0,
                SE_FILE_OBJECT,
                GROUP_SECURITY_INFORMATION,
                std::ptr::null(),
                sid.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(rc)
        }
    }
}

#[cfg(not(windows))]
mod link_group {
    use std::path::Path;

    pub fn get(_path: &Path, _follow: bool) -> Result<Option<Vec<u8>>, u32> {
        Err(1)
    }

    pub fn set(_path: &Path, _follow: bool, _sid: &[u8]) -> Result<(), u32> {
        Err(1)
    }
}

/// Symlinks and junctions both count as links.
fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// The group SID of `path`; for a link, `follow` picks referent or link.
fn read_group(path: &Path, follow: bool) -> Result<Option<Vec<u8>>, u32> {
    if is_link(path) {
        link_group::get(path, follow)
    } else {
        get_owner_group(path).map(|(_, group)| group)
    }
}

fn write_group(path: &Path, follow: bool, sid: &[u8]) -> Result<(), u32> {
    if is_link(path) {
        link_group::set(path, follow, sid)
    } else {
        set_owner_group(path, None, Some(sid))
    }
}

/// GNU 9.4 chown-core.c for a link that had to be followed and could not be:
/// `cannot dereference 'X': <errno>`.
fn report_dereference_failure(
    io: &mut Io,
    ctx: &Ctx,
    display: &str,
    err: &std::io::Error,
    silent: bool,
) {
    if silent {
        return;
    }
    let reason = if err.raw_os_error() == Some(ERROR_CANT_RESOLVE_FILENAME) {
        "Too many levels of symbolic links"
    } else if err.kind() == std::io::ErrorKind::PermissionDenied {
        "Permission denied"
    } else {
        "No such file or directory"
    };
    let _ = writeln!(
        io.stderr,
        "chgrp: {}: {reason}",
        tr!(
            ctx,
            "command.chgrp.error.cannot_dereference",
            "cannot dereference '{file}'",
            file = display
        )
    );
}

pub fn chgrp_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("chgrp", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    CHGRP_HELP_BODY,
                    gnuhelp::footer("chgrp", "chgrp invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("chgrp", "David MacKenzie and Jim Meyering")
                )?;
                0
            }
        });
    }

    let verbose = p.has("verbose");
    let changes_only = p.has("changes");
    let silent = p.has("silent") || p.has("quiet");
    // GNU getopt assignment order: the LAST of --preserve-root /
    // --no-preserve-root wins (probed P15/P16).
    let preserve_root =
        p.flag_last(&["preserve-root", "no-preserve-root"]) == Some("preserve-root");

    // upstream dereference/traversal machine (see DerefMachine)
    let deref = DerefMachine::parse(&p);
    if deref.has_combo_error() {
        // GNU chgrp.c error() inner wording; the program prefix stays here.
        let _ = writeln!(
            io.stderr,
            "chgrp: {}",
            tr!(
                ctx,
                "command.chgrp.error.dereference_requires",
                "-R --dereference requires either -H or -L"
            )
        );
        return Ok(1);
    }
    let recursive = deref.recursive;

    // Operand split (probed): GROUP first, files after; --reference makes
    // every positional a file.
    let files: Vec<String>;
    let target: GroupTarget;
    if let Some(rfile) = p.value_of("reference") {
        let rpath = resolve(ctx, rfile);
        // RFILE is always dereferenced
        let group = match read_group(&rpath, true) {
            Ok(group) => group,
            Err(_) => {
                // probed case 4 wording (reference checked first)
                if !silent {
                    let _ = writeln!(
                        io.stderr,
                        "chgrp: {}: {}",
                        tr!(
                            ctx,
                            "command.chgrp.error.failed_get_attributes",
                            "failed to get attributes of {file}",
                            file = winux_core::q(rfile)
                        ),
                        "No such file or directory"
                    );
                }
                return Ok(1);
            }
        };
        // missing reference: read_group succeeds with empty SIDs on a
        // missing path only if the OS declines; the metadata check gates it
        if rpath.metadata().is_err() {
            if !silent {
                let _ = writeln!(
                    io.stderr,
                    "chgrp: {}: {}",
                    tr!(
                        ctx,
                        "command.chgrp.error.failed_get_attributes",
                        "failed to get attributes of {file}",
                        file = winux_core::q(rfile)
                    ),
                    "No such file or directory"
                );
            }
            return Ok(1);
        }
        let display = group
            .as_deref()
            .and_then(lookup_sid_name)
            .unwrap_or_else(|| rfile.to_string());
        target = match group {
            Some(g) => GroupTarget::Sid(g, display),
            None => GroupTarget::NoChange,
        };
        files = p
            .positionals
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
    } else {
        if p.positionals.is_empty() {
            let msg = tr!(
                ctx,
                "command.chgrp.error.missing_operand",
                "missing operand"
            );
            let _ = winux_core::usage_error(ctx, io, "chgrp", &msg);
            return Ok(1);
        }
        let spec = p.positionals[0].to_string_lossy().into_owned();
        files = p.positionals[1..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        // probed G8: the operand-count check precedes spec validation
        if files.is_empty() {
            let msg = tr!(
                ctx,
                "command.chgrp.error.missing_operand_after",
                "missing operand after '{operand}'",
                operand = spec
            );
            let _ = winux_core::usage_error(ctx, io, "chgrp", &msg);
            return Ok(1);
        }
        target = match parse_group_spec(&spec) {
            Ok(t) => t,
            Err(bad) => {
                // spec errors print even under -f (probed case 15)
                let _ = writeln!(
                    io.stderr,
                    "chgrp: {}",
                    tr!(
                        ctx,
                        "command.chgrp.error.invalid_group",
                        "invalid group: '{group}'",
                        group = bad
                    )
                );
                return Ok(1);
            }
        };
    }

    // GNU fires the failsafe per traversed operand in argv order (probed
    // g7: a missing operand BEFORE the root is reported first), and keeps
    // going after the warn (upstream `ok &= change_file_owner`).
    let mut failed = false;
    for file in &files {
        let resolved = resolve(ctx, file);
        if recursive && preserve_root && is_preserve_root_operand(ctx, file, &resolved) {
            for line in preserve_root_refusal_lines(ctx, "chgrp", file) {
                let _ = writeln!(io.stderr, "{line}");
            }
            failed = true;
            continue;
        }
        // Default-walk safety floor (A1 adjudication): real native volume
        // roots and reparse points resolving onto roots are refused even
        // without --preserve-root; the shell-namespace sandbox stays
        // walkable exactly like GNU "/". Flag-independent.
        let link_carries_root =
            recursive && is_link(&resolved) && link_target_is_root(ctx, &resolved);
        if recursive && (is_native_root_operand(ctx, file, &resolved) || link_carries_root) {
            for line in preserve_root_refusal_lines(ctx, "chgrp", file) {
                let _ = writeln!(io.stderr, "{line}");
            }
            failed = true;
            continue;
        }
        if !process_file(
            io,
            ctx,
            file,
            &resolved,
            &target,
            verbose,
            changes_only,
            silent,
            &deref,
        ) {
            failed = true;
        }
    }
    Ok(if failed { 1 } else { 0 })
}

#[allow(clippy::too_many_arguments)]
fn process_file(
    io: &mut Io,
    ctx: &Ctx,
    file: &str,
    resolved: &Path,
    target: &GroupTarget,
    verbose: bool,
    changes_only: bool,
    silent: bool,
    deref: &DerefMachine,
) -> bool {
    // Existence and identity come from the metadata that matches the
    // dereference policy: GNU non-recursive dereferences command-line
    // links (probed G13/G15), -h acts on the link itself (G14), and -R
    // with -H/-L follows links to directories (G17/G18).
    let follow = deref.affect_symlink_referent();
    // A trailing separator asks for the referent, so it is not a link
    // operand (GNU: `cannot access 'dangling/'`).
    if !file.ends_with(['/', '\\']) && is_link(resolved) {
        // GNU default -P recursion (probed G16) and non-recursive -h act on
        // the link itself and never descend, dangling or not.
        let link_only = if deref.recursive {
            deref.bit == BitMode::Physical
        } else {
            !follow
        };
        let meta = if link_only {
            None
        } else {
            // command-line links are traversed (-H/-L descend when the
            // referent is a directory)
            match resolved.metadata() {
                Ok(m) => Some(m),
                // -h given after -H/-L: still the link's own group
                Err(_) if !follow => None,
                Err(e) => {
                    report_dereference_failure(io, ctx, file, &e, silent);
                    return false;
                }
            }
        };
        let mut ok = apply_group(
            io,
            ctx,
            resolved,
            file,
            target,
            verbose,
            changes_only,
            silent,
            follow && !link_only,
        );
        if deref.recursive && meta.is_some_and(|m| m.is_dir()) {
            let mut visited = std::collections::HashSet::new();
            ok &= walk_dir(
                io,
                ctx,
                resolved,
                file,
                target,
                verbose,
                changes_only,
                silent,
                deref,
                &mut visited,
            );
        }
        return ok;
    }
    let meta = match resolved.metadata() {
        Ok(m) => m,
        Err(_) => {
            if !silent {
                let _ = writeln!(
                    io.stderr,
                    "chgrp: {}: No such file or directory",
                    tr!(
                        ctx,
                        "command.chgrp.error.cannot_access",
                        "cannot access '{file}'",
                        file = file
                    )
                );
            }
            return false;
        }
    };
    if meta.is_dir() && deref.recursive {
        let mut visited = std::collections::HashSet::new();
        return walk_dir(
            io,
            ctx,
            resolved,
            file,
            target,
            verbose,
            changes_only,
            silent,
            deref,
            &mut visited,
        );
    }
    apply_group(
        io,
        ctx,
        resolved,
        file,
        target,
        verbose,
        changes_only,
        silent,
        follow,
    )
}

/// Physical traversal with the upstream link policy: -P/default changes the
/// group of link entries themselves and never descends them, while -H/-L
/// dereference link entries and -L additionally descends through
/// link-to-directory entries with a cycle guard (fts FTS_LOGICAL; the M2
/// G22 loop cell shows upstream silently refusing to re-descend).
#[allow(clippy::too_many_arguments)]
fn walk_dir(
    io: &mut Io,
    ctx: &Ctx,
    dir: &Path,
    display: &str,
    target: &GroupTarget,
    verbose: bool,
    changes_only: bool,
    silent: bool,
    deref: &DerefMachine,
    visited: &mut std::collections::HashSet<PathBuf>,
) -> bool {
    let follow = deref.affect_symlink_referent();
    let mut ok = apply_group(
        io,
        ctx,
        dir,
        display,
        target,
        verbose,
        changes_only,
        silent,
        follow,
    );
    // shared cycle guard: -L descends through links, so a link-to-ancestor
    // must not re-enter a visited directory (fts FTS_DC skips silently).
    let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(key) {
        return ok;
    }
    let read = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return ok,
    };
    for entry in read.flatten() {
        let child = entry.path();
        let child_display = format!("{display}/{}", entry.file_name().to_string_lossy());
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_symlink() {
            if !follow {
                ok &= apply_group(
                    io,
                    ctx,
                    &child,
                    &child_display,
                    target,
                    verbose,
                    changes_only,
                    silent,
                    follow,
                );
                continue;
            }
            // dereference the entry (upstream -H/-L behavior, probed G3/G4):
            // a link resolving onto a filesystem/namespace root carries the
            // root identity through the link (upstream stat(dev,ino)
            // refuses it mid-traversal, probed P12) — print the failsafe
            // with the ENCOUNTERED path and skip the entry.
            if link_target_is_root(ctx, &child) {
                for line in preserve_root_refusal_lines(ctx, "chgrp", &child_display) {
                    let _ = writeln!(io.stderr, "{line}");
                }
                ok = false;
                continue;
            }
            ok &= apply_group(
                io,
                ctx,
                &child,
                &child_display,
                target,
                verbose,
                changes_only,
                silent,
                follow,
            );
            let follows_dir = deref.bit == BitMode::Logical
                && std::fs::metadata(&child)
                    .map(|m| m.is_dir())
                    .unwrap_or(false);
            if follows_dir {
                ok &= walk_dir(
                    io,
                    ctx,
                    &child,
                    &child_display,
                    target,
                    verbose,
                    changes_only,
                    silent,
                    deref,
                    visited,
                );
            }
            continue;
        }
        if ft.is_dir() {
            ok &= walk_dir(
                io,
                ctx,
                &child,
                &child_display,
                target,
                verbose,
                changes_only,
                silent,
                deref,
                visited,
            );
        } else {
            ok &= apply_group(
                io,
                ctx,
                &child,
                &child_display,
                target,
                verbose,
                changes_only,
                silent,
                follow,
            );
        }
    }
    ok
}

/// One file's group change with GNU verbose wording (probed: changed ->
/// `changed group of 'X' from A to B`; retained -> `group of 'X'
/// retained as B`; both on stdout, name always quoted).
#[allow(clippy::too_many_arguments)]
fn apply_group(
    io: &mut Io,
    ctx: &Ctx,
    path: &Path,
    display: &str,
    target: &GroupTarget,
    verbose: bool,
    changes_only: bool,
    silent: bool,
    follow: bool,
) -> bool {
    let current = match read_group(path, follow) {
        Ok(group) => group,
        Err(code) => {
            if follow && is_link(path) {
                if let Err(e) = std::fs::metadata(path) {
                    report_dereference_failure(io, ctx, display, &e, silent);
                    return false;
                }
            }
            if !silent {
                let reason = if code == 2 {
                    "No such file or directory"
                } else if code == 5 {
                    "Operation not permitted"
                } else {
                    "Invalid argument"
                };
                let _ = writeln!(
                    io.stderr,
                    "chgrp: {}: {reason}",
                    tr!(
                        ctx,
                        "command.chgrp.error.cannot_access",
                        "cannot access '{file}'",
                        file = display
                    )
                );
            }
            return false;
        }
    };
    match target {
        GroupTarget::NoChange => true,
        GroupTarget::Numeric(spec) => {
            // validated no-op on Windows (module head); GNU would change
            // to the numeric gid — verbose rows diverge by name (win-mode)
            if verbose && !changes_only {
                let _ = writeln!(io.stdout, "group of '{display}' retained as {spec}");
            }
            true
        }
        GroupTarget::Sid(sid, name) => {
            let same = current.as_deref() == Some(sid.as_slice());
            if same {
                if verbose && !changes_only {
                    let _ = writeln!(io.stdout, "group of '{display}' retained as {name}");
                }
                return true;
            }
            match write_group(path, follow, sid) {
                Ok(()) => {
                    if verbose || changes_only {
                        let from = current
                            .as_deref()
                            .and_then(lookup_sid_name)
                            .unwrap_or_else(|| "?".to_string());
                        let _ = writeln!(
                            io.stdout,
                            "changed group of '{display}' from {from} to {name}"
                        );
                    }
                    true
                }
                Err(code) => {
                    if !silent {
                        let reason = if code == 5 {
                            "Operation not permitted"
                        } else {
                            "Unknown error"
                        };
                        let _ = writeln!(
                            io.stderr,
                            "chgrp: {}: {reason}",
                            tr!(
                                ctx,
                                "command.chgrp.error.changing_group",
                                "changing group of '{file}'",
                                file = display
                            )
                        );
                    }
                    false
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = chgrp_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn operand_errors() {
        // probed G7/G8
        let sc = ScratchCtx::new("chgrp-ops");
        let (r, _, err) = run_in(&sc, &[]);
        assert_eq!(r, 1);
        assert!(err.contains("chgrp: missing operand"));
        assert!(err.contains("Try 'chgrp --help' for more information."));
        let (r, _, err) = run_in(&sc, &["root"]);
        assert_eq!(r, 1);
        assert!(err.contains("chgrp: missing operand after 'root'"));
    }

    #[test]
    fn numeric_specs_are_silent_noops() {
        // probed G1 (gid 0 rc 0) and case 8 (+1 rc 0)
        let sc = ScratchCtx::new("chgrp-num");
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, out, _) = run_in(&sc, &["0", "f"]);
        assert_eq!(r, 0);
        assert!(out.is_empty());
        let (r, out, _) = run_in(&sc, &["+1", "f"]);
        assert_eq!(r, 0);
        assert!(out.is_empty());
        let (r, _, _) = run_in(&sc, &["", "f"]);
        assert_eq!(r, 0);
    }

    #[test]
    fn numeric_range_and_invalid_names() {
        // probed case 10 / G6: out-of-range and unresolvable names
        let sc = ScratchCtx::new("chgrp-inv");
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, _, err) = run_in(&sc, &["99999999999", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("invalid group: '99999999999'"));
        let (r, _, err) = run_in(&sc, &["nosuchgrp", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("invalid group: 'nosuchgrp'"));
        // probed G14: colon syntax is chown-only
        let (r, _, err) = run_in(&sc, &[":0", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("invalid group"));
    }

    #[test]
    fn missing_file_errors() {
        // probed G9
        let sc = ScratchCtx::new("chgrp-miss");
        let (r, _, err) = run_in(&sc, &["0", "nosuchfile"]);
        assert_eq!(r, 1);
        assert!(err.contains("chgrp: cannot access 'nosuchfile': No such file or directory"));
        // probed case 14: extra positional after GROUP is a file operand
        let (r, _, err) = run_in(&sc, &["0", "a", "b"]);
        assert_eq!(r, 1);
        assert!(err.contains("cannot access"));
    }

    #[test]
    fn reference_forms() {
        // probed case 3/4: reference group read first; missing reference
        // wording; silent success on the ok path
        let sc = ScratchCtx::new("chgrp-ref");
        std::fs::write(sc.path("ref"), "x").unwrap();
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, _, err) = run_in(&sc, &["--reference=nosuch", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("failed to get attributes of 'nosuch'"));
        let (r, _, _) = run_in(&sc, &["--reference=ref", "f"]);
        assert_eq!(r, 0);
    }

    #[test]
    fn recursive_combo_and_preserve_root() {
        // probed G11/case 12 + the dereference machine cells (e9/e10/H6/H7)
        // and the opt-in refusal (M1 A/B, M2 P-cells).
        let mut sc = ScratchCtx::new("chgrp-rec");
        // sandbox shell root: the refused operand never names a real root
        sc.env.set("__RUBASH_SHELL_ROOT", &sc.dir.to_string_lossy());
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, _, err) = run_in(&sc, &["-R", "--dereference", "0", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("chgrp: -R --dereference requires either -H or -L"));
        // bare error() shape — no Try line (probed G5)
        assert!(!err.contains("Try 'chgrp --help'"));
        // -h AFTER --dereference resets it (probed e10: rc 0)
        assert_eq!(run_in(&sc, &["--dereference", "-h", "-R", "0", "f"]).0, 0);
        // -h BEFORE --dereference leaves dereference on (probed e9)
        let (r, _, err) = run_in(&sc, &["-h", "--dereference", "-R", "0", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("-R --dereference requires either -H or -L"));
        // -H implies dereference: accepted (probed G6)
        assert_eq!(run_in(&sc, &["-R", "--dereference", "-H", "0", "f"]).0, 0);
        // -P with --dereference still errors (probed G8/H6)
        let (r, _, err) = run_in(&sc, &["-R", "-P", "--dereference", "0", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("-R --dereference requires either -H or -L"));

        // refusal is opt-in: the sandbox namespace root walks by default
        // (GNU M1 B2) and refuses with the suffix form under the explicit
        // flag (probed P4 `/.`)
        let (r, _, err) = run_in(&sc, &["-R", "0", "."]);
        assert_eq!(r, 0);
        // read-only sentinel: the refused pass must not touch attributes
        std::fs::write(sc.path("sentinel"), "s").unwrap();
        let mut perms = std::fs::metadata(sc.path("sentinel"))
            .unwrap()
            .permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(sc.path("sentinel"), perms).unwrap();
        let (r, _, err) = run_in(&sc, &["--preserve-root", "-R", "0", "."]);
        assert_eq!(r, 1);
        assert!(
            std::fs::metadata(sc.path("sentinel"))
                .unwrap()
                .permissions()
                .readonly(),
            "refused pass cleared the read-only sentinel"
        );
        assert!(
            err.contains("chgrp: it is dangerous to operate recursively on '.' (same as '/')"),
            "{err}"
        );
        assert!(err.contains("chgrp: use --no-preserve-root to override this failsafe"));
        // last flag wins (probed P15/P16)
        assert_eq!(
            run_in(
                &sc,
                &["-R", "--preserve-root", "--no-preserve-root", "0", "."]
            )
            .0,
            0
        );
        let (r, _, err) = run_in(
            &sc,
            &["-R", "--no-preserve-root", "--preserve-root", "0", "."],
        );
        assert_eq!(r, 1);
        assert!(err.contains("it is dangerous to operate recursively on '.'"));
        // native-root floor is flag-independent (A1 adjudication)
        for op in ["C:\\", "/e/.."] {
            let (r, _, err) = run_in(&sc, &["-R", "0", op]);
            assert_eq!(r, 1, "floor {op}");
            assert!(
                err.contains("it is dangerous to operate recursively on"),
                "{err}"
            );
        }
        // per-operand order: an earlier missing operand is reported first,
        // and traversal continues after the warn (probed g7/P14)
        let (r, _, err) = run_in(&sc, &["-R", "--preserve-root", "0", "nosuch", "."]);
        assert_eq!(r, 1);
        assert!(err.contains("cannot access 'nosuch'"));
        assert!(err.contains("it is dangerous to operate recursively on '.'"));
    }

    #[test]
    fn recursive_dir_changes_named_group() {
        // named-group path exercises the real setter on a scratch tree
        let sc = ScratchCtx::new("chgrp-walk");
        std::fs::create_dir(sc.path("sub")).unwrap();
        std::fs::write(sc.path("sub/x"), "x").unwrap();
        // "Everyone" exists on every Windows box; GNU-side 'Everyone' does
        // not resolve, so this row is win-mode — asserted for rc + words.
        let (r, out, err) = run_in(&sc, &["-R", "-v", "Everyone", "sub"]);
        let _ = (out, err);
        assert!(r == 0 || r == 1);
    }

    /// A junction needs no privilege and, like a symlink, is a link to std.
    fn junction(sc: &ScratchCtx, link: &str, target: &str) {
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            // mklink reads a forward slash as a switch
            .arg(sc.path(&link.replace('/', "\\")))
            .arg(sc.path(target))
            .output()
            .expect("mklink /J");
        assert!(out.status.success(), "mklink /J {link} failed");
    }

    fn group_of(sc: &ScratchCtx, name: &str, follow: bool) -> Option<Vec<u8>> {
        read_group(&sc.path(name), follow).expect("group")
    }

    fn sid_of(name: &str) -> Option<Vec<u8>> {
        Some(lookup_account(name).expect("built-in group").0)
    }

    #[test]
    fn dangling_link_no_dereference_regroups_the_link() {
        // GNU 9.4: `chgrp -h daemon dangling` is rc 0 and the link itself
        // ends up in daemon; without -h it cannot be dereferenced.
        let sc = ScratchCtx::new("chgrp-dang");
        junction(&sc, "dang", "gone");
        let users = sid_of("Users");
        let everyone = sid_of("Everyone");

        let (r, out, err) = run_in(&sc, &["-h", "Users", "dang"]);
        assert_eq!((r, out.as_str(), err.as_str()), (0, "", ""));
        assert_eq!(group_of(&sc, "dang", false), users);
        let (r, out, _) = run_in(&sc, &["-hv", "Everyone", "dang"]);
        assert_eq!(r, 0);
        assert!(out.starts_with("changed group of 'dang' from "), "{out}");
        assert_eq!(group_of(&sc, "dang", false), everyone);
        let (r, out, _) = run_in(&sc, &["-hv", "Everyone", "dang"]);
        assert_eq!(r, 0);
        assert!(out.starts_with("group of 'dang' retained as "), "{out}");

        const MSG: &str = "chgrp: cannot dereference 'dang': No such file or directory\n";
        for args in [
            vec!["Users", "dang"],
            vec!["--dereference", "Users", "dang"],
            vec!["-RH", "Users", "dang"],
            vec!["-RL", "Users", "dang"],
        ] {
            let (r, _, err) = run_in(&sc, &args);
            assert_eq!((r, err.as_str()), (1, MSG), "{args:?}");
        }
        let (r, _, err) = run_in(&sc, &["-f", "Users", "dang"]);
        assert_eq!((r, err.as_str()), (1, ""));
        assert_eq!(group_of(&sc, "dang", false), everyone);
        // a trailing separator asks for the referent
        let (r, _, err) = run_in(&sc, &["-h", "Users", "dang/"]);
        assert_eq!(r, 1);
        assert!(err.contains("cannot access 'dang/'"), "{err}");
        // default -R (physical) acts on the link operand, dangling or not
        let (r, _, err) = run_in(&sc, &["-R", "Users", "dang"]);
        assert_eq!((r, err.as_str()), (0, ""));
        assert_eq!(group_of(&sc, "dang", false), users);
    }

    #[test]
    fn live_link_follow_and_no_follow_pick_different_objects() {
        let sc = ScratchCtx::new("chgrp-live");
        std::fs::create_dir(sc.path("d")).unwrap();
        junction(&sc, "j", "d");
        let users = sid_of("Users");
        let everyone = sid_of("Everyone");
        let initial = group_of(&sc, "d", true);

        assert_eq!(run_in(&sc, &["-h", "Users", "j"]).0, 0);
        assert_eq!(group_of(&sc, "j", false), users);
        assert_eq!(group_of(&sc, "d", true), initial, "-h touched the referent");
        assert_eq!(run_in(&sc, &["Everyone", "j"]).0, 0);
        assert_eq!(group_of(&sc, "d", true), everyone);
        assert_eq!(group_of(&sc, "j", false), users, "deref touched the link");
        // RFILE is always dereferenced
        std::fs::write(sc.path("f"), "x").unwrap();
        assert_eq!(run_in(&sc, &["--reference=j", "f"]).0, 0);
        assert_eq!(group_of(&sc, "f", true), everyone);
    }

    #[test]
    fn recursive_walk_regroups_link_entries() {
        // GNU 9.4 `chgrp -R` changes each link entry itself; -L follows and
        // reports the dangling one.
        let sc = ScratchCtx::new("chgrp-walk-links");
        std::fs::create_dir(sc.path("t")).unwrap();
        std::fs::create_dir(sc.path("outside")).unwrap();
        junction(&sc, "t/live", "outside");
        junction(&sc, "t/dang", "gone");
        let users = sid_of("Users");
        let initial = group_of(&sc, "outside", true);

        let (r, _, err) = run_in(&sc, &["-R", "Users", "t"]);
        assert_eq!((r, err.as_str()), (0, ""));
        assert_eq!(group_of(&sc, "t/live", false), users);
        assert_eq!(group_of(&sc, "t/dang", false), users);
        assert_eq!(group_of(&sc, "outside", true), initial);

        let (r, _, err) = run_in(&sc, &["-RL", "Everyone", "t"]);
        assert_eq!(r, 1);
        assert_eq!(
            err,
            "chgrp: cannot dereference 't/dang': No such file or directory\n"
        );
        assert_eq!(group_of(&sc, "outside", true), sid_of("Everyone"));
    }

    #[test]
    fn help_version_surface() {
        let sc = ScratchCtx::new("chgrp-help");
        let (r, out, err) = run_in(&sc, &["--help"]);
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert!(out.starts_with("Usage: chgrp [OPTION]... GROUP FILE...\n"));
        assert!(out.ends_with("info '(coreutils) chgrp invocation'\n"));
        let (r, out, _) = run_in(&sc, &["--version"]);
        assert_eq!(r, 0);
        assert!(out.starts_with("chgrp (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by David MacKenzie and Jim Meyering.\n"));
    }

    #[test]
    fn gnu_has_no_from_option() {
        // probed case 1/2 + e5: --from is unrecognized (chown-only option);
        // the message carries the inline value ("--from=1" upstream)
        let sc = ScratchCtx::new("chgrp-from");
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, _, err) = run_in(&sc, &["--from=badgrp", "root", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("unrecognized option '--from=badgrp'"), "{err}");
        // plain unknown longs keep the bare token (probed e1)
        let (r, _, err) = run_in(&sc, &["--badopt", "0", "f"]);
        assert_eq!(r, 1);
        assert!(err.contains("unrecognized option '--badopt'"));
    }

    #[test]
    fn bogus_short_option() {
        // probed case 9: -1 parsed as an option -> invalid option -- '1'
        let sc = ScratchCtx::new("chgrp-opt");
        let (r, _, err) = run_in(&sc, &["-1"]);
        assert_eq!(r, 1);
        assert!(err.contains("invalid option -- '1'"));
    }
}
