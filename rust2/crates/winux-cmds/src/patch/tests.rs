use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let argv: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = patch_cmd(&argv, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn conditional_replacement_groups_adjacent_lines() {
    let sc = ScratchCtx::new("patch-conditional");
    fs::write(sc.path("src"), "a\nb\nc\n").unwrap();
    let diff = "--- src\n+++ src\n@@ -1,3 +1,3 @@\n-a\n-b\n+x\n+y\n c\n";
    let (rc, out, _) = run_in(&sc, &["--quoting-style=locale", "-D", "TEST", "src"], diff);
    assert_eq!(rc, 0);
    assert_eq!(out, "patching file 'src'\n");
    assert_eq!(
        fs::read(sc.path("src")).unwrap(),
        b"#ifndef TEST\na\nb\n#else\nx\ny\n#endif\nc\n"
    );
}

#[test]
fn invalid_options_and_quoting_styles_prefix_the_help_hint() {
    let sc = ScratchCtx::new("patch-hint");
    for arg in ["-q", "--bogus", "-Y", "--quoting-style=bogus"] {
        let (rc, out, err) = run_in(&sc, &[arg], "");
        assert_eq!(rc, 2, "{arg}");
        assert!(out.is_empty());
        assert!(
            err.ends_with("\npatch: Try 'patch --help' for more information.\n"),
            "{err}"
        );
    }
}

#[test]
fn sccs_discovery_respects_get_and_output_file() {
    let sc = ScratchCtx::new("patch-sccs");
    fs::create_dir(sc.path("SCCS")).unwrap();
    fs::write(sc.path("SCCS/s.v.c"), "").unwrap();
    let diff = "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n";
    for (args, expected) in [
        (&["--dry-run", "-g1", "v.c"][..], "get -e ./SCCS/s.v.c"),
        (
            &["--dry-run", "-g1", "-o", "out", "v.c"],
            "get ./SCCS/s.v.c",
        ),
    ] {
        let (rc, _, err) = run_in(&sc, args, diff);
        assert_eq!(rc, 2);
        assert!(err.contains(expected), "{err}");
    }
    let (_, _, err) = run_in(&sc, &["--dry-run", "-g1", "-g0", "v.c"], diff);
    assert!(!err.contains("invoke 'get"));
    assert!(!sc.path("v.c").exists());
    assert!(!sc.path("out").exists());
}

#[test]
fn vcs_dry_run_and_debug_options() {
    let sc = ScratchCtx::new("patch-vcs");
    fs::create_dir(sc.path("RCS")).unwrap();
    fs::write(sc.path("RCS/v.c,v"), "").unwrap();
    let diff = "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n";
    let (rc, _, err) = run_in(&sc, &["--dry-run", "-g1", "v.c"], diff);
    assert_eq!(rc, 2);
    assert!(err.contains("invoke 'co -l v.c'"), "{err}");
    assert!(!sc.path("v.c").exists());
    fs::write(sc.path("v.c"), "a\n").unwrap();
    let (rc, out, err) = run_in(&sc, &["-m", "-x3", "--dry-run", "v.c"], diff);
    assert_eq!(rc, 0);
    assert!(out.contains("Offset changing from 0 to 0"));
    assert_eq!(err, "0 * 1,1\n1 - |a\n2 = 1,1\n3 + |b\n4 ^\n");
    assert_eq!(run_in(&sc, &["--debug=bad"], diff).0, 2);
}

#[cfg(unix)]
#[test]
fn following_a_link_requires_opt_in() {
    let sc = ScratchCtx::new("patch-follow");
    fs::write(sc.path("orig"), "a\n").unwrap();
    std::os::unix::fs::symlink("orig", sc.path("sym")).unwrap();
    let diff = "--- sym\n+++ sym\n@@ -1 +1 @@\n-a\n+b\n";
    assert_eq!(run_in(&sc, &["sym"], diff).0, 1);
    assert_eq!(fs::read(sc.path("orig")).unwrap(), b"a\n");
    assert_eq!(run_in(&sc, &["--follow-symlinks", "sym"], diff).0, 0);
    assert_eq!(fs::read(sc.path("orig")).unwrap(), b"b\n");
}

#[test]
fn unified_patch_applies_and_creates_backup_on_offset() {
    let sc = ScratchCtx::new("patch-unified");
    std::fs::write(sc.path("a.txt"), "zero\none\ntwo\nthree\n").unwrap();
    let diff = "--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n";
    let (rc, out, err) = run_in(&sc, &["-p1"], diff);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(out.contains("patching file a.txt"));
    assert!(out.contains("succeeded at 2 (offset 1 line)"));
    assert_eq!(
        std::fs::read_to_string(sc.path("a.txt")).unwrap(),
        "zero\none\nTWO\nthree\n"
    );
    assert_eq!(
        std::fs::read_to_string(sc.path("a.txt.orig")).unwrap(),
        "zero\none\ntwo\nthree\n"
    );
}

#[test]
fn context_and_normal_diffs_work() {
    let sc = ScratchCtx::new("patch-ctx-norm");
    std::fs::write(sc.path("f.txt"), "alpha\nbeta\ngamma\n").unwrap();
    let ctx_diff = "*** f.txt\n--- f.txt\n***************\n*** 1,3 ****\n  alpha\n! beta\n  gamma\n--- 1,3 ----\n  alpha\n! BETA\n  gamma\n";
    let (rc, _, err) = run_in(&sc, &[], ctx_diff);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(
        std::fs::read_to_string(sc.path("f.txt")).unwrap(),
        "alpha\nBETA\ngamma\n"
    );

    let norm_diff = "2c2\n< BETA\n---\n> beta2\n";
    let (rc2, _, err2) = run_in(&sc, &["f.txt"], norm_diff);
    assert_eq!(rc2, 0, "stderr: {err2}");
    assert_eq!(
        std::fs::read_to_string(sc.path("f.txt")).unwrap(),
        "alpha\nbeta2\ngamma\n"
    );
}

#[test]
fn reverse_and_reject_handling() {
    let sc = ScratchCtx::new("patch-reject");
    std::fs::write(sc.path("r.txt"), "a\nb\nc\n").unwrap();
    let bad = "--- r.txt\n+++ r.txt\n@@ -1,3 +1,3 @@\n a\n-NOPE\n+x\n c\n";
    let (rc, out, _) = run_in(&sc, &[], bad);
    assert_eq!(rc, 1);
    assert!(out.contains("1 out of 1 hunk FAILED -- saving rejects to file r.txt.rej"));
    assert!(std::fs::read_to_string(sc.path("r.txt.rej"))
        .unwrap()
        .contains("-NOPE"));
}

#[test]
fn dangerous_header_name_ignored() {
    let sc = ScratchCtx::new("patch-danger");
    let diff = "--- /dev/null\n+++ ../escape.txt\n@@ -0,0 +1 @@\n+hi\n";
    let (rc, out, _) = run_in(&sc, &["-p0", "-f"], diff);
    assert_eq!(rc, 1);
    assert!(out.contains("Ignoring potentially dangerous file name ../escape.txt"));
}

// Multi-hunk splice regressions.  Expected content was captured from GNU
// patch 2.7.6 on the same inputs (see the wave3 report for the transcript).
// A `@@ -N,0 ...` header means "append after N" (GNU pch.c:1661-1663 bumps
// p_first for a null range), so every hunk after the first insertion used
// to splice one line low; the second case is the silent-corruption shape
// (wrong bytes, rc 0) and the third the index-out-of-bounds panic.

#[test]
fn two_insertion_hunks_append_after_their_header_line() {
    let sc = ScratchCtx::new("patch-insert-splice");
    let base: String = (1..=20).map(|i| format!("l{i}\n")).collect();
    std::fs::write(sc.path("f.txt"), &base).unwrap();
    let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -5,0 +6,1 @@\n+A\n@@ -12,0 +13,1 @@\n+B\n";
    let (rc, out, err) = run_in(&sc, &["-p1"], diff);
    assert_eq!(rc, 0, "stdout: {out} stderr: {err}");
    let want: String = (1..=20)
        .map(|i| {
            let mut line = format!("l{i}\n");
            if i == 5 {
                line.push_str("A\n");
            }
            if i == 12 {
                line.push_str("B\n");
            }
            line
        })
        .collect();
    assert_eq!(std::fs::read_to_string(sc.path("f.txt")).unwrap(), want);
}

#[test]
fn edit_hunk_then_insertion_hunk_keeps_its_line() {
    let sc = ScratchCtx::new("patch-insert-after-edit");
    let base: String = (1..=20).map(|i| format!("l{i}\n")).collect();
    std::fs::write(sc.path("f.txt"), &base).unwrap();
    let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -4,1 +4,1 @@\n-l4\n+L4\n@@ -12,0 +12,1 @@\n+B\n";
    let (rc, out, err) = run_in(&sc, &["-p1"], diff);
    assert_eq!(rc, 0, "stdout: {out} stderr: {err}");
    // GNU inserts after the *original* line 12, i.e. before l13.
    let want: String = (1..=20)
        .map(|i| {
            let mut line = if i == 4 {
                "L4\n".to_string()
            } else {
                format!("l{i}\n")
            };
            if i == 12 {
                line.push_str("B\n");
            }
            line
        })
        .collect();
    assert_eq!(std::fs::read_to_string(sc.path("f.txt")).unwrap(), want);
}

#[test]
fn insertion_past_eof_appends_without_panicking() {
    let sc = ScratchCtx::new("patch-insert-past-eof");
    std::fs::write(sc.path("f.txt"), "l1\nl2\nl3\n").unwrap();
    let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -100,0 +101,1 @@\n+X\n";
    let (rc, out, err) = run_in(&sc, &["-p1"], diff);
    assert_eq!(rc, 0, "stdout: {out} stderr: {err}");
    assert_eq!(
        std::fs::read_to_string(sc.path("f.txt")).unwrap(),
        "l1\nl2\nl3\nX\n"
    );
}

#[test]
fn misordered_hunk_fails_instead_of_rewriting_the_prefix() {
    let sc = ScratchCtx::new("patch-misordered");
    let base: String = (1..=12).map(|i| format!("l{i}\n")).collect();
    std::fs::write(sc.path("f.txt"), &base).unwrap();
    // Hunk 1 edits line 5; hunk 2 claims to insert after line 3, which is
    // already behind the frozen prefix.  GNU says "misordered hunks!" and
    // fails the hunk rather than silently splicing at copy_ptr.
    let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -5,1 +5,1 @@\n-l5\n+L5\n@@ -3,0 +6,1 @@\n+X\n";
    let (rc, out, _) = run_in(&sc, &["-p1", "-f"], diff);
    assert_eq!(rc, 1);
    assert!(out.contains("misordered hunks! output would be garbled"));
    assert!(out.contains("Hunk #2 FAILED at 4."));
    assert!(out.contains("1 out of 2 hunks FAILED"));
    let want: String = (1..=12)
        .map(|i| {
            if i == 5 {
                "L5\n".to_string()
            } else {
                format!("l{i}\n")
            }
        })
        .collect();
    assert_eq!(std::fs::read_to_string(sc.path("f.txt")).unwrap(), want);
    let rej = std::fs::read_to_string(sc.path("f.txt.rej")).unwrap();
    assert!(rej.contains("@@ -3,0 +6 @@"), "reject header: {rej}");
}

// ---- #1968 residuals --------------------------------------------------
// Expected values are GNU patch 2.7.6's bytes on the WSL oracle
// (`patch --version`: "GNU patch 2.7.6"), captured 2026-12-16.

const FX_DIFF: &str = "--- f\n+++ f\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";

fn fx(sc: &ScratchCtx) {
    std::fs::write(sc.path("f"), "a\nb\nc\n").unwrap();
    std::fs::write(sc.path("p.diff"), FX_DIFF).unwrap();
}

#[test]
fn short_g_and_m_are_the_long_forms() {
    // Oracle: `patch -g 1 -i p.diff` and `patch -m -i p.diff` both
    // answer "patching file f" with status 0, like --get=1 and --merge.
    let sc = ScratchCtx::new("patch-1968-short");
    fx(&sc);
    let (rc, out, err) = run_in(&sc, &["-g", "1", "-i", "p.diff"], "");
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(out, "patching file f\n");
    assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nB\nc\n");

    fx(&sc);
    let (rc, out, err) = run_in(&sc, &["-m", "-i", "p.diff"], "");
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(out, "patching file f\n");
    assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nB\nc\n");
}

#[test]
fn help_is_the_gnu_text() {
    // Oracle: `patch --help` is 2956 bytes and never lists a -q or a
    // -v/--verbose (the port's old text listed both).
    let sc = ScratchCtx::new("patch-1968-help");
    let (rc, out, err) = run_in(&sc, &["--help"], "");
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(out.len(), 2956);
    assert!(
        out.starts_with("Usage: patch [OPTION]... [ORIGFILE [PATCHFILE]]\n\nInput options:\n\n"),
        "{out}"
    );
    assert!(
        out.ends_with("Report bugs to <bug-patch@gnu.org>.\n"),
        "{out}"
    );
    for line in [
        "  -s  --quiet  --silent  Work silently unless an error occurs.\n",
        "  -g NUM  --get=NUM  Get files from RCS etc. if positive; ask if negative.\n",
        "  --merge  Merge using conflict markers instead of creating reject files.\n",
        "  -B PREFIX  --prefix=PREFIX  Prepend PREFIX to backup file names.\n",
        "  -Y PREFIX  --basename-prefix=PREFIX  Prepend PREFIX to backup file basenames.\n",
        "  -Z  --set-utc  Set times of patched files, assuming diff uses UTC (GMT).\n",
        "  -v  --version  Output version info.\n",
    ] {
        assert!(out.contains(line), "missing {line:?} in {out}");
    }
    assert!(!out.contains("  -q, --quiet"), "{out}");
    assert!(!out.contains("-v, --verbose"), "{out}");
}

#[test]
fn debug_and_get_values_must_be_numbers() {
    // Oracle: `-x -i p.diff` -> "patch: **** debugging option -i is not
    // a number", status 2, and nothing else; `--get -i p.diff` the same
    // shape with "get option value". No `Try` line follows either.
    let sc = ScratchCtx::new("patch-1968-num");
    fx(&sc);
    let (rc, out, err) = run_in(&sc, &["-x", "-i", "p.diff"], "");
    assert_eq!(rc, 2);
    assert_eq!(out, "");
    assert_eq!(err, "patch: **** debugging option -i is not a number\n");

    let (rc, out, err) = run_in(&sc, &["--get", "-i", "p.diff"], "");
    assert_eq!(rc, 2);
    assert_eq!(out, "");
    assert_eq!(err, "patch: **** get option value -i is not a number\n");
    assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nb\nc\n");
}

#[test]
fn option_errors_precede_later_help_version_and_replacements() {
    let sc = ScratchCtx::new("patch-1968-order");
    fx(&sc);
    for (bad, good, error) in [
        (
            "-gbad",
            "-g0",
            "patch: **** get option value bad is not a number\n",
        ),
        (
            "-xbad",
            "-x0",
            "patch: **** debugging option bad is not a number\n",
        ),
        (
            "--quoting-style=bad",
            "--quoting-style=shell",
            concat!(
                "patch: invalid argument 'bad' for 'quoting style'\n",
                "patch: Try 'patch --help' for more information.\n"
            ),
        ),
    ] {
        for next in ["--help", "--version", "--unknown", good] {
            let args = [bad, next, "-i", "p.diff"];
            assert_eq!(
                run_in(&sc, &args, ""),
                (2, String::new(), error.to_string()),
                "{args:?}"
            );
            assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"a\nb\nc\n");
        }
        for first in ["--help", "--version"] {
            assert_eq!(run_in(&sc, &[first, bad], ""), run_in(&sc, &[first], ""));
        }
    }
}

