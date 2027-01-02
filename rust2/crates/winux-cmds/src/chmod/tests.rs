use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(args: &[&str], sc: &ScratchCtx) -> (u32, String, String) {
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(|s| s.into()).collect();
    let r = chmod_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

fn mode_of(sc: &ScratchCtx, name: &str) -> u32 {
    current_mode(&sc.path(name))
}

#[test]
fn octal_drives_readonly_attribute() {
    let sc = ScratchCtx::new("chmod");
    std::fs::write(sc.path("f"), "x").unwrap();
    assert_eq!(run(&["444", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 == 0); // readonly persisted
    assert_eq!(run(&["644", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 != 0);
    // 0000 clears owner-write too
    assert_eq!(run(&["0000", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 == 0);
}

#[test]
fn symbolic_multi_clause() {
    let sc = ScratchCtx::new("chmod2");
    std::fs::write(sc.path("f"), "x").unwrap();
    // u+rwx,go+rx from 644 -> 755: owner-w stays on -> writable
    assert_eq!(run(&["u+rwx,go+rx", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 != 0);
    // a=r,u+w: owner keeps w
    assert_eq!(run(&["a=r,u+w", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 != 0);
    // a=r only -> readonly
    assert_eq!(run(&["a=r", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 == 0);
}

#[test]
fn x_semantics_and_specials_parse() {
    let sc = ScratchCtx::new("chmod3");
    std::fs::write(sc.path("f"), "x").unwrap();
    std::fs::create_dir(sc.path("d")).unwrap();
    // u+X on a plain file: no-op (no x anywhere pre-change)
    assert_eq!(run(&["u+X", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 != 0);
    // u+X on a dir: dirs are traversable; readonly untouched
    assert_eq!(run(&["u+X", "d"], &sc).0, 0);
    assert!(mode_of(&sc, "d") & 0o200 != 0);
    // special-bit modes parse and persist via owner-w only
    assert_eq!(run(&["4755", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 != 0);
    assert_eq!(run(&["1755", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 != 0);
}

#[test]
fn error_paths() {
    let sc = ScratchCtx::new("chmod4");
    std::fs::write(sc.path("f"), "x").unwrap();
    // invalid mode aborts before touching the file
    let (r, _, e) = run(&["badmode", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("invalid mode: 'badmode'"));
    // ... and before any file-access diagnostic: GNU validates the mode
    // up front (chmod.c:662-667 before process_files at :685). Probe:
    //   chmod u+gr missing.txt -> invalid mode, never cannot access.
    let (r, _, e) = run(&["u+gr", "missingfile"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("invalid mode: 'u+gr'"), "{e}");
    assert!(!e.contains("cannot access"), "{e}");
    // A copy letter mixed with another perm char is invalid (probe:
    // u+ug / g+ur rc 1); the copy-alone forms stay valid.
    for bad in ["u+ug", "g+ur"] {
        let (r, _, e) = run(&[bad, "f"], &sc);
        assert_eq!(r, 1, "{bad}");
        assert!(e.contains(&format!("invalid mode: '{bad}'")), "{e}");
    }
    assert_eq!(run(&["u+g", "f"], &sc).0, 0);
    // GNU wording has the colon (verified)
    let (r, _, e) = run(&["077777", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("invalid mode: '077777'"));
    // missing file continues to the next operand
    let (r, _, e) = run(&["644", "missingfile", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("cannot access 'missingfile'"));
    assert!(mode_of(&sc, "f") & 0o200 != 0);
    // invalid spec never touches files
    let (r, _, _) = run(&["zz", "f"], &sc);
    assert_eq!(r, 1);
    // valid no-op forms succeed (GNU verified rc 0)
    assert_eq!(run(&["u+", "f"], &sc).0, 0);
    assert_eq!(run(&["=", "f"], &sc).0, 0);
    assert_eq!(run(&["+", "f"], &sc).0, 0);
    // multiple ops in one clause
    assert_eq!(run(&["u+r-w", "f"], &sc).0, 0);
}

#[test]
fn operand_grammar() {
    let sc = ScratchCtx::new("chmod5");
    std::fs::write(sc.path("f"), "x").unwrap();
    let (r, _, e) = run(&["644"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("missing operand after '644'"));
    let (r, _, e) = run(&[], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("missing operand"));
    // `-` is a literal filename operand (GNU verified)
    let (r, _, e) = run(&["644", "-"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("cannot access '-'"));
}

#[test]
fn reference_forms() {
    let sc = ScratchCtx::new("chmod6");
    std::fs::write(sc.path("f"), "x").unwrap();
    std::fs::write(sc.path("rf"), "x").unwrap();
    assert_eq!(run(&["444", "rf"], &sc).0, 0);
    // plain --reference applies the reference mode
    assert_eq!(run(&["--reference=rf", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 == 0);
    // --reference + MODE operand: the mode word is a FILE operand (GNU
    // verified: cannot access '644', rc 1, other file still changed).
    // f is read-only now, so use a fresh target file.
    std::fs::write(sc.path("g"), "x").unwrap();
    let (r, _, e) = run(&["644", "--reference=rf", "g"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("cannot access '644'"));
    assert!(mode_of(&sc, "f") & 0o200 == 0);
    // missing reference file
    let (r, _, e) = run(&["--reference=nonexist", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("failed to get attributes of 'nonexist'"));
}

#[test]
fn verbose_wording() {
    let sc = ScratchCtx::new("chmod7");
    std::fs::write(sc.path("f"), "x").unwrap();
    // fresh file reconstructs 0644; 644 -> retained (exit-mode in gate)
    let (r, out, _) = run(&["-v", "644", "f"], &sc);
    assert_eq!(r, 0);
    assert!(out.contains("mode of 'f' retained as 0644 (rw-r--r--)"));
    let (r, out, _) = run(&["-v", "755", "f"], &sc);
    assert_eq!(r, 0);
    assert!(out.contains("mode of 'f' changed from 0644 (rw-r--r--) to 0755 (rwxr-xr-x)"));
    // -c prints only on change. Execute bits live in the model only,
    // so the persisted file reads back 0644 after the 755 above: use
    // fresh files for the -c cases (w-bit persistence is real).
    std::fs::write(sc.path("g"), "x").unwrap();
    let (r, out, _) = run(&["-c", "644", "g"], &sc);
    assert_eq!(r, 0);
    assert!(out.is_empty());
    let (r, out, _) = run(&["-c", "444", "g"], &sc);
    assert_eq!(r, 0);
    assert!(out.contains("changed from 0644 (rw-r--r--) to 0444 (r--r--r--)"));
    // -f suppresses diagnostics, keeps status
    let (r, _, e) = run(&["-f", "644", "missing"], &sc);
    assert_eq!(r, 1);
    assert!(e.is_empty());
}

#[test]
fn recursive_preorder() {
    let sc = ScratchCtx::new("chmod8");
    std::fs::create_dir_all(sc.path("sub/deep")).unwrap();
    std::fs::write(sc.path("sub/aa"), "x").unwrap();
    std::fs::write(sc.path("sub/deep/x"), "x").unwrap();
    let (r, out, _) = run(&["-vR", "700", "sub"], &sc);
    assert_eq!(r, 0);
    // GNU preorder: sub, sub/aa, sub/deep, sub/deep/x (verified order)
    let i1 = out.find("mode of 'sub' changed").unwrap();
    let i2 = out.find("mode of 'sub/aa' changed").unwrap();
    let i3 = out.find("mode of 'sub/deep' changed").unwrap();
    let i4 = out.find("mode of 'sub/deep/x' changed").unwrap();
    assert!(i1 < i2 && i2 < i3 && i3 < i4);
    // 700 keeps owner-write -> files stay writable (read-only attr off);
    // a 444 pass flips them
    assert!(mode_of(&sc, "sub/deep/x") & 0o200 != 0);
    assert_eq!(run(&["-R", "444", "sub"], &sc).0, 0);
    assert!(mode_of(&sc, "sub/deep/x") & 0o200 == 0);
    // dirs never take the read-only attribute (documented NTFS rule)
    std::fs::write(sc.path("sub/bb"), "x").unwrap();
    assert_eq!(run(&["-R", "444", "sub"], &sc).0, 0);
    let md = std::fs::metadata(sc.path("sub")).unwrap();
    assert!(!md.permissions().readonly());
}

#[test]
fn preserve_root_refusal() {
    // GNU coreutils 9.4 refusal is OPT-IN: `bool preserve_root = false`
    // in main (chmod.c), the two-line ROOT_DEV_INO_WARN fires only with
    // explicit --preserve-root (probed M1 A/B cells, M2 P-cells), the
    // last of --preserve-root/--no-preserve-root wins (P15/P16), and a
    // non-"/" spelling prints the "(same as '/')" suffix (P3-P5). The
    // sandbox shell root is the namespace "/" and stays walkable by
    // default exactly like GNU.
    let mut sc = ScratchCtx::new("chmod9");
    sc.env.set("__RUBASH_SHELL_ROOT", &sc.dir.to_string_lossy());
    std::fs::write(sc.path("f"), "x").unwrap();
    // default: GNU walks "/" (M1 B1) — the sandbox walk succeeds
    assert_eq!(run(&["-R", "755", "."], &sc).0, 0);
    // Read-only sentinel (handover requirement): a refused 755 pass must
    // leave the file's attributes untouched. Create it AFTER the default
    // walk, then assert the refusal path never reached apply_mode.
    std::fs::write(sc.path("sentinel"), "s").unwrap();
    let mut perms = std::fs::metadata(sc.path("sentinel"))
        .unwrap()
        .permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(sc.path("sentinel"), perms).unwrap();
    let before = std::fs::metadata(sc.path("sentinel")).unwrap();
    // explicit --preserve-root refuses with the suffix form (P4 `/.`)
    let (r, _, e) = run(&["-R", "--preserve-root", "755", "."], &sc);
    assert_eq!(r, 1);
    let after = std::fs::metadata(sc.path("sentinel")).unwrap();
    assert!(
        after.permissions().readonly(),
        "refused 755 pass cleared the read-only sentinel"
    );
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified().ok(), after.modified().ok());
    assert!(
        e.contains("chmod: it is dangerous to operate recursively on '.' (same as '/')"),
        "{e}"
    );
    assert!(e.contains("chmod: use --no-preserve-root to override this failsafe"));
    // last flag wins (P15: --preserve-root --no-preserve-root walks)
    assert_eq!(
        run(
            &["-R", "--preserve-root", "--no-preserve-root", "755", "."],
            &sc
        )
        .0,
        0
    );
    let (r, _, e) = run(
        &["-R", "--no-preserve-root", "--preserve-root", "755", "."],
        &sc,
    );
    assert_eq!(r, 1);
    assert!(e.contains("it is dangerous to operate recursively on '.'"));
    // the failsafe is recursion-scoped: non-recursive on the root is
    // GNU E1/E3 (no refusal)
    assert_eq!(run(&["755", "."], &sc).0, 0);
    // per-operand order: the refusal fires at the operand's position,
    // later operands still processed (g7)
    std::fs::create_dir_all(sc.path("sub")).unwrap();
    std::fs::write(sc.path("sub/x"), "x").unwrap();
    let (r, _, e) = run(&["-R", "--preserve-root", "755", "nosuch", "."], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("cannot access 'nosuch'"));
    // deep operand is fine under explicit --preserve-root
    let (r, out, _) = run(&["-R", "--preserve-root", "755", "sub"], &sc);
    assert_eq!(r, 0, "{out}");
}

#[test]
fn native_root_floor_refusal() {
    // A1 adjudication (blocker 1 matrix): GNU walks "/" by default, but
    // a recursive walk of a REAL native volume root is refused even
    // without --preserve-root and even with --no-preserve-root. The
    // end-to-end cells below use only spellings that are lexically
    // volume roots but NOT real walkable trees on this host, so a
    // guard regression fails the test without touching anything; the
    // real-root identities are covered by the pure-predicate unit
    // (is_native_root_operand) in fsutil, which never touches the
    // filesystem by contract.
    let sc = ScratchCtx::new("chmod-floor");
    for op in ["Q:\\", "Q:/", "//nosuchsrv-accept/share"] {
        let (r, _, e) = run(&["-R", "755", op], &sc);
        assert_eq!(r, 1, "floor {op}: {e}");
        assert!(
            e.contains("it is dangerous to operate recursively on"),
            "floor {op}: {e}"
        );
        // flag-independent: the floor survives --no-preserve-root
        let (r, _, e) = run(
            &["-R", "--no-preserve-root", "--preserve-root", "755", op],
            &sc,
        );
        assert_eq!(r, 1, "floor+flag {op}");
        assert!(e.contains("it is dangerous to operate recursively on"));
    }
    // non-recursive on a root spelling is not the failsafe's business
    // (GNU E1/E3): plain access failure, no refusal
    let (r, _, e) = run(&["755", "Q:\\nosuch"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("cannot access"));
    assert!(!e.contains("dangerous"));
}

#[test]
fn dash_mode_words() {
    // GNU chmod.c optstring declares the mode letters as optional-
    // argument short options; a dash token whose first non-{v,c,f,R}
    // char is a mode letter is the MODE word (probed Q1/Q2/Q5/Q6).
    let sc = ScratchCtx::new("chmod-dash");
    std::fs::write(sc.path("f"), "x").unwrap();
    // `-X` modes the file (Q1: rc 0, silent)
    assert_eq!(run(&["-X", "f"], &sc).0, 0);
    // `-wX 755 f` -> mode "-wX", "755" demoted to a file operand (Q6)
    let (r, _, e) = run(&["-wX", "755", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("cannot access '755'"), "{e}");
    // `755 -X f` same demotion (Q5)
    let (r, _, e) = run(&["755", "-X", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("cannot access '755'"), "{e}");
    // `-Q` is still an invalid option (Q2)
    let (r, _, e) = run(&["-Q", "755", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("invalid option -- 'Q'"));
    assert!(e.contains("Try 'chmod --help' for more information."));
    // `-q` too (Q3)
    let (r, _, e) = run(&["-q", "755", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("invalid option -- 'q'"));
    // `-R755` becomes the invalid mode "-R755" (getopt grabs the token)
    let (r, _, e) = run(&["-R755", "f"], &sc);
    assert_eq!(r, 1);
    assert!(e.contains("invalid mode: '-R755'"), "{e}");
    // real dash modes apply: -r clears every read bit
    assert_eq!(run(&["-r", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 == 0);
    // adding w back goes through the positional mode word ("+w" is a
    // non-dash token -> plain mode operand, GNU `chmod +w f`)
    assert_eq!(run(&["+w", "f"], &sc).0, 0);
    assert!(mode_of(&sc, "f") & 0o200 != 0);
}

#[test]
fn junction_to_volume_root_is_refused() {
    // Blocker 3 e2e: a junction whose TARGET is a volume root carries
    // the root identity through the link (GNU refuses
    // `chmod -RH --preserve-root <symlink-to-root>` via stat(dev,ino);
    // the Windows analog refuses before any traversal). The refusal is
    // lexical (read_link + normalize), so nothing is walked even if
    // the guard were broken is impossible here: the refusal precedes
    // every filesystem call. Junctions need no privilege (mklink /J).
    let sc = ScratchCtx::new("chmod-junc");
    let out = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(sc.path("junc-root"))
        .arg("C:\\")
        .output()
        .expect("mklink /J");
    if !out.status.success() {
        // junction creation unavailable on this host: skip safely
        return;
    }
    for flags in [vec!["-R", "755"], vec!["-R", "--preserve-root", "755"]] {
        let mut argv = flags;
        argv.push("junc-root");
        let (r, _, e) = run(&argv, &sc);
        assert_eq!(r, 1, "junction refusal: {e}");
        assert!(
            e.contains("it is dangerous to operate recursively on"),
            "{e}"
        );
        assert!(e.contains("use --no-preserve-root to override this failsafe"));
    }
    // a junction onto a SUBDIRECTORY of the sandbox is not a root:
    // GNU COMFOLLOW traverses the referent (probed C3)
    std::fs::create_dir_all(sc.path("sub/deep")).unwrap();
    std::fs::write(sc.path("sub/deep/x"), "x").unwrap();
    let out = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(sc.path("junc-sub"))
        .arg(sc.path("sub"))
        .output()
        .expect("mklink /J");
    if out.status.success() {
        let (r, _, e) = run(&["-R", "755", "junc-sub"], &sc);
        assert_eq!(r, 0, "{e}");
    }
}

#[test]
fn traversal_skips_symlinks_with_verbose_line() {
    // GNU FTS_PHYSICAL: -R never chmods symlink entries; -v prints the
    // skip line with the entry path (probed C1), non-verbose is silent.
    let sc = ScratchCtx::new("chmod-sym");
    std::fs::create_dir(sc.path("dir")).unwrap();
    std::fs::write(sc.path("dir/f"), "x").unwrap();
    let target = sc.path("dir/f");
    let link = sc.path("dir/lf");
    #[cfg(windows)]
    {
        // symlinks need privilege; a plain file stand-in would not be
        // a symlink — only assert when creation succeeds
        if std::os::windows::fs::symlink_file(&target, &link).is_err() {
            return;
        }
    }
    let (r, out, _) = run(&["-vR", "700", "dir"], &sc);
    assert_eq!(r, 0);
    assert!(
        out.contains("neither symbolic link 'dir/lf' nor referent has been changed"),
        "{out}"
    );
    // target untouched by the skip
    assert!(mode_of(&sc, "dir/f") & 0o200 != 0);
    // non-verbose: silent skip
    std::fs::write(sc.path("dir/g"), "x").unwrap();
    let (r, out, _) = run(&["-R", "700", "dir"], &sc);
    assert_eq!(r, 0);
    assert!(!out.contains("neither symbolic link"), "{out}");
}

#[test]
fn dangling_symlink_operand_is_its_own_diagnostic() {
    // #2007, GNU coreutils 9.4 (oracle-probed): a dangling
    // command-line symlink is not "cannot access" — stderr gets
    // `cannot operate on dangling symlink 'X'`, -v adds
    // `'X' could not be accessed` on stdout (-c does not), -f
    // silences both, and the run fails in every case.
    let sc = ScratchCtx::new("chmod-dangle");
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_file(sc.path("gone"), sc.path("dangling")).is_err() {
            return;
        }
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(sc.path("gone"), sc.path("dangling")).unwrap();
    }
    let (r, out, err) = run(&["755", "dangling"], &sc);
    assert_eq!(r, 1);
    assert!(
        err.contains("chmod: cannot operate on dangling symlink 'dangling'"),
        "{err}"
    );
    assert!(out.is_empty(), "{out}");
    let (r, out, err) = run(&["-v", "755", "dangling"], &sc);
    assert_eq!(r, 1);
    assert!(
        err.contains("chmod: cannot operate on dangling symlink 'dangling'"),
        "{err}"
    );
    assert!(out.contains("'dangling' could not be accessed"), "{out}");
    let (r, out, _) = run(&["-c", "755", "dangling"], &sc);
    assert_eq!(r, 1);
    assert!(out.is_empty(), "{out}");
    let (r, out, err) = run(&["-f", "755", "dangling"], &sc);
    assert_eq!(r, 1);
    assert!(out.is_empty(), "{out}");
    assert!(err.is_empty(), "{err}");
}
