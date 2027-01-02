//! `mkdir` — GNU coreutils semantics (probed against coreutils 9.4).
//!
//! Without `-m` every created directory lands `0777 & ~umask` ([GNU]
//! mkdir(2); the umask reaches the spawned command through the host
//! shell's `__RUBASH_UMASK` export, `modemap::host_umask`, #2143).
//! `-p` creates parents silently tolerating existing directories, but an
//! existing non-directory anywhere in the chain is `Not a directory`, and an
//! existing final non-directory is `File exists`. `-v` prints
//! `mkdir: created directory 'X'` **to stdout** (straight quotes,
//! byte-gated) for every directory it actually creates. `-m` accepts octal
//! and symbolic modes and applies the compiled mode EXACTLY, bypassing the
//! process umask ([GNU] coreutils src/mkdir.c main: `options.mode =
//! mode_adjust (S_IRWXUGO, true, umask_value, change, ...)`; numeric modes
//! go through mode_compile verbatim; gnulib lib/mkdir-p.c make_dir_parents
//! ends in an explicit `dirchownmod` of the leaf, so the umask can never
//! leak into the -m result). The Windows pilot persists the owner-write bit
//! as the NTFS read-only attribute on the created directory and the full
//! 9-bit shape on its DACL (modemap::apply_creation_mode; the read-only
//! attribute gates directory deletion).
//! Failures are reported per operand and the aggregate status is 1.

use std::ffi::OsString;
use std::io::{self};
use std::path::{Path, PathBuf};

use crate::argopt::{self, OptSpec};
use crate::fsutil::{reason, resolve, split_slashes};
use crate::modemap;
use winux_core::{quoteaf, usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('p'),
        long: "parents",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "mode",
        takes_value: true,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    // [GNU] -Z/--context: SELinux contexts do not exist on Windows; the
    // flag is accepted as a no-op with the value dropped. getopt gives the
    // long form an OPTIONAL value (--context=CTX, bare -Z), which this
    // flag-shaped entry reproduces: `mkdir -Z ctx_dir` creates ctx_dir as
    // an operand, exactly the shape the 1.x applet and its unit test pin.
    OptSpec {
        short: Some('Z'),
        long: "context",
        takes_value: false,
    },
];

pub fn mkdir_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("mkdir", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if p.has("help") || p.has("version") {
        return Ok(0);
    }
    if p.positionals.is_empty() {
        let _ = usage_error(ctx, io, "mkdir", &crate::messages::missing_operand(ctx));
        return Ok(1);
    }
    let parents = p.has("parents");
    let verbose = p.has("verbose");
    let mode = p.value_of("mode");
    if let Some(m) = mode {
        if let Err(bad) = modemap::validate_mode(m) {
            // [GNU] mkdir.c:290: invalid mode is a RUNTIME operand error,
            // not a usage error - no Try hint (probed 9.4: exactly one
            // stderr line, rc 1).
            let _ = writeln!(io.stderr, "mkdir: invalid mode {}", quoteaf(&bad));
            return Ok(1);
        }
    }

    let mut failed = false;
    for operand in &p.positionals {
        let name = operand.to_string_lossy().into_owned();
        let trimmed = name.trim_end_matches('/');
        let effective = if trimmed.is_empty() && name.starts_with('/') {
            "/".to_string()
        } else {
            trimmed.to_string()
        };
        let applied_mode: Option<u32> = mode.and_then(|m| modemap::parse_mode(m).ok());
        let folded = mkdir_fold(ctx, &effective);
        // [GNU] the verbose message and diagnostics keep the operand
        // spelling; the filesystem walk uses the fold.
        let fs_name = folded.as_deref().unwrap_or(&effective);
        let created = if parents {
            create_parents(ctx, &effective, fs_name, applied_mode, verbose, io)
        } else {
            create_one(ctx, &effective, fs_name, applied_mode, verbose, io)
        };
        if created.is_err() {
            failed = true;
        }
    }
    Ok(if failed { 1 } else { 0 })
}

/// Fold the operand for the filesystem walk: the #1231 drive dialect
/// ("/e/Data") must land on the operand's drive, not the cwd's — the 1.x
/// applet folds the same spelling at its operand boundary. The wave3b
/// shell-namespace leg (#1488) claims the remaining POSIX spellings
/// (/tmp, /home, /mnt/X, the root tree). The displayed spelling stays the
/// original operand text.
fn mkdir_fold(ctx: &Ctx, effective: &str) -> Option<String> {
    let folded = crate::canon::prepare_operand(ctx, effective);
    if folded != effective {
        Some(folded)
    } else {
        None
    }
}