#[test]
fn first_bad_value_wins_across_option_kinds() {
    let sc = ScratchCtx::new("patch-1968-mixed");
    let cases = [
        (
            "-pbad",
            "-p0",
            "patch: **** strip count bad is not a number\n",
        ),
        ("-F-1", "-F0", "patch: **** fuzz factor -1 is negative\n"),
        (
            "--get=bogus",
            "-g0",
            "patch: **** get option value bogus is not a number\n",
        ),
        (
            "-xbad",
            "-x0",
            "patch: **** debugging option bad is not a number\n",
        ),
        (
            "--reject-format=bad",
            "--reject-format=context",
            "patch: Try 'patch --help' for more information.\n",
        ),
        ("--prefix=", "-Bbak", "patch: **** backup prefix is empty\n"),
        (
            "--basename-prefix=",
            "-Ybak",
            "patch: **** backup basename prefix is empty\n",
        ),
    ];
    for (first, replacement, message) in cases {
        let later =
            cases
                .iter()
                .map(|case| case.0)
                .chain([replacement, "--help", "--quoting-style=bad"]);
        for second in later {
            let args = ["--dry-run", first, second];
            assert_eq!(
                run_in(&sc, &args, ""),
                (2, String::new(), message.to_owned()),
                "{args:?}"
            );
        }
    }
}

