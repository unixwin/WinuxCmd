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
