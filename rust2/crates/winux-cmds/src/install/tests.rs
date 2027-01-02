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