#[test]
fn signed_option_values_use_gnu_int_bounds_and_quoting() {
    let sc = ScratchCtx::new("patch-1968-int");
    for (opt, label) in [
        ("--get", "get option value"),
        ("--debug", "debugging option"),
    ] {
        for (value, diagnostic) in [
            ("bad word", "'bad word' is not a number"),
            ("a'b", "\"a'b\" is not a number"),
            ("a=b", "'a=b' is not a number"),
            ("b#", "b# is not a number"),
            ("中", "中 is not a number"),
            ("", "'' is not a number"),
            ("2147483648", "2147483648 is too large"),
            ("-2147483649", "-2147483649 is too large"),
            ("2147483648x", "2147483648x is too large"),
        ] {
            let args = [opt, value, "--dry-run"];
            assert_eq!(
                run_in(&sc, &args, ""),
                (
                    2,
                    String::new(),
                    format!("patch: **** {label} {diagnostic}\n")
                ),
                "{args:?}"
            );
        }
        for valid in ["-2147483648", "-1", "+1", "2147483647"] {
            let args = [opt, valid, "--help"];
            assert_eq!(
                run_in(&sc, &args, ""),
                run_in(&sc, &["--help"], ""),
                "{args:?}"
            );
        }
    }
}

#[test]
fn quoting_style_is_an_argmatch_word() {
    // Oracle (gnulib argmatch): an empty word is ambiguous, an unknown
    // one invalid, an unambiguous abbreviation is the word.
    let sc = ScratchCtx::new("patch-1968-quote");
    fx(&sc);
    let (rc, out, err) = run_in(&sc, &["--quoting-style=", "-i", "p.diff"], "");
    assert_eq!(rc, 2);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "patch: ambiguous argument '' for 'quoting style'\npatch: Try 'patch --help' for more information.\n"
    );

    let (rc, out, err) = run_in(&sc, &["--quoting-style=she", "-i", "p.diff"], "");
    assert_eq!(rc, 2);
    assert_eq!(out, "");
    assert!(
        err.starts_with("patch: ambiguous argument 'she' for 'quoting style'\n"),
        "{err}"
    );

    let (rc, _out, err) = run_in(&sc, &["--quoting-style=bogus", "-i", "p.diff"], "");
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        "patch: invalid argument 'bogus' for 'quoting style'\npatch: Try 'patch --help' for more information.\n"
    );

    let (rc, out, err) = run_in(&sc, &["--quoting-style=shell-a", "-i", "p.diff"], "");
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(out, "patching file 'f'\n");

    fx(&sc);
    let (rc, out, err) = run_in(&sc, &["--quoting-style=clo", "-i", "p.diff"], "");
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(out, "patching file \"f\"\n");
}

