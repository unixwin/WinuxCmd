use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run_sc(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = ln_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

fn setup(tag: &str) -> ScratchCtx {
    let sc = ScratchCtx::new(tag);
    std::fs::write(sc.path("tgt"), "A1").unwrap();
    std::fs::write(sc.path("a"), "aaa").unwrap();
    std::fs::write(sc.path("b"), "bbb").unwrap();
    std::fs::create_dir(sc.path("dd")).unwrap();
    sc
}

fn run(args: &[&str]) -> (u32, String, String) {
    let sc = setup("ln");
    run_sc(&sc, args, "")
}

#[test]
fn hard_link_basics() {
    let sc = setup("ln-basic");
    let (r, out, err) = run_sc(&sc, &["tgt", "lnk"], "");
    assert_eq!((r, out.as_str(), err.as_str()), (0, "", ""));
    let m1 = std::fs::metadata(sc.path("tgt")).unwrap();
    let m2 = std::fs::metadata(sc.path("lnk")).unwrap();
    assert_eq!(m1.len(), 2);
    assert_eq!(m2.len(), 2);
    // content matches
    assert_eq!(std::fs::read_to_string(sc.path("lnk")).unwrap(), "A1");
    // existing dst without -f
    let (r, _, e) = run_sc(&sc, &["a", "b"], "");
    assert_eq!(r, 1);
    assert!(e.contains("failed to create hard link 'b': File exists"));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
    // -f replaces
    let (r, _, _) = run_sc(&sc, &["-f", "a", "b"], "");
    assert_eq!(r, 0);
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    // directory hard link refused
    let (r, _, e) = run_sc(&sc, &["dd", "dl"], "");
    assert_eq!(r, 1);
    assert!(e.contains("hard link not allowed for directory"));
    // missing source
    let (r, _, e) = run_sc(&sc, &["nosuch", "lnk2"], "");
    assert_eq!(r, 1);
    assert!(e.contains("failed to access 'nosuch': No such file or directory"));
}

#[test]
fn issue1726_empty_operands_are_not_the_cwd() {
    // The shared operand boundary (fs_win::api_path) used to
    // absolutize "" onto the cwd, so `ln "" x2` statted the cwd as
    // a directory, `ln -s "" x` created a link to nothing
    // meaningful, and `ln a ""` / `ln -t "" a` resolved the
    // destination onto the cwd (GNU 9.4: ENOENT, rc 1, all shapes).
    let sc = setup("ln-empty");
    let (r, _, e) = run_sc(&sc, &["", "x2"], "");
    assert_eq!(r, 1);
    assert!(e.contains("failed to access '': No such file or directory"));
    assert!(sc.path("x2").symlink_metadata().is_err());
    let (r, _, e) = run_sc(&sc, &["-s", "", "x"], "");
    assert_eq!(r, 1);
    assert!(e.contains("failed to create symbolic link 'x'"));
    assert!(sc.path("x").symlink_metadata().is_err());
    let (r, _, e) = run_sc(&sc, &["a", ""], "");
    assert_eq!(r, 1);
    assert!(e.contains("failed to create hard link ''"));
    assert_eq!(std::fs::read_to_string(sc.path("a")).unwrap(), "aaa");
    let (r, _, e) = run_sc(&sc, &["-t", "", "a"], "");
    assert_eq!(r, 1);
    assert!(e.contains("target ''"));
}

#[test]
fn link_into_directory() {
    let sc = setup("ln-dir");
    let (r, _, _) = run_sc(&sc, &["tgt", "dd"], "");
    assert_eq!(r, 0);
    assert!(sc.path("dd/tgt").exists());
    // 3+ operands, last is a directory
    let (r, _, _) = run_sc(&sc, &["a", "b", "dd"], "");
    assert_eq!(r, 0);
    assert!(sc.path("dd/a").exists());
    assert!(sc.path("dd/b").exists());
    // 3 operands with non-directory target
    let (r, _, e) = run_sc(&sc, &["a", "b", "c"], "");
    assert_eq!(r, 1);
    assert!(e.contains("target 'c': No such file or directory"));
    // -T forbids directory interpretation (rc 1, GNU)
    let (r, _, e) = run_sc(&sc, &["-T", "a", "dd"], "");
    assert_eq!(r, 1);
    assert!(e.contains("cannot overwrite directory"));
    // 1 operand links into .: GNU attempts the link and reports the OS
    // failure with the joined path (probed: `ln solo` -> "failed to
    // create hard link '.\solo': File exists", rc 1); byte-parity keeps
    // the 1.x native-separator shape
    let sc2 = ScratchCtx::new("ln-one");
    std::fs::write(sc2.path("solo"), "x").unwrap();
    let (r, _, e) = run_sc(&sc2, &["solo"], "");
    assert_eq!(r, 1);
    assert!(e.contains(r"failed to create hard link '.\solo': File exists"));
}

#[test]
fn symlink_mode() {
    // symlink creation may fail without Developer Mode; skip softly
    let sc = setup("ln-sym");
    let (r, _, _) = run_sc(&sc, &["-s", "tgt", "sl"], "");
    if sc.path("sl").symlink_metadata().is_err() {
        // privilege expected on non-developer-mode hosts
        return;
    }
    assert_eq!(r, 0);
    assert_eq!(
        std::fs::read_link(sc.path("sl")).unwrap().to_string_lossy(),
        "tgt"
    );
    // -sf replaces an existing symlink
    let (r, _, _) = run_sc(&sc, &["-sf", "a", "sl"], "");
    assert_eq!(r, 0);
    assert_eq!(
        std::fs::read_link(sc.path("sl")).unwrap().to_string_lossy(),
        "a"
    );
    // -s existing name without -f
    let (r, _, e) = run_sc(&sc, &["-s", "tgt", "sl"], "");
    assert_eq!(r, 1);
    assert!(e.contains("failed to create symbolic link 'sl': File exists"));
    // dangling symlinks are allowed
    let (r, _, _) = run_sc(&sc, &["-s", "nowhere", "dang"], "");
    assert_eq!(r, 0);
    // symlink into a directory operand
    let (r, _, _) = run_sc(&sc, &["-s", "tgt", "dd"], "");
    if r == 0 {
        assert!(sc.path("dd/tgt").symlink_metadata().is_ok());
    }
}

#[test]
fn verbose_output() {
    let sc = setup("ln-v");
    let (r, out, _) = run_sc(&sc, &["-v", "tgt", "lv"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "'lv' => 'tgt'\n");
    // symlink verbose (when privileged)
    let (r, out, _) = run_sc(&sc, &["-sv", "tgt", "slv"], "");
    if r == 0 {
        assert_eq!(out, "'slv' -> 'tgt'\n");
    }
}

#[test]
fn interactive_prompt() {
    let sc = setup("ln-i");
    // GNU: 'n' declines on STDERR and fails rc 1
    let (r, out, e) = run_sc(&sc, &["-i", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
    // answer 'y': replaced
    let (r, _, e) = run_sc(&sc, &["-i", "a", "b"], "y\n");
    assert_eq!(r, 0);
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    // -i with no existing dst: no prompt needed
    let (r, out, _) = run_sc(&sc, &["-i", "a", "fresh"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert!(sc.path("fresh").exists());
}

#[test]
fn interactive_force_last_wins() {
    // rubash#1651 / GNU ln.c:506-513: -f clears interactive, -i
    // clears remove_existing_files; getopt order makes the last
    // of the pair govern. Each cell gets a fresh scratch dir so
    // the dst content is an independent witness.
    // -i -f, answer n: force wins — no prompt, replaced, rc 0.
    let sc = setup("ln-if-1");
    let (r, out, e) = run_sc(&sc, &["-i", "-f", "a", "b"], "n");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert!(e.is_empty());
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    // -f -i, answer n: interactive wins — prompt, declined, rc 1.
    let sc = setup("ln-if-2");
    let (r, out, e) = run_sc(&sc, &["-f", "-i", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
    // -f -i, answer y: prompt shown, replaced, rc 0.
    let sc = setup("ln-if-3");
    let (r, _, e) = run_sc(&sc, &["-f", "-i", "a", "b"], "y\n");
    assert_eq!(r, 0);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    // -i -f, answer y: no prompt (force wins), replaced, rc 0.
    let sc = setup("ln-if-4");
    let (r, _, e) = run_sc(&sc, &["-i", "-f", "a", "b"], "y\n");
    assert_eq!(r, 0);
    assert!(e.is_empty());
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    // Short clusters walk char by char: -if forces, -fi prompts.
    let sc = setup("ln-if-5");
    let (r, _, e) = run_sc(&sc, &["-if", "a", "b"], "n");
    assert_eq!(r, 0);
    assert!(e.is_empty());
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    let sc = setup("ln-if-6");
    let (r, _, e) = run_sc(&sc, &["-fi", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
    // Long forms follow the same order.
    let sc = setup("ln-if-7");
    let (r, _, e) = run_sc(&sc, &["--interactive", "--force", "a", "b"], "n");
    assert_eq!(r, 0);
    assert!(e.is_empty());
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    let sc = setup("ln-if-8");
    let (r, _, e) = run_sc(&sc, &["--force", "--interactive", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
}

#[test]
fn backups() {
    let sc = setup("ln-b");
    // -b keeps the old dst as b~
    let (r, _, _) = run_sc(&sc, &["-b", "a", "b"], "");
    assert_eq!(r, 0);
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
    // --backup=numbered makes .~1~
    let sc2 = setup("ln-b2");
    let (r, _, _) = run_sc(&sc2, &["--backup=numbered", "a", "b"], "");
    assert_eq!(r, 0);
    assert_eq!(std::fs::read_to_string(sc2.path("b")).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(sc2.path("b.~1~")).unwrap(), "bbb");
    // -S suffix
    let sc3 = setup("ln-b3");
    let (r, _, _) = run_sc(&sc3, &["-b", "-S", ".bak", "a", "b"], "");
    assert_eq!(r, 0);
    assert_eq!(std::fs::read_to_string(sc3.path("b.bak")).unwrap(), "bbb");
    // no dst: no backup file created
    let sc4 = setup("ln-b4");
    let (r, _, _) = run_sc(&sc4, &["-b", "-s", "tgt", "bt"], "");
    if r == 0 {
        assert!(sc4.path("bt~").symlink_metadata().is_err());
    }
}

#[test]
fn backup_interactive_prompt_first() {
    // WinuxCmd #1675 / GNU ln.c:277-283 (prompt) then :286+ (backup):
    // with -b and -i the prompt precedes the backup; 'n' declines
    // with NO backup made and rc 1, 'y' backs up then links. Each
    // cell gets a fresh scratch dir so dst/backup contents are
    // independent witnesses.
    // -b -i, answer n: prompt shown, declined, rc 1, no backup.
    let sc = setup("ln-bi-1");
    let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
    assert!(sc.path("b~").symlink_metadata().is_err());
    // -b -i, answer y: prompt shown, backed up, linked, rc 0.
    let sc = setup("ln-bi-2");
    let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "b"], "y\n");
    assert_eq!(r, 0);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
    // Short clusters walk char by char: -bi prompts, -ib prompts.
    let sc = setup("ln-bi-3");
    let (r, _, e) = run_sc(&sc, &["-bi", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(e.contains("ln: replace 'b'? "));
    assert!(sc.path("b~").symlink_metadata().is_err());
    let sc = setup("ln-bi-4");
    let (r, _, e) = run_sc(&sc, &["-ib", "a", "b"], "y\n");
    assert_eq!(r, 0);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
    // Long forms behave the same.
    let sc = setup("ln-bi-5");
    let (r, _, e) = run_sc(&sc, &["--backup", "--interactive", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(e.contains("ln: replace 'b'? "));
    assert!(sc.path("b~").symlink_metadata().is_err());
    // --backup=numbered with -i, answer y: numbered backup after yes.
    let sc = setup("ln-bi-6");
    let (r, _, e) = run_sc(&sc, &["--backup=numbered", "-i", "a", "b"], "y\n");
    assert_eq!(r, 0);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b.~1~")).unwrap(), "bbb");
    assert!(sc.path("b~").symlink_metadata().is_err());
    // Symlink mode, answer n: prompt, no backup, dst untouched (the
    // n-path creates nothing, so no symlink privilege is needed).
    let sc = setup("ln-bi-7");
    let (r, _, e) = run_sc(&sc, &["-b", "-i", "-s", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(e.contains("ln: replace 'b'? "));
    assert_eq!(std::fs::read_to_string(sc.path("b")).unwrap(), "bbb");
    assert!(sc.path("b~").symlink_metadata().is_err());
    // -b -i with no existing dst: no prompt, no backup, link made.
    let sc = setup("ln-bi-8");
    let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "fresh"], "");
    assert_eq!(r, 0);
    assert!(e.is_empty());
    assert!(sc.path("fresh").exists());
    assert!(sc.path("fresh~").symlink_metadata().is_err());
    // Same-file check precedes the prompt (GNU ln.c:255-270 before
    // :277): no prompt, no backup, rc 1.
    let sc = setup("ln-bi-9");
    let (r, _, e) = run_sc(&sc, &["-b", "-i", "b", "b"], "y\n");
    assert_eq!(r, 1);
    assert!(e.contains("are the same file"));
    assert!(!e.contains("replace"));
    assert!(sc.path("b~").symlink_metadata().is_err());
    // Multi-dest into a directory: the fresh dest links silently,
    // the existing one prompts (derived-dest spelling `dd\b`); 'n'
    // declines that one only, rc 1, no backup for it. GNU aggregates
    // each result with `ok &= do_link (...)` (ln.c:673), so one
    // declined dest fails the whole command. dd/b is seeded here
    // (setup() only makes the empty dd directory) so the second dest
    // is genuinely existing and the prompt path is reached.
    let sc = setup("ln-bi-10");
    std::fs::write(sc.path("dd/b"), "ccc").unwrap();
    let (r, _, e) = run_sc(&sc, &["-b", "-i", "a", "b", "dd"], "n\n");
    assert_eq!(r, 1);
    assert!(e.contains(r"ln: replace 'dd\b'? "));
    assert!(sc.path("dd/a").exists());
    assert_eq!(std::fs::read_to_string(sc.path("dd/b")).unwrap(), "ccc");
    assert!(sc.path("dd/b~").symlink_metadata().is_err());
    // Last-wins composes with backup: -b -i -f forces (no prompt,
    // backup made, rc 0); -b -f -i prompts (decline, no backup).
    let sc = setup("ln-bi-11");
    let (r, _, e) = run_sc(&sc, &["-b", "-i", "-f", "a", "b"], "n");
    assert_eq!(r, 0);
    assert!(e.is_empty());
    assert_eq!(std::fs::read_to_string(sc.path("b~")).unwrap(), "bbb");
    let sc = setup("ln-bi-12");
    let (r, _, e) = run_sc(&sc, &["-b", "-f", "-i", "a", "b"], "n");
    assert_eq!(r, 1);
    assert!(e.contains("ln: replace 'b'? "));
    assert!(sc.path("b~").symlink_metadata().is_err());
}

#[test]
fn target_directory_option() {
    let sc = setup("ln-t");
    let (r, _, _) = run_sc(&sc, &["-t", "dd", "tgt"], "");
    assert_eq!(r, 0);
    assert!(sc.path("dd/tgt").exists());
    // -t with a non-directory
    let (r, _, e) = run_sc(&sc, &["-t", "tgt", "a"], "");
    assert_eq!(r, 1);
    assert!(e.contains("target 'tgt'"));
    // errors
    assert_eq!(run(&[]).0, 1);
    let (r, _, e) = run(&[]);
    assert!(e.contains("missing file operand"));
    assert_eq!(run(&["--bogus"]).0, 1);
    assert_eq!(run(&["--help"]).0, 0);
    assert_eq!(run(&["--version"]).0, 0);
    // -- ends options
    let sc2 = setup("ln-dd");
    let (r, _, _) = run_sc(&sc2, &["--", "tgt", "afterdash"], "");
    assert_eq!(r, 0);
    assert!(sc2.path("afterdash").exists());
}

#[test]
fn relative_requires_symbolic() {
    let sc = setup("ln-rel");
    // -r without -s: bare GNU error line (no "Try" hint), rc 1, no link
    let (r, _, e) = run_sc(&sc, &["-r", "tgt", "nope"], "");
    assert_eq!(r, 1);
    assert!(e.contains("cannot do --relative without --symbolic"));
    assert!(!e.contains("Try"));
    assert!(!sc.path("nope").exists());
    // --relative long form behaves the same
    let (r, _, e) = run_sc(&sc, &["--relative", "tgt", "nope2"], "");
    assert_eq!(r, 1);
    assert!(e.contains("cannot do --relative without --symbolic"));
    // the check precedes the missing-operand validation (GNU order)
    let (r, _, e) = run_sc(&sc, &["-r"], "");
    assert_eq!(r, 1);
    assert!(e.contains("cannot do --relative without --symbolic"));
    // -rs creates a symlink whose target is relative to the dst dir.
    // Like symlink_mode: symlink creation needs Developer Mode; skip
    // softly where the privilege is absent (rc 1 + the OS reason).
    let (r, out, _) = run_sc(&sc, &["-rs", "-v", "tgt", "rel1"], "");
    if r == 0 {
        assert!(sc.path("rel1").exists());
        assert!(out.contains("-> 'tgt'"));
    } else {
        assert!(out.is_empty());
        assert!(
            !sc.path("rel1").exists(),
            "a failed -rs must not leave a link"
        );
    }
}

#[test]
fn force_relinks_same_inode_under_a_different_name() {
    // GNU: `ln -f a b` where b is the same inode as a succeeds by
    // removing b and relinking; `ln -f a a` still refuses.
    let sc = setup("ln-force-same");
    std::fs::remove_file(sc.path("b")).unwrap();
    std::fs::hard_link(sc.path("a"), sc.path("b")).unwrap();
    let (r, _, e) = run_sc(&sc, &["-f", "a", "b"], "");
    assert_eq!(r, 0, "err={e}");
    assert!(e.is_empty());
    let (r, _, e) = run_sc(&sc, &["-f", "a", "a"], "");
    assert_eq!(r, 1);
    assert!(e.contains("are the same file"));
}

#[test]
fn second_hard_link_same_inode_reports_file_exists() {
    // GNU 9.4 (#2219, #2229): without -f/-b/-i, `ln target hard`,
    // `ln a a`, and `ln a ./a` all fail with EEXIST from link() rather
    // than the same-file pre-check.
    let sc = setup("ln-hard-eexist");
    let (r, _, e) = run_sc(&sc, &["a", "hard"], "");
    assert_eq!(r, 0, "err={e}");
    let (r, _, e) = run_sc(&sc, &["a", "hard"], "");
    assert_eq!(r, 1);
    assert!(
        e.contains("failed to create hard link 'hard': File exists"),
        "err={e}"
    );
    let (r, _, e) = run_sc(&sc, &["a", "a"], "");
    assert_eq!(r, 1);
    assert!(
        e.contains("failed to create hard link 'a': File exists"),
        "err={e}"
    );
    let (r, _, e) = run_sc(&sc, &["a", "./a"], "");
    assert_eq!(r, 1);
    assert!(
        e.contains("failed to create hard link './a': File exists"),
        "err={e}"
    );
}

#[test]
fn junction_rejects_symbolic_relative_and_unc_and_allows_unvalidated_targets() {
    let sc = setup("ln-junction-guards");
    let (r, _, e) = run_sc(&sc, &["-j", "-s", "sub", "j1"], "");
    assert_eq!(r, 1);
    assert!(e.contains("cannot combine --junction with --symbolic"));

    let (r, _, e) = run_sc(&sc, &["-j", "-r", "sub", "j2"], "");
    assert_eq!(r, 1);
    assert!(e.contains("cannot do --relative with --junction"));

    // UNC targets stay refused (junctions name local volumes only),
    // with the mklink-shaped local-path wording (issue #2080)
    let (r, _, e) = run_sc(&sc, &["-j", r"\\server\share\dir", "j4"], "");
    assert_eq!(r, 1);
    assert!(e.contains("local path"), "err={e}");
    assert!(sc.path("j4").symlink_metadata().is_err());
    let (r, _, e) = run_sc(&sc, &["-j", r"\\?\UNC\server\share\dir", "j5"], "");
    assert_eq!(r, 1);
    assert!(e.contains("local path"), "err={e}");
    assert!(sc.path("j5").symlink_metadata().is_err());
}

#[cfg(windows)]
#[test]
fn junction_target_is_not_validated() {
    // Issue #2080: like mklink /j, -j creates the junction whatever
    // the target is — missing, a file, or a symlink to a directory.
    let sc = setup("ln-junction-dangling");
    // dangling target, and -jv prints exactly one line with the
    // operand spelled as given (no "target does not exist" warning)
    let (r, out, e) = run_sc(&sc, &["-jv", "nowhere", "jlink"], "");
    assert_eq!(r, 0, "err={e}");
    assert_eq!(out, "'jlink' -> 'nowhere'\n");
    assert!(sc.path("jlink").symlink_metadata().is_ok());

    // once the target appears later, the junction resolves into it
    std::fs::create_dir(sc.path("nowhere")).unwrap();
    std::fs::write(sc.path("nowhere/late.txt"), b"late").unwrap();
    assert_eq!(
        std::fs::read_to_string(sc.path("jlink/late.txt")).unwrap(),
        "late"
    );

    // file target: no type check either
    let (r, _, e) = run_sc(&sc, &["-j", "a", "jfile"], "");
    assert_eq!(r, 0, "err={e}");
    assert!(sc.path("jfile").symlink_metadata().is_ok());

    // directory operand still receives the link, as with -s
    let (r, _, e) = run_sc(&sc, &["-j", "nowhere", "dd"], "");
    assert_eq!(r, 0, "err={e}");
    assert!(sc.path("dd/nowhere").symlink_metadata().is_ok());

    // rm -r on a dangling junction removes only the link itself
    let mut rm_io = MemIo::new("");
    let rm_args: Vec<OsString> = vec![OsString::from("-r"), OsString::from("jlink")];
    let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
    assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
    assert!(sc.path("jlink").symlink_metadata().is_err());
}

#[cfg(windows)]
#[test]
fn junction_to_directory_symlink_and_file_target_rm_r() {
    // A junction whose target is a symlink to a directory is fine
    // (symlink_metadata().is_dir() used to reject it, issue #2080).
    // Creating the directory symlink needs Developer Mode; skip
    // softly where the privilege is absent, like symlink_mode.
    let sc = setup("ln-junction-symlink-target");
    std::fs::create_dir_all(sc.path("realdir")).unwrap();
    std::fs::write(sc.path("realdir/inside.txt"), b"via-link").unwrap();
    let (r, _, _) = run_sc(&sc, &["-s", "realdir", "dirlink"], "");
    if r != 0 || sc.path("dirlink").symlink_metadata().is_err() {
        return;
    }
    let (r, _, e) = run_sc(&sc, &["-j", "dirlink", "jdir"], "");
    assert_eq!(r, 0, "err={e}");
    assert_eq!(
        std::fs::read_to_string(sc.path("jdir/inside.txt")).unwrap(),
        "via-link"
    );

    // rm -r on a junction pointing at a FILE removes only the
    // junction; the file target is untouched (issue #2080 regression)
    let (r, _, e) = run_sc(&sc, &["-j", "a", "jfile"], "");
    assert_eq!(r, 0, "err={e}");
    let mut rm_io = MemIo::new("");
    let rm_args: Vec<OsString> = vec![OsString::from("-r"), OsString::from("jfile")];
    let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
    assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
    assert!(sc.path("jfile").symlink_metadata().is_err());
    assert_eq!(std::fs::read_to_string(sc.path("a")).unwrap(), "aaa");

    #[cfg(windows)]
    {
        // Dangling target: succeeds with rc 0 and -v prints original operand
        let (r, out, e) = run_sc(&sc, &["-jv", "nowhere", "j_dangling"], "");
        assert_eq!(r, 0, "err={e}");
        assert!(out.contains("'j_dangling' -> 'nowhere'"), "out={out}");

        // Regular file target: succeeds with rc 0 (mklink /j parity)
        let (r, out, e) = run_sc(&sc, &["-jv", "a", "j_file"], "");
        assert_eq!(r, 0, "err={e}");
        assert!(out.contains("'j_file' -> 'a'"), "out={out}");

        // Cleanup junctions safely without touching target files
        let mut rm_io = MemIo::new("");
        let rm_args: Vec<OsString> = vec![
            OsString::from("-r"),
            OsString::from("j_dangling"),
            OsString::from("j_file"),
        ];
        let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
        assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
        assert!(sc.path("a").exists());
    }
}

#[test]
fn junction_mount_point_reparse_buffer_layout() {
    let subst: Vec<u16> = r"\??\C:\tmp\dir".encode_utf16().collect();
    let print: Vec<u16> = r"C:\tmp\dir".encode_utf16().collect();
    let buf = fs_win::mount_point_reparse_buffer(&subst, &print);
    let u32_at = |off: usize| u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
    let u16_at = |off: usize| u16::from_le_bytes(buf[off..off + 2].try_into().unwrap());
    assert_eq!(u32_at(0), 0xA000_0003);
    assert_eq!(u16_at(4) as usize, 8 + (subst.len() + print.len() + 2) * 2);
    assert_eq!(u16_at(6), 0);
    assert_eq!(u16_at(8), 0);
    assert_eq!(u16_at(10) as usize, subst.len() * 2);
    assert_eq!(u16_at(12) as usize, (subst.len() + 1) * 2);
    assert_eq!(u16_at(14) as usize, print.len() * 2);
}

#[cfg(windows)]
#[test]
fn junction_creates_directory_link_and_rm_r_preserves_target() {
    let sc = setup("ln-junction-live");
    std::fs::create_dir_all(sc.path("sub")).unwrap();
    std::fs::write(sc.path("sub/inside.txt"), b"keep-me").unwrap();

    let (r, out, e) = run_sc(&sc, &["-j", "-v", "sub", "jdir"], "");
    assert_eq!(r, 0, "err={e}");
    assert!(out.contains("'jdir' -> 'sub'"), "out={out}");
    assert_eq!(
        std::fs::read_to_string(sc.path("jdir/inside.txt")).unwrap(),
        "keep-me"
    );

    // Overwrite existing junction with -jf
    std::fs::create_dir_all(sc.path("sub2")).unwrap();
    std::fs::write(sc.path("sub2/other.txt"), b"second").unwrap();
    let (r, _, e) = run_sc(&sc, &["-jf", "sub2", "jdir"], "");
    assert_eq!(r, 0, "err={e}");
    assert_eq!(
        std::fs::read_to_string(sc.path("jdir/other.txt")).unwrap(),
        "second"
    );

    // rm -r on the junction must delete only the junction, leaving sub2 intact
    let mut rm_io = MemIo::new("");
    let rm_args: Vec<OsString> = vec![OsString::from("-r"), OsString::from("jdir")];
    let rm_rc = crate::rm::rm_cmd(&rm_args, &mut rm_io.split(), &sc.ctx()).unwrap();
    assert_eq!(rm_rc, 0, "rm -r stderr={}", rm_io.err());
    assert!(!sc.path("jdir").exists());
    assert_eq!(
        std::fs::read_to_string(sc.path("sub2/other.txt")).unwrap(),
        "second"
    );
}

#[test]
fn backup_existing_and_numbered_pick_next_version() {
    let sc = setup("ln-2136-backup");
    std::fs::write(sc.path("src"), b"new").unwrap();
    std::fs::write(sc.path("dst"), b"v0").unwrap();
    let (r, _, e) = run_sc(&sc, &["-f", "--backup=existing", "src", "dst"], "");
    assert_eq!(r, 0, "err={e}");
    assert_eq!(std::fs::read_to_string(sc.path("dst~")).unwrap(), "v0");

    std::fs::write(sc.path("dst.~1~"), b"b1").unwrap();
    std::fs::write(sc.path("dst.~2~"), b"b2").unwrap();
    std::fs::remove_file(sc.path("dst")).unwrap();
    std::fs::write(sc.path("dst"), b"v3").unwrap();
    let (r, _, e) = run_sc(&sc, &["-f", "--backup=existing", "src", "dst"], "");
    assert_eq!(r, 0, "err={e}");
    assert_eq!(std::fs::read_to_string(sc.path("dst.~1~")).unwrap(), "b1");
    assert_eq!(std::fs::read_to_string(sc.path("dst.~2~")).unwrap(), "b2");
    assert_eq!(std::fs::read_to_string(sc.path("dst.~3~")).unwrap(), "v3");

    std::fs::remove_file(sc.path("dst")).unwrap();
    std::fs::write(sc.path("dst"), b"v4").unwrap();
    let (r, _, e) = run_sc(&sc, &["-f", "--backup=numbered", "src", "dst"], "");
    assert_eq!(r, 0, "err={e}");
    assert_eq!(std::fs::read_to_string(sc.path("dst.~4~")).unwrap(), "v4");
}

#[test]
fn is_existing_dir_respects_no_dereference() {
    let sc = setup("ln-2138-noderef");
    std::fs::create_dir_all(sc.path("realdir")).unwrap();
    let target = sc.path("realdir");
    let link = sc.path("dirlink");
    #[cfg(unix)]
    let res = std::os::unix::fs::symlink(&target, &link);
    #[cfg(windows)]
    let res = std::os::windows::fs::symlink_dir(&target, &link);
    if res.is_err() {
        return;
    }
    let ctx = sc.ctx();
    assert!(is_existing_dir(&ctx, "dirlink", false));
    assert!(!is_existing_dir(&ctx, "dirlink", true));
}