fn report_error(io: &mut Io, shown: &str, e: &io::Error) {
    let msg = format!("cannot create directory {}: {}", quoteaf(shown), reason(e));
    let _ = writeln!(io.stderr, "mkdir: {msg}");
}

fn verbose_created(io: &mut Io, shown: &str) {
    let _ = writeln!(*io.stdout, "mkdir: created directory {}", quoteaf(shown));
}

/// On Windows `CreateDirectoryW` returns `ERROR_PATH_NOT_FOUND` (mapped to
/// `NotFound`) both when a parent is missing and when an existing ancestor
/// is a regular file. Walk to the deepest existing ancestor so the latter
/// matches GNU `ENOTDIR` (#2250).
fn has_non_dir_ancestor(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    for anc in parent.ancestors() {
        if anc.as_os_str().is_empty() {
            break;
        }
        if let Ok(meta) = std::fs::metadata(anc) {
            return !meta.is_dir();
        }
    }
    false
}

fn create_one(
    ctx: &Ctx,
    shown: &str,
    fs_name: &str,
    mode: Option<u32>,
    verbose: bool,
    io: &mut Io,
) -> Result<(), ()> {
    let path = resolve(ctx, fs_name);
    match std::fs::create_dir(&path) {
        Ok(()) => {
            // [GNU] mkdir.c main(): without -m the raw mkdir(2) lands
            // 0777 & ~umask; the explicit -m mode bypasses the umask
            // entirely. The umask reaches this process through the host
            // shell's __RUBASH_UMASK export (#2143, rubash#1014).
            let m = mode.unwrap_or_else(|| {
                modemap::creation_mode(0o777, modemap::host_umask(ctx.env))
            });
            let _ = modemap::apply_creation_mode(&path, m, true);
            if verbose {
                verbose_created(io, shown);
            }
            Ok(())
        }
        Err(e) => {
            let err = if e.kind() == io::ErrorKind::NotFound && has_non_dir_ancestor(&path) {
                io::Error::from(io::ErrorKind::NotADirectory)
            } else {
                e
            };
            report_error(io, shown, &err);
            Err(())
        }
    }
}

/// A native drive-absolute spelling ("D:\..." or "D:/..."): its root
/// is the drive root, never the cwd (#1870). A bare "D:" and the
/// drive-relative "D:name" form are NOT absolute and keep the
/// per-drive-cwd reading Win32 gives them.
fn is_drive_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3
        && winux_core::path::is_drive_letter(b[0])
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/')
}

/// The operand's own display prefixes, cut at its component ends:
/// "p/q/r" -> ["p", "p/q", "p/q/r"], "D:\a\b" -> ["D:", "D:\a",
/// "D:\a\b"]. [GNU] mkdir names each created directory by the operand
/// prefix that produced it, spelled as given, so the prefixes are
/// sliced from the operand text instead of re-joined (a re-join would
/// rewrite a backslash operand's separators in messages). A
/// drive-absolute spelling splits on both separators; any other
/// spelling keeps the historical '/'-only split.
fn shown_prefixes(shown_name: &str) -> Vec<String> {
    shown_prefixes_mode(shown_name, is_drive_absolute(shown_name))
}

fn shown_prefixes_mode(shown_name: &str, both: bool) -> Vec<String> {
    let mut prefixes = Vec::new();
    let mut comp_end = 0usize;
    let mut in_comp = false;
    for (i, ch) in shown_name.char_indices() {
        if ch == '/' || (both && ch == '\\') {
            if in_comp {
                prefixes.push(shown_name[..comp_end].to_string());
                in_comp = false;
            }
        } else {
            in_comp = true;
            comp_end = i + ch.len_utf8();
        }
    }
    if in_comp {
        prefixes.push(shown_name[..comp_end].to_string());
    }
    prefixes
}