#[test]
fn repeated_quoting_style_checks_every_word_before_writing() {
    let sc = ScratchCtx::new("patch-1968-repeat");
    fx(&sc);
    for (first, message) in [
        ("--quoting-style=bogus", "invalid argument 'bogus'"),
        ("--quoting-style=she", "ambiguous argument 'she'"),
    ] {
        let args = [first, "--quoting-style=shell", "-i", "p.diff"];
        let (rc, out, err) = run_in(&sc, &args, "");
        assert_eq!(rc, 2);
        assert!(out.is_empty());
        assert!(err.starts_with(&format!("patch: {message} for 'quoting style'")));
        assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"a\nb\nc\n");
    }
    let args = [
        "--quoting-style=literal",
        "--quoting-style=shell-a",
        "-i",
        "p.diff",
    ];
    let (rc, out, err) = run_in(&sc, &args, "");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out, "patching file 'f'\n");
}

#[test]
fn master_lookup_in_a_subdirectory_uses_forward_slashes() {
    for (master, expected) in [
        ("sub/RCS/v.c,v", "co -l sub/v.c"),
        ("sub/SCCS/s.v.c", "get -e sub/SCCS/s.v.c"),
    ] {
        let hint = version_controlled_command("sub/v.c", true, |path| path == master);
        assert_eq!(hint.as_deref(), Some(expected));
    }
}

