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
use crate::fsutil::{reason, resolve, split_slashes, uses_native_linux_paths};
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
    // Keep the same dialect as resolve(), including for the -p walk.
    if uses_native_linux_paths(ctx) {
        return None;
    }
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
    let drive_absolute = is_drive_absolute(shown_name) && !uses_native_linux_paths(ctx);
    let mut shown = shown_prefixes_mode(shown_name, drive_absolute);
    if shown.is_empty() {
        shown.push(shown_name.to_string());
    }
    // The host shell's umask shapes every created directory (#2143).
    let umask = modemap::host_umask(ctx.env);
    let folded = fs_name != shown_name;
    if folded || drive_absolute {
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
mod tests {
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn basic_and_verbose() {
        let sc = ScratchCtx::new("mkdir");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = ["-v".into(), "a".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(sc.path("a").is_dir());
        assert_eq!(io.out(), "mkdir: created directory 'a'\n");

        // existing dir: silent success without -v message
        let mut io = MemIo::new("");
        let args = ["a".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(io.err().contains("File exists"));
    }

    #[test]
    fn parents_verbose_chain() {
        let sc = ScratchCtx::new("mkdir2");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = ["-v".into(), "-p".into(), "p/q/r".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(
            io.out(),
            "mkdir: created directory 'p'\n\
             mkdir: created directory 'p/q'\n\
             mkdir: created directory 'p/q/r'\n"
        );

        // -p on existing file in the chain: Not a directory naming that component (#2217)
        std::fs::write(sc.path("f1"), "x").unwrap();
        let mut io = MemIo::new("");
        let args = ["-p".into(), "f1/z".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(
            io.err().contains("cannot create directory 'f1': Not a directory"),
            "err={}",
            io.err()
        );

        // deeper descendant still names the failing non-directory component
        let mut io = MemIo::new("");
        let args = ["-p".into(), "f1/a/b".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(
            io.err().contains("cannot create directory 'f1': Not a directory"),
            "err={}",
            io.err()
        );

        // -p on existing final non-directory: File exists
        let mut io = MemIo::new("");
        let args = ["-p".into(), "f1".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(
            io.err().contains("cannot create directory 'f1': File exists"),
            "err={}",
            io.err()
        );
    }

    #[test]
    fn missing_parent_and_empty() {
        let sc = ScratchCtx::new("mkdir3");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = ["x/y".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(io.err().contains("No such file or directory"));

        let mut io = MemIo::new("");
        let args = ["".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
    }

    #[test]
    fn multiple_operands() {
        let sc = ScratchCtx::new("mkdir4");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = ["n1".into(), "n2".into()];
        let r = super::mkdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(sc.path("n1").is_dir() && sc.path("n2").is_dir());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_literal_directory_names() {
        let sc = ScratchCtx::new("mkdir-linux");
        for args in [&["a:b"][..], &["-p", "tree/x:y"], &["-p", "d:/sub"]] {
            let mut io = MemIo::new("");
            let argv = winux_core::test_support::os(args);
            let rc = super::mkdir_cmd(&argv, &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0);
            assert!(sc.path(args.last().unwrap()).is_dir());
        }
    }

    // ===== -m persistence: owner-write bit -> NTFS read-only attribute =====

    #[cfg(windows)]
    fn unset_readonly(p: &std::path::Path) {
        let md = std::fs::symlink_metadata(p).unwrap();
        let mut perms = md.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            std::fs::set_permissions(p, perms).unwrap();
        }
    }

    // Thin runner: mkdir_cmd with str args; tests clear any readonly leaves
    // themselves so the scratch tree stays cleanable.
    #[cfg(windows)]
    fn run_mkdir(sc: &ScratchCtx, args: &[&str]) -> u32 {
        let owned: Vec<std::ffi::OsString> = args.iter().map(std::ffi::OsString::from).collect();
        let mut io = MemIo::new("");
        super::mkdir_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn mode_persists_readonly_attribute_on_leaf() {
        let sc = ScratchCtx::new("mkdir5");
        // 555: owner-write absent -> FILE_ATTRIBUTE_READONLY (ctest pins the
        // same shape: mkdir_mode_readonly_sets_windows_attribute).
        assert_eq!(run_mkdir(&sc, &["-m", "555", "ro"]), 0);
        assert!(std::fs::symlink_metadata(sc.path("ro"))
            .unwrap()
            .permissions()
            .readonly());
        // 755 keeps owner-write -> attribute stays clear
        assert_eq!(run_mkdir(&sc, &["-m", "755", "rw"]), 0);
        assert!(!std::fs::symlink_metadata(sc.path("rw"))
            .unwrap()
            .permissions()
            .readonly());
        // symbolic: a-w strips owner-write (1330 class), u+rwx keeps it
        assert_eq!(run_mkdir(&sc, &["-m", "a-w", "sym555"]), 0);
        assert!(std::fs::symlink_metadata(sc.path("sym555"))
            .unwrap()
            .permissions()
            .readonly());
        assert_eq!(run_mkdir(&sc, &["-m", "u+rwx", "sym777"]), 0);
        assert!(!std::fs::symlink_metadata(sc.path("sym777"))
            .unwrap()
            .permissions()
            .readonly());
        unset_readonly(&sc.path("ro"));
        unset_readonly(&sc.path("sym555"));
    }

    #[cfg(windows)]
    #[test]
    fn parents_mode_applies_to_leaf_only_readonly() {
        let sc = ScratchCtx::new("mkdir6");
        assert_eq!(run_mkdir(&sc, &["-p", "-m", "555", "par/leaf"]), 0);
        // [GNU] mkdir.c make_ancestor: ancestors get the default creation
        // mode, never options.mode -> parent stays writable, leaf readonly.
        assert!(!std::fs::symlink_metadata(sc.path("par"))
            .unwrap()
            .permissions()
            .readonly());
        assert!(std::fs::symlink_metadata(sc.path("par").join("leaf"))
            .unwrap()
            .permissions()
            .readonly());
        unset_readonly(&sc.path("par").join("leaf"));
    }

    // ===== #1870: drive-absolute operands anchor at the drive root =====
    //
    // The -p walk used to start from the cwd for every non-folded
    // operand and re-join the "D:" component onto it: the join drops
    // the root, Win32 resolves the result against the per-drive cwd,
    // and the tree lands under the caller's cwd while the target is
    // never created (D1, rc 0). The backslash spelling arrived as ONE
    // component (the split knew only '/'), so -p created no parents
    // at all and the leaf create failed ENOENT (D2).

    #[cfg(windows)]
    fn run_mkdir_io(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<std::ffi::OsString> = args.iter().map(std::ffi::OsString::from).collect();
        let mut io = MemIo::new("");
        let r = super::mkdir_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (r, io.out(), io.err())
    }

    /// (native spelling, forward-slash spelling) of the scratch root.
    #[cfg(windows)]
    fn scratch_spellings(sc: &ScratchCtx) -> (String, String) {
        let native = sc.dir.to_string_lossy().into_owned();
        let slashed = native.replace('\\', "/");
        (native, slashed)
    }

    #[cfg(windows)]
    #[test]
    fn parents_drive_absolute_slash_form_lands_on_the_drive() {
        // D1: cwd and operand on the same drive — the tree must land
        // at the operand's absolute target, never under the cwd.
        let sc = ScratchCtx::new("mkdir1870d1");
        let (_native, slashed) = scratch_spellings(&sc);
        let operand = format!("{slashed}/d1/x/y");
        let (r, _out, err) = run_mkdir_io(&sc, &["-p", &operand]);
        assert_eq!(r, 0, "stderr: {err}");
        assert!(
            sc.path("d1/x/y").is_dir(),
            "target must exist at the drive-absolute location"
        );
    }

    #[cfg(windows)]
    #[test]
    fn parents_drive_absolute_backslash_form_creates_parents() {
        // D2: the backslash spelling must create the whole chain; a
        // pre-existing first parent changes nothing (the old walk
        // still failed one level down).
        let sc = ScratchCtx::new("mkdir1870d2");
        let (native, _slashed) = scratch_spellings(&sc);
        let operand = format!("{native}\\d2\\sub\\leaf");
        let (r, out, err) = run_mkdir_io(&sc, &["-pv", &operand]);
        assert_eq!(r, 0, "stderr: {err}");
        assert!(sc.path("d2/sub/leaf").is_dir());
        // [GNU] -v names each created directory by the operand's own
        // prefixes, spelled as given.
        assert_eq!(
            out,
            format!(
                "mkdir: created directory '{native}\\d2'\n\
                 mkdir: created directory '{native}\\d2\\sub'\n\
                 mkdir: created directory '{native}\\d2\\sub\\leaf'\n"
            )
        );
        let operand2 = format!("{native}\\d2\\sub2\\leaf2");
        let (r, _out, err) = run_mkdir_io(&sc, &["-p", &operand2]);
        assert_eq!(r, 0, "stderr: {err}");
        assert!(sc.path("d2/sub2/leaf2").is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn parents_drive_absolute_cross_drive_forms() {
        // D1b/D2c guards: cross-drive spellings must create at the
        // named drive's root. The slash form happened to land
        // correctly before the fix (the other drive's per-drive cwd
        // is its root); the backslash form failed like D2. Self-skips
        // when no second writable drive root exists on the host.
        let sc = ScratchCtx::new("mkdir1870x");
        let (native, _slashed) = scratch_spellings(&sc);
        let scratch_drive = native.as_bytes()[0] as char;
        let other = if scratch_drive.eq_ignore_ascii_case(&'C') {
            'D'
        } else {
            'C'
        };
        let uniq = format!("winux1870-{}", std::process::id());
        let bs_root = format!("{other}:\\{uniq}-bs");
        if std::fs::create_dir(&bs_root).is_err() {
            return; // no usable second drive on this host
        }
        let operand = format!("{bs_root}\\sub\\leaf");
        let (r, _out, err) = run_mkdir_io(&sc, &["-p", &operand]);
        assert_eq!(r, 0, "stderr: {err}");
        assert!(std::path::Path::new(&operand).is_dir());
        let sl_root = format!("{other}:/{uniq}-sl");
        let operand = format!("{sl_root}/sub/leaf");
        let (r, _out, err) = run_mkdir_io(&sc, &["-p", &operand]);
        assert_eq!(r, 0, "stderr: {err}");
        assert!(std::path::Path::new(&sl_root)
            .join("sub")
            .join("leaf")
            .is_dir());
        let _ = std::fs::remove_dir_all(&bs_root);
        let _ = std::fs::remove_dir_all(format!("{other}:\\{uniq}-sl"));
    }

    #[cfg(windows)]
    #[test]
    fn parents_posix_drive_form_still_folds() {
        // Guard: the "/c/..." dialect keeps folding onto the drive
        // (the #1231 face) — the anchor change must not disturb it.
        let sc = ScratchCtx::new("mkdir1870p");
        let (native, slashed) = scratch_spellings(&sc);
        let drive = (native.as_bytes()[0] as char).to_ascii_lowercase();
        let operand = format!("/{drive}{}/p1/a/b", &slashed[2..]);
        let (r, _out, err) = run_mkdir_io(&sc, &["-p", &operand]);
        assert_eq!(r, 0, "stderr: {err}");
        assert!(sc.path("p1/a/b").is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn no_parents_drive_absolute_keeps_single_create() {
        // Guard: without -p the drive-absolute spellings keep plain
        // single-create semantics (missing parent fails, existing
        // parent creates the leaf only), and -p on a bare drive root
        // stays a silent no-op.
        let sc = ScratchCtx::new("mkdir1870np");
        let (native, slashed) = scratch_spellings(&sc);
        let operand = format!("{native}\\np-missing\\leaf");
        let (r, _o, _e) = run_mkdir_io(&sc, &[&operand]);
        assert_eq!(r, 1);
        let operand = format!("{slashed}/np-missing/leaf");
        let (r, _o, _e) = run_mkdir_io(&sc, &[&operand]);
        assert_eq!(r, 1);
        std::fs::create_dir(sc.path("np-here")).unwrap();
        let operand = format!("{native}\\np-here\\leaf");
        let (r, _o, err) = run_mkdir_io(&sc, &[&operand]);
        assert_eq!(r, 0, "stderr: {err}");
        assert!(sc.path("np-here/leaf").is_dir());
        let root = format!("{}:\\", native.as_bytes()[0] as char);
        let (r, _o, err) = run_mkdir_io(&sc, &["-p", &root]);
        assert_eq!(r, 0, "stderr: {err}");
    }

    #[cfg(windows)]
    #[test]
    fn explicit_mode_ignores_process_umask() {
        // [GNU] coreutils mkdir.c main(): umask only shapes the raw mkdir()
        // call (options.umask_self = umask & ~options.mode) and gnulib
        // mkdir-p.c finishes the leaf with an explicit dirchownmod, so the
        // compiled -m mode lands exactly. WSL coreutils 9.4 oracle under
        // `umask 077`: -m 644 -> 644, -m 555 -> 555, -m =r -> 400,
        // -m =w -> 200, -m +w -> 777. The read-only attribute mirrors the
        // owner-write bit of those modes.
        extern "C" {
            fn _umask(newmask: i32) -> i32;
        }
        // Tight window discipline: the process-wide CRT umask is flipped to
        // 077 only around the mkdir calls; every spec exercised here is
        // either numeric or who-specified, so concurrent tests that read the
        // umask through who-omitted symbolic paths would be the only
        // exposure (none exist today).
        let old = unsafe { _umask(0o077) };
        let sc = ScratchCtx::new("mkdir7");
        // numeric: exact 644 despite umask 077 -> owner-write present
        assert_eq!(run_mkdir(&sc, &["-m", "644", "u1"]), 0);
        assert!(!std::fs::symlink_metadata(sc.path("u1"))
            .unwrap()
            .permissions()
            .readonly());
        // numeric: exact 555 -> owner-write absent
        assert_eq!(run_mkdir(&sc, &["-m", "555", "u2"]), 0);
        assert!(std::fs::symlink_metadata(sc.path("u2"))
            .unwrap()
            .permissions()
            .readonly());
        // symbolic who-omitted: umask-gated (=r -> 0400, =w -> 0200,
        // +w -> 0777 under umask 077)
        assert_eq!(run_mkdir(&sc, &["-m", "=r", "u3"]), 0);
        assert!(std::fs::symlink_metadata(sc.path("u3"))
            .unwrap()
            .permissions()
            .readonly());
        assert_eq!(run_mkdir(&sc, &["-m", "=w", "u4"]), 0);
        assert!(!std::fs::symlink_metadata(sc.path("u4"))
            .unwrap()
            .permissions()
            .readonly());
        assert_eq!(run_mkdir(&sc, &["-m", "+w", "u5"]), 0);
        assert!(!std::fs::symlink_metadata(sc.path("u5"))
            .unwrap()
            .permissions()
            .readonly());
        unsafe { _umask(old) };
        unset_readonly(&sc.path("u2"));
        unset_readonly(&sc.path("u3"));
    }

    // ==================================================================
    // Creation umask (#2143, FS-D1): the shell's umask reaches the
    // spawned command through the rubash `__RUBASH_UMASK` export and
    // must shape every created directory — 0777 & ~umask, applied as
    // owner-write -> read-only attribute plus the full 9-bit shape on
    // the object's DACL (the recognized-shape readback answers stat /
    // current_mode).
    // ==================================================================

    #[cfg(windows)]
    #[test]
    fn umask_077_lands_700_and_round_trips() {
        let mut sc = ScratchCtx::new("mkdir2143a");
        let strict = crate::modemap::creation_dacl_round_trip(&sc.dir);
        sc.env.set("__RUBASH_UMASK", "0077");
        assert_eq!(run_mkdir(&sc, &["d"]), 0);
        if !strict {
            // The volume cannot persist the creation DACL: the layer
            // degrades to the read-only attribute model and 700 (owner
            // write present) keeps reporting 755.
            assert_eq!(crate::fs_win::acl_mode_path(&sc.path("d")), None);
            assert_eq!(crate::modemap::current_mode(&sc.path("d")), 0o755);
            return;
        }
        assert_eq!(
            crate::fs_win::acl_mode_path(&sc.path("d")),
            Some(0o700),
            "the creation DACL carries the exact umask-filtered mode"
        );
        assert_eq!(crate::modemap::current_mode(&sc.path("d")), 0o700);
        // The stat face: stat -c %a answers from the recognized DACL.
        let owned: Vec<std::ffi::OsString> =
            ["-c", "%a", "d"].iter().map(Into::into).collect();
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        assert_eq!(
            crate::stat::stat_cmd(&owned, &mut io.split(), &ctx).unwrap(),
            0
        );
        assert_eq!(io.out(), "700\n");
    }

    #[cfg(windows)]
    #[test]
    fn umask_027_lands_750() {
        let mut sc = ScratchCtx::new("mkdir2143b");
        let strict = crate::modemap::creation_dacl_round_trip(&sc.dir);
        sc.env.set("__RUBASH_UMASK", "0027");
        assert_eq!(run_mkdir(&sc, &["d"]), 0);
        if !strict {
            assert_eq!(crate::fs_win::acl_mode_path(&sc.path("d")), None);
            assert_eq!(crate::modemap::current_mode(&sc.path("d")), 0o755);
            return;
        }
        assert_eq!(crate::fs_win::acl_mode_path(&sc.path("d")), Some(0o750));
        assert_eq!(crate::modemap::current_mode(&sc.path("d")), 0o750);
    }

    #[cfg(windows)]
    #[test]
    fn umask_022_keeps_the_synthesized_default_shape() {
        // 0777 & ~022 = 755 — the shape the attribute model already
        // reports — so no DACL is written and the plain creations of the
        // umask-022 majority keep their inherited ACLs.
        let mut sc = ScratchCtx::new("mkdir2143c");
        sc.env.set("__RUBASH_UMASK", "0022");
        assert_eq!(run_mkdir(&sc, &["d"]), 0);
        assert_eq!(crate::fs_win::acl_mode_path(&sc.path("d")), None);
        assert_eq!(crate::modemap::current_mode(&sc.path("d")), 0o755);
    }

    #[cfg(windows)]
    #[test]
    fn parents_umask_077_ancestors_and_leaf() {
        // [GNU] mkdir.c make_ancestor: umask_ancestor =
        // umask & ~(S_IWUSR | S_IXUSR); umask 077 keeps owner-w/x, so
        // ancestors land 700 exactly like the leaf.
        let mut sc = ScratchCtx::new("mkdir2143d");
        let strict = crate::modemap::creation_dacl_round_trip(&sc.dir);
        sc.env.set("__RUBASH_UMASK", "0077");
        assert_eq!(run_mkdir(&sc, &["-p", "a/b/c"]), 0);
        if !strict {
            for p in ["a", "a/b", "a/b/c"] {
                assert_eq!(crate::fs_win::acl_mode_path(&sc.path(p)), None, "p={p}");
                assert_eq!(crate::modemap::current_mode(&sc.path(p)), 0o755, "p={p}");
            }
            return;
        }
        for p in ["a", "a/b", "a/b/c"] {
            assert_eq!(
                crate::fs_win::acl_mode_path(&sc.path(p)),
                Some(0o700),
                "p={p}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn explicit_mode_still_bypasses_the_umask() {
        // [GNU] -m 644 under umask 077 lands exactly 644 (the compiled
        // mode bypasses the umask); the DACL makes it observable.
        let mut sc = ScratchCtx::new("mkdir2143e");
        let strict = crate::modemap::creation_dacl_round_trip(&sc.dir);
        sc.env.set("__RUBASH_UMASK", "0077");
        assert_eq!(run_mkdir(&sc, &["-m", "644", "d"]), 0);
        if !strict {
            assert_eq!(crate::fs_win::acl_mode_path(&sc.path("d")), None);
            assert_eq!(crate::modemap::current_mode(&sc.path("d")), 0o755);
            return;
        }
        assert_eq!(crate::fs_win::acl_mode_path(&sc.path("d")), Some(0o644));
        assert_eq!(crate::modemap::current_mode(&sc.path("d")), 0o644);
    }

    #[cfg(windows)]
    #[test]
    fn creating_under_regular_file_reports_enotdir() {
        // Issue #2250: mkdir blockfile/sub2 reports ENOTDIR, matching GNU
        // coreutils 9.4, while mkdir missing/sub2 keeps ENOENT.
        let sc = ScratchCtx::new("mkdir_2250_enotdir");
        std::fs::write(sc.path("blockfile"), b"f\n").unwrap();

        let (rc, _out, err) = run_mkdir_io(&sc, &["blockfile/sub2"]);
        assert_eq!(rc, 1, "{err}");
        assert!(
            err.contains("cannot create directory 'blockfile/sub2': Not a directory"),
            "{err}"
        );

        let (rc_deep, _out, err_deep) = run_mkdir_io(&sc, &["blockfile/a/b"]);
        assert_eq!(rc_deep, 1, "{err_deep}");
        assert!(
            err_deep.contains("cannot create directory 'blockfile/a/b': Not a directory"),
            "{err_deep}"
        );

        let (rc_miss, _out, err_miss) = run_mkdir_io(&sc, &["missing/sub2"]);
        assert_eq!(rc_miss, 1, "{err_miss}");
        assert!(
            err_miss.contains("cannot create directory 'missing/sub2': No such file or directory"),
            "{err_miss}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn parents_drive_absolute_dot_segment_names_failing_component() {
        let sc = ScratchCtx::new("mkdir_dot_enotdir");
        let file = sc.path("f1");
        std::fs::write(&file, b"x").unwrap();
        let target = format!("{}\\.\\z", file.display());
        let (rc, _out, err) = run_mkdir_io(&sc, &["-p", &target]);
        assert_eq!(rc, 1, "{err}");
        assert!(
            err.contains(&format!("cannot create directory '{}':", file.display())),
            "expected failing component {}, got: {err}",
            file.display()
        );
    }
}