fn create_parents(
    ctx: &Ctx,
    shown_name: &str,
    fs_name: &str,
    mode: Option<u32>,
    verbose: bool,
    io: &mut Io,
) -> Result<(), ()> {
    // Display prefixes come from the operand spelling; the walk runs on
    // the folded path when the #1231 drive dialect renamed the root.
    let mut shown = shown_prefixes(shown_name);
    if shown.is_empty() {
        shown.push(shown_name.to_string());
    }
    // The host shell's umask shapes every created directory (#2143).
    let umask = modemap::host_umask(ctx.env);
    let folded = fs_name != shown_name;
    if folded || is_drive_absolute(fs_name) {
        // The fold turns "/e/Data" into "E:\Data": anchor at the drive
        // root and split on both separators. The fold consumes the
        // drive-letter component, so the displayed prefixes drop it.
        //
        // A drive-absolute spelling takes the same anchor even when no
        // fold claimed it (#1870): the cwd walk below re-joins the
        // "D:" component onto the cwd, the join drops the root, and
        // Win32 resolves the result against the per-drive cwd — a
        // same-drive operand lands under the caller's cwd with the
        // target never created (D1, rc 0), and the backslash spelling
        // arrives as a single '/'-split component so no parents are
        // created at all (D2, ENOENT).
        let mut root = PathBuf::from(fs_name);
        let mut fs_comps: Vec<String> = Vec::new();
        while let Some(parent) = root.parent().map(Path::to_path_buf) {
            if parent == root {
                break;
            }
            fs_comps.push(
                root.file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            root = parent;
        }
        fs_comps.reverse();
        // Use both separators for folded operands too so `shown` matches
        // `fs_comps` when a folded path mixes `/` and `\` (e.g.
        // `/c/foo\bar/./z`).
        if folded {
            shown = shown_prefixes_mode(shown_name, true);
        }
        // Path::parent/file_name normalizes away `.` segments; drop matching
        // display prefixes so offset stays aligned with fs_comps (e.g.
        // `C:\f1\.\z` reports `C:\f1`, not `C:\f1\.`).
        shown.retain(|p| {
            let seg = p.rsplit(['/', '\\']).next().unwrap_or(p.as_str());
            seg != "."
        });
        if shown.is_empty() {
            shown.push(shown_name.to_string());
        }
        return create_parents_walk(root, fs_comps, &shown, mode, umask, verbose, io);
    }
    let fs_comps: Vec<String> = split_slashes(fs_name)
        .into_iter()
        .map(String::from)
        .collect();
    let acc = if fs_name.starts_with('/') {
        Path::new("/").to_path_buf()
    } else {
        ctx.cwd.clone()
    };
    create_parents_walk(acc, fs_comps, &shown, mode, umask, verbose, io)
}

fn create_parents_walk(
    root: PathBuf,
    fs_comps: Vec<String>,
    shown_prefixes: &[String],
    mode: Option<u32>,
    umask: u32,
    verbose: bool,
    io: &mut Io,
) -> Result<(), ()> {
    if fs_comps.is_empty() {
        // Operand named an existing root ("/" or a bare drive root): -p is
        // a silent noop ([GNU] mkdir -p /e on an existing drive root).
        return Ok(());
    }
    // The folded shape consumes the operand's drive-letter component in its
    // root ("/e/Data" -> E:\ + [Data]), so the displayed prefix for fs
    // component i is the operand prefix ending at shown index i + offset.
    let offset = shown_prefixes.len().saturating_sub(fs_comps.len());
    // [GNU] mkdir -p modes (mkdir.c make_ancestor): the leaf lands
    // 0777 & ~umask (or the -m mode, umask-free), while ancestors get
    // mkdir(component, S_IRWXUGO) under umask_ancestor =
    // umask & ~(S_IWUSR | S_IXUSR), never options.mode.
    let ancestor_mode = modemap::creation_mode(0o777, umask & !0o300);
    let mut acc = root;
    for (i, comp) in fs_comps.iter().enumerate() {
        acc = acc.join(comp);
        let shown_end = (i + offset).min(shown_prefixes.len().saturating_sub(1));
        let shown = shown_prefixes[shown_end].as_str();
        match std::fs::symlink_metadata(&acc) {
            Ok(_) => {
                if std::fs::metadata(&acc).map(|m| m.is_dir()).unwrap_or(false) {
                    continue; // existing dir or symlink-to-dir: silent, not "created"
                }
                let err = if i + 1 < fs_comps.len() {
                    // [GNU] coreutils 9.4 mkdir -p names the failing non-directory
                    // component itself (`exist.txt`), not the child operand (`exist.txt/sub`).
                    io::Error::from(io::ErrorKind::NotADirectory)
                } else {
                    io::Error::from(io::ErrorKind::AlreadyExists)
                };
                report_error(io, shown, &err);
                return Err(());
            }
            Err(_) => match std::fs::create_dir(&acc) {
                Ok(()) => {
                    let m = if i + 1 == fs_comps.len() {
                        mode.unwrap_or_else(|| modemap::creation_mode(0o777, umask))
                    } else {
                        ancestor_mode
                    };
                    let _ = modemap::apply_creation_mode(&acc, m, true);
                    if verbose {
                        verbose_created(io, shown);
                    }
                }
                Err(e) => {
                    report_error(io, shown, &e);
                    return Err(());
                }
            },
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