#[cfg(unix)]
#[test]
fn master_lookup_preserves_literal_backslashes() {
    let name = r"weird\name";
    for master in [r"RCS/weird\name", r"RCS/weird\name,v", r"SCCS/s.weird\name"] {
        assert!(
            version_controlled_command(name, true, |path| path == master).is_some(),
            "missed {master}"
        );
    }
    assert!(version_controlled_command(name, true, |path| path == "RCS/weird/name").is_none());
}

#[test]
fn get_dry_run_checks_header_masters_before_batch_skip() {
    let diff = "--- old\n+++ new\n@@ -1 +1 @@\n-a\n+b\n";
    let sc = ScratchCtx::new("patch-1968-header");
    std::fs::write(sc.path("new,v"), "").unwrap();
    let args = ["--dry-run", "--get=1", "--batch"];
    let (rc, out, err) = run_in(&sc, &args, diff);
    assert_eq!(rc, 2);
    assert!(out.is_empty());
    assert_eq!(err, "patch: **** can't do dry run on nonexistent version-controlled file new; invoke 'co -l new' and try again\n");
    assert!(!sc.path("new").exists());

    let (rc, _, err) = run_in(&sc, &["--dry-run", "--get=0", "--batch"], diff);
    assert_eq!(rc, 1);
    assert!(err.is_empty());
    std::fs::write(sc.path("old"), "a\n").unwrap();
    let (rc, out, err) = run_in(&sc, &args, diff);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out, "checking file old\n");
    assert_eq!(std::fs::read(sc.path("old")).unwrap(), b"a\n");
}

#[test]
fn get_dry_run_quotes_the_hint_independently_of_the_file_style() {
    let diff = "--- v c\t2020-01-01\n+++ v c\t2020-01-02\n@@ -1 +1 @@\n-a\n+b\n";
    for (master, hint) in [
        ("RCS/v c,v", "co -l 'v c'"),
        ("SCCS/s.v c", "get -e './SCCS/s.v c'"),
    ] {
        let sc = ScratchCtx::new("patch-1968-spaces");
        let path = sc.path(master);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
        for (style, file) in [("shell", "'v c'"), ("literal", "v c"), ("c", "\"v c\"")] {
            let opt = format!("--quoting-style={style}");
            let mut args = vec!["--dry-run", "--get=1", "--batch", opt.as_str()];
            for explicit in [false, true] {
                if explicit {
                    args.push("v c");
                }
                let (rc, out, err) = run_in(&sc, &args, diff);
                assert_eq!(rc, 2);
                assert!(out.is_empty());
                assert_eq!(err, format!("patch: **** can't do dry run on nonexistent version-controlled file {file}; invoke '{hint}' and try again\n"));
                assert!(!sc.path("v c").exists());
            }
        }
    }
}

#[test]
fn get_dry_run_stops_on_a_version_controlled_file() {
    // Oracle (`patch --get=1 --dry-run v.c v.diff` on a missing v.c):
    //   RCS/v.c,v or v.c,v -> "patch: **** can't do dry run on
    //     nonexistent version-controlled file v.c; invoke 'co -l v.c'
    //     and try again", status 2, nothing on stdout
    //   SCCS/s.v.c -> the same with "invoke 'get -e ./SCCS/s.v.c'"
    // (Without a master the oracle dry-runs the hunk, status 1; the
    // port's answer there is a separate, older divergence.)
    let diff = "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n";
    for (masters, invoke) in [
        (vec!["RCS/v.c,v"], "co -l v.c"),
        (vec!["v.c,v"], "co -l v.c"),
        (vec!["SCCS/s.v.c"], "get -e ./SCCS/s.v.c"),
    ] {
        let sc = ScratchCtx::new("patch-1968-get");
        std::fs::write(sc.path("v.diff"), diff).unwrap();
        for master in &masters {
            let path = sc.path(master);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let (rc, out, err) = run_in(&sc, &["--get=1", "--dry-run", "v.c", "v.diff"], "");
        assert_eq!(rc, 2, "masters {masters:?}: err={err}");
        assert_eq!(out, "", "masters {masters:?}");
        assert_eq!(
            err,
            format!(
                "patch: **** can't do dry run on nonexistent version-controlled file v.c; invoke '{invoke}' and try again\n"
            ),
            "masters {masters:?}"
        );
        assert!(!sc.path("v.c").exists(), "masters {masters:?}");
    }
}

#[test]
fn usage_errors_carry_the_program_name() {
    // Oracle: GNU patch prefixes its hint, unlike coreutils:
    // `patch -q -i p.diff` and `patch --reject-format=bogus -i p.diff`.
    let sc = ScratchCtx::new("patch-1968-usage");
    fx(&sc);
    let (rc, out, err) = run_in(&sc, &["-q", "-i", "p.diff"], "");
    assert_eq!(rc, 2);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "patch: invalid option -- 'q'\npatch: Try 'patch --help' for more information.\n"
    );

    let (rc, out, err) = run_in(&sc, &["--reject-format=bogus", "-i", "p.diff"], "");
    assert_eq!(rc, 2);
    assert_eq!(out, "");
    assert_eq!(err, "patch: Try 'patch --help' for more information.\n");
    assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nb\nc\n");
}

/// The strings #1968 added or changed are reached through their catalog
/// keys: an injected entry replaces the English text, while the bindings
/// still carry the values. Without a catalog every line is GNU's byte
/// for byte (the pins above).
#[test]
fn catalog_entries_reach_the_keyed_strings() {
    use winux_core::host::MapHost;
    use winux_core::{Ctx, MapEnv};

    let sc = ScratchCtx::new("patch-1968-i18n");
    fx(&sc);
    std::fs::create_dir_all(sc.path("RCS")).unwrap();
    std::fs::write(sc.path("RCS/v.c,v"), "").unwrap();
    std::fs::write(sc.path("v.diff"), "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n").unwrap();
    let mut host = MapHost::default();
    for (key, text) in [
        ("command.patch.usage", "USAGE-ZH"),
        (
            "command.patch.error.debug_option_not_number",
            "[dbg {value}]",
        ),
        ("command.patch.error.get_option_not_number", "[get {value}]"),
        (
            "command.patch.error.invalid_quoting_style",
            "[invalid {value}]",
        ),
        (
            "command.patch.error.ambiguous_quoting_style",
            "[ambiguous {value}]",
        ),
        (
            "command.patch.error.get_dry_run_version_controlled",
            "[dry {file} -> {invoke}]",
        ),
        ("common.try_help", "[try {prog}]"),
    ] {
        host.messages.insert(key.to_string(), text.to_string());
    }
    let env = MapEnv::new();
    let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);
    let run = |args: &[&str]| {
        let mut io = MemIo::new("");
        let argv: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = patch_cmd(&argv, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    };
    let hint = "patch: [try patch]\n";

    assert_eq!(run(&["--help"]), (0, "USAGE-ZH".to_string(), String::new()));
    assert_eq!(
        run(&["-x", "-i", "p.diff"]),
        (2, String::new(), "[dbg -i]\n".to_string())
    );
    assert_eq!(
        run(&["--get", "-i", "p.diff"]),
        (2, String::new(), "[get -i]\n".to_string())
    );
    assert_eq!(
        run(&["--quoting-style=bogus", "-i", "p.diff"]),
        (2, String::new(), format!("patch: [invalid bogus]\n{hint}"))
    );
    assert_eq!(
        run(&["--quoting-style=she", "-i", "p.diff"]),
        (2, String::new(), format!("patch: [ambiguous she]\n{hint}"))
    );
    assert_eq!(
        run(&["--reject-format=bogus", "-i", "p.diff"]),
        (2, String::new(), hint.to_string())
    );
    assert_eq!(
        run(&["--get=1", "--dry-run", "v.c", "v.diff"]),
        (2, String::new(), "[dry v.c -> co -l v.c]\n".to_string())
    );
}
