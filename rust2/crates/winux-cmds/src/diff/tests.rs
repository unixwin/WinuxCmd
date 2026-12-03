//! `diff` regression tests. Expected bytes are GNU diffutils 3.10 output
//! (pristine build, LC_ALL=C) for the same inputs; the WinuxCmd #2004
//! items are grouped by number.

use super::{diff_cmd, diff_with_meta};
use std::ffi::OsString;
use std::fs;
use winux_core::test_support::{MemIo, ScratchCtx};
use winux_core::StdioMeta;

fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, Vec<u8>, String) {
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    let mut io = MemIo::new(stdin);
    let rc = diff_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
    // The raw stdout bytes: diff output is not necessarily UTF-8.
    (rc, io.output.clone(), io.err())
}

fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
    let (rc, out, err) = run_in(sc, args, "");
    (rc, String::from_utf8_lossy(&out).into_owned(), err)
}

fn tabs_fixture(sc: &ScratchCtx) {
    fs::write(sc.path("t1"), b"a\tb\n\nc\n").unwrap();
    fs::write(sc.path("t2"), b"a\tB\n\nC\n").unwrap();
}

const TRY: &str = "diff: Try 'diff --help' for more information.\n";

#[test]
fn normal_unified_and_context_diff() {
    let sc = ScratchCtx::new("diff_formats");
    fs::write(sc.path("a.txt"), b"one\ntwo\nthree\n").unwrap();
    fs::write(sc.path("b.txt"), b"one\nTWO\nthree\n").unwrap();

    let (rc, out, err) = run(&sc, &["a.txt", "b.txt"]);
    assert_eq!(rc, 1, "err={err}");
    assert_eq!(out, "2c2\n< two\n---\n> TWO\n");

    let (rc, out, _) = run(&sc, &["-u", "--label", "A", "-L", "B", "a.txt", "b.txt"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "--- A\n+++ B\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n"
    );

    let (rc, out, _) = run(&sc, &["-c", "-L", "A", "-L", "B", "a.txt", "b.txt"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "*** A\n--- B\n***************\n*** 1,3 ****\n  one\n! two\n  three\n--- 1,3 ----\n  one\n! TWO\n  three\n"
    );
}

#[test]
fn unified_header_carries_timestamps() {
    let sc = ScratchCtx::new("diff_stamps");
    fs::write(sc.path("a"), b"x\n").unwrap();
    fs::write(sc.path("b"), b"y\n").unwrap();
    let (rc, out, _) = run(&sc, &["-u", "a", "b"]);
    assert_eq!(rc, 1);
    let first = out.lines().next().unwrap();
    // "--- a\t2026-12-03 17:55:03.571790024 +0800"
    assert!(first.starts_with("--- a\t"), "{first}");
    let stamp = &first["--- a\t".len()..];
    assert_eq!(
        stamp.len(),
        "2026-12-03 17:55:03.571790024 +0800".len(),
        "{stamp}"
    );
    assert_eq!(&stamp[4..5], "-");
    assert_eq!(&stamp[19..20], ".");
}

/// #2004.1 / #2004.2: invented options are unrecognized, like GNU.
#[test]
fn invented_options_are_rejected() {
    let sc = ScratchCtx::new("diff_invented");
    let (rc, out, err) = run(&sc, &["--diff-program=foo", "a", "b"]);
    assert_eq!(rc, 2);
    assert!(out.is_empty());
    assert_eq!(
        err,
        format!("diff: unrecognized option '--diff-program=foo'\n{TRY}")
    );
    let (rc, _, err) = run(&sc, &["--exclude-dir=sub", "a", "b"]);
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        format!("diff: unrecognized option '--exclude-dir=sub'\n{TRY}")
    );
}

/// #2004.3: a NUL in the first 4096 bytes makes a file binary.
#[test]
fn binary_detection() {
    let sc = ScratchCtx::new("diff_binary");
    fs::write(sc.path("bin1"), b"x\0y\n").unwrap();
    fs::write(sc.path("bin2"), b"x\0z\n").unwrap();
    let (rc, out, _) = run(&sc, &["bin1", "bin2"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "Binary files bin1 and bin2 differ\n")
    );
    let (rc, out, _) = run(&sc, &["-q", "bin1", "bin2"]);
    assert_eq!((rc, out.as_str()), (1, "Files bin1 and bin2 differ\n"));
    let (rc, out, _) = run(&sc, &["-s", "bin1", "bin1"]);
    assert_eq!(
        (rc, out.as_str()),
        (0, "Files bin1 and bin1 are identical\n")
    );
    let (rc, out, _) = run(&sc, &["-L", "X", "-L", "Y", "bin1", "bin2"]);
    assert_eq!((rc, out.as_str()), (1, "Binary files X and Y differ\n"));

    // -a forces a text diff; the bytes pass through unchanged.
    let (rc, out, _) = run_in(&sc, &["-a", "bin1", "bin2"], "");
    assert_eq!(rc, 1);
    assert_eq!(out, b"1c1\n< x\0y\n---\n> x\0z\n");

    // A NUL beyond the sniffed block is text.
    let mut big1 = vec![b'a'; 5000];
    big1.extend_from_slice(b"\0x\n");
    let mut big2 = vec![b'a'; 5000];
    big2.extend_from_slice(b"\0y\n");
    fs::write(sc.path("big1"), &big1).unwrap();
    fs::write(sc.path("big2"), &big2).unwrap();
    let (rc, out, _) = run_in(&sc, &["big1", "big2"], "");
    assert_eq!(rc, 1);
    assert!(out.starts_with(b"1c1\n< aaaa"));
    let (rc, out, _) = run(&sc, &["-q", "-i", "big1", "big2"]);
    assert_eq!((rc, out.as_str()), (1, "Files big1 and big2 differ\n"));

    // Non-UTF-8 text is compared and printed byte for byte.
    fs::write(sc.path("l1"), b"caf\xe9\n").unwrap();
    fs::write(sc.path("l2"), b"caf\xe8\n").unwrap();
    let (rc, out, _) = run_in(&sc, &["l1", "l2"], "");
    assert_eq!(rc, 1);
    assert_eq!(out, b"1c1\n< caf\xe9\n---\n> caf\xe8\n");
}

/// #2004.4: -t, -T and --suppress-blank-empty shape the output.
#[test]
fn tab_and_blank_output_options() {
    let sc = ScratchCtx::new("diff_tabs");
    tabs_fixture(&sc);
    let cases: [(&[&str], &str); 7] = [
        (&["-t"], "1c1\n< a       b\n---\n> a       B\n3c3\n< c\n---\n> C\n"),
        (&["-T"], "1c1\n<\ta\tb\n---\n>\ta\tB\n3c3\n<\tc\n---\n>\tC\n"),
        (
            &["-T", "-u", "--label", "A", "--label", "B"],
            "--- A\n+++ B\n@@ -1,3 +1,3 @@\n-\ta\tb\n+\ta\tB\n\t\n-\tc\n+\tC\n",
        ),
        (
            &["--suppress-blank-empty", "-u", "--label", "A", "--label", "B"],
            "--- A\n+++ B\n@@ -1,3 +1,3 @@\n-a\tb\n+a\tB\n\n-c\n+C\n",
        ),
        (
            &["--suppress-blank-empty", "-c", "--label", "A", "--label", "B"],
            "*** A\n--- B\n***************\n*** 1,3 ****\n! a\tb\n\n! c\n--- 1,3 ----\n! a\tB\n\n! C\n",
        ),
        (
            &["-t", "-c", "--label", "A", "--label", "B"],
            "*** A\n--- B\n***************\n*** 1,3 ****\n! a       b\n  \n! c\n--- 1,3 ----\n! a       B\n  \n! C\n",
        ),
        (
            &["--suppress-blank-empty", "-T"],
            "1c1\n<\ta\tb\n---\n>\ta\tB\n3c3\n<\tc\n---\n>\tC\n",
        ),
    ];
    for (opts, want) in cases {
        let mut args = opts.to_vec();
        args.extend_from_slice(&["t1", "t2"]);
        let (rc, out, err) = run(&sc, &args);
        assert_eq!(rc, 1, "{opts:?}: {err}");
        assert_eq!(out, want, "{opts:?}");
    }
}

/// #2004.4 / #2004.7: the algorithm knobs are real options with GNU's
/// validation.
#[test]
fn algorithm_options() {
    let sc = ScratchCtx::new("diff_algo");
    fs::write(sc.path("a"), b"1\n2\n3\n4\n5\n6\n7\n8\n9\n").unwrap();
    fs::write(sc.path("b"), b"1\n2\nX\n4\n5\n6\nY\n8\n9\n").unwrap();
    let want = "3c3\n< 3\n---\n> X\n7c7\n< 7\n---\n> Y\n";
    for opt in [
        "-d",
        "--minimal",
        "-H",
        "--speed-large-files",
        "--horizon-lines=5",
        "-h",
    ] {
        let (rc, out, err) = run(&sc, &[opt, "a", "b"]);
        assert_eq!(rc, 1, "{opt}: {err}");
        assert_eq!(out, want, "{opt}");
    }
    for bad in ["x", "-1"] {
        let (rc, _, err) = run(&sc, &[&format!("--horizon-lines={bad}"), "a", "b"]);
        assert_eq!(rc, 2);
        assert_eq!(err, format!("diff: invalid horizon length '{bad}'\n{TRY}"));
    }
}

fn one_char_per_line(sc: &ScratchCtx, name: &str, chars: &str) {
    let text: String = chars.chars().map(|c| format!("{c}\n")).collect();
    fs::write(sc.path(name), text).unwrap();
}

/// #2004.4: -d and --horizon-lines change GNU's edit script (inputs found
/// by searching the GNU 3.10 oracle for knob-sensitive pairs).
#[test]
fn minimal_and_horizon_change_the_script() {
    let sc = ScratchCtx::new("diff_knobs");
    one_char_per_line(&sc, "m1", "gbdfdgccccbbahbbeaaahd");
    one_char_per_line(&sc, "m2", "gbdfdccccczbbahzdaacd");
    let default = "6d5\n< g\n10a10,11\n> c\n> z\n15,17c16,17\n< b\n< b\n< e\n---\n> z\n> d\n\
                   20,21c20\n< a\n< h\n---\n> c\n";
    let minimal = "6d5\n< g\n10a10,11\n> c\n> z\n15,18c16,17\n< b\n< b\n< e\n< a\n---\n> z\n> d\n\
                   21c20\n< h\n---\n> c\n";
    assert_eq!(run(&sc, &["m1", "m2"]).1, default);
    assert_eq!(run(&sc, &["-d", "m1", "m2"]).1, minimal);
    assert_eq!(run(&sc, &["-H", "m1", "m2"]).1, default);

    one_char_per_line(&sc, "h1", "cebgbcgdfadbhdcegcaceacdffcgfaaahbgcafdb");
    one_char_per_line(&sc, "h2", "zcebghbcgadxhdcegcaeacdffcgfaaahbgcafgdbb");
    let head =
        "0a1\n> z\n4a6\n> h\n8,9d9\n< d\n< f\n12c12\n< b\n---\n> x\n20d19\n< c\n38a38\n> g\n";
    assert_eq!(run(&sc, &["h1", "h2"]).1, format!("{head}39a40\n> b\n"));
    assert_eq!(
        run(&sc, &["--horizon-lines=20", "h1", "h2"]).1,
        format!("{head}40a41\n> b\n")
    );
}

/// #2004.4: --no-dereference compares symbolic links as links.
#[test]
fn no_dereference_symlinks() {
    let sc = ScratchCtx::new("diff_symlinks");
    fs::write(sc.path("n2.txt"), b"x\n").unwrap();
    fs::write(sc.path("t1"), b"y\n").unwrap();
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file("n2.txt", sc.path("link1")).is_ok()
        && std::os::windows::fs::symlink_file("t1", sc.path("link2")).is_ok();
    #[cfg(not(windows))]
    let made = std::os::unix::fs::symlink("n2.txt", sc.path("link1")).is_ok()
        && std::os::unix::fs::symlink("t1", sc.path("link2")).is_ok();
    if !made {
        // No symlink privilege on this host (Developer Mode off).
        return;
    }
    let (rc, out, _) = run(&sc, &["--no-dereference", "link1", "n2.txt"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "File link1 is a symbolic link while file n2.txt is a regular file\n"
    );
    let (rc, out, _) = run(&sc, &["--no-dereference", "link1", "link2"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "Symbolic links link1 and link2 differ\n")
    );
    let (rc, out, _) = run(&sc, &["link1", "n2.txt"]);
    assert_eq!((rc, out.as_str()), (0, ""));
}

fn tree(sc: &ScratchCtx) {
    for d in ["A", "A/sub", "B", "B/sub"] {
        fs::create_dir_all(sc.path(d)).unwrap();
    }
    fs::write(sc.path("A/f"), b"a\n").unwrap();
    fs::write(sc.path("B/f"), b"b\n").unwrap();
    fs::write(sc.path("A/sub/s"), b"x\n").unwrap();
    fs::write(sc.path("B/sub/s"), b"y\n").unwrap();
    fs::write(sc.path("A/z.txt"), b"q\n").unwrap();
    fs::write(sc.path("B/z.txt"), b"q\n").unwrap();
    fs::write(sc.path("A/onlyA"), b"only\n").unwrap();
}

#[test]
fn directory_comparison_matches_gnu_order_and_headers() {
    let sc = ScratchCtx::new("diff_dirs");
    tree(&sc);
    let (rc, out, _) = run(&sc, &["-r", "A", "B"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "diff -r A/f B/f\n1c1\n< a\n---\n> b\nOnly in A: onlyA\ndiff -r A/sub/s B/sub/s\n1c1\n< x\n---\n> y\n"
    );
    let (rc, out, _) = run(&sc, &["A", "B"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "diff A/f B/f\n1c1\n< a\n---\n> b\nOnly in A: onlyA\nCommon subdirectories: A/sub and B/sub\n"
    );
    let (rc, out, _) = run(&sc, &["-r", "-q", "A", "B"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "Files A/f and B/f differ\nOnly in A: onlyA\nFiles A/sub/s and B/sub/s differ\n"
    );
    let (rc, out, _) = run(&sc, &["-r", "-S", "onlyA", "A", "B"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "Only in A: onlyA\ndiff -r -S onlyA A/sub/s B/sub/s\n1c1\n< x\n---\n> y\n"
    );
    let (rc, out, _) = run(&sc, &["-N", "-r", "A", "B"]);
    assert_eq!(rc, 1);
    assert!(
        out.contains("diff -N -r A/onlyA B/onlyA\n1d0\n< only\n"),
        "{out}"
    );
}

/// #2004.5: -x patterns are fnmatch patterns, bracket classes included.
#[test]
fn exclude_patterns_use_fnmatch() {
    let sc = ScratchCtx::new("diff_exclude");
    tree(&sc);
    let (rc, out, _) = run(&sc, &["-r", "-x", "[o]*", "A", "B"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "diff -r -x '[o]*' A/f B/f\n1c1\n< a\n---\n> b\ndiff -r -x '[o]*' A/sub/s B/sub/s\n1c1\n< x\n---\n> y\n"
    );
    let (rc, out, _) = run(&sc, &["-r", "-x", "s*", "A", "B"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "diff -r -x 's*' A/f B/f\n1c1\n< a\n---\n> b\nOnly in A: onlyA\n"
    );
    fs::write(sc.path("pats"), b"sub  \n\n[f]\n").unwrap();
    let (rc, out, _) = run(&sc, &["-r", "-X", "pats", "A", "B"]);
    assert_eq!((rc, out.as_str()), (1, "Only in A: onlyA\n"));
    let (rc, _, err) = run(&sc, &["-r", "-X", "nope", "A", "B"]);
    assert_eq!(rc, 2);
    assert_eq!(err, "diff: nope: No such file or directory\n");
}

/// #2004.4: --ignore-file-name-case pairs entries that differ in case.
#[test]
fn ignore_file_name_case() {
    let sc = ScratchCtx::new("diff_icase");
    fs::create_dir_all(sc.path("A")).unwrap();
    fs::create_dir_all(sc.path("B")).unwrap();
    fs::write(sc.path("A/File.txt"), b"same\n").unwrap();
    fs::write(sc.path("B/file.txt"), b"same\n").unwrap();
    let (rc, out, _) = run(&sc, &["A", "B"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "Only in A: File.txt\nOnly in B: file.txt\n")
    );
    let (rc, out, _) = run(&sc, &["--ignore-file-name-case", "A", "B"]);
    assert_eq!((rc, out.as_str()), (0, ""));
    // Case folding of a -x pattern is fixed when the option is parsed.
    let (rc, out, _) = run(&sc, &["--ignore-file-name-case", "-x", "FILE*", "A", "B"]);
    assert_eq!((rc, out.as_str()), (0, ""));
    let (rc, out, _) = run(&sc, &["-x", "FILE*", "A", "B"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "Only in A: File.txt\nOnly in B: file.txt\n")
    );
}

/// #2004.6: wording faces.
#[test]
fn diagnostics_wording() {
    let sc = ScratchCtx::new("diff_wording");
    tabs_fixture(&sc);
    let (rc, _, err) = run(&sc, &["--from-file=t1", "--to-file=t2"]);
    assert_eq!(
        (rc, err.as_str()),
        (2, "diff: --from-file and --to-file both specified\n")
    );
    let (rc, _, err) = run(&sc, &["-I", "[", "t1", "t2"]);
    assert_eq!(
        (rc, err.as_str()),
        (2, "diff: [: Invalid regular expression\n")
    );
    let (rc, _, err) = run(&sc, &["-I", "x\\(", "t1", "t2"]);
    assert_eq!((rc, err.as_str()), (2, "diff: x\\(: Unmatched ( or \\(\n"));
    let (rc, _, err) = run(&sc, &["-F", "[", "t1", "t2"]);
    assert_eq!(
        (rc, err.as_str()),
        (2, "diff: [: Invalid regular expression\n")
    );
    let (rc, _, err) = run(&sc, &[]);
    assert_eq!(rc, 2);
    assert_eq!(err, format!("diff: missing operand after 'diff'\n{TRY}"));
    let (rc, _, err) = run(&sc, &["-u"]);
    assert_eq!(err, format!("diff: missing operand after '-u'\n{TRY}"));
    assert_eq!(rc, 2);
    let (rc, _, err) = run(&sc, &["t1"]);
    assert_eq!(
        (rc, err),
        (2, format!("diff: missing operand after 't1'\n{TRY}"))
    );
    let (rc, _, err) = run(&sc, &["a", "b", "c"]);
    assert_eq!((rc, err), (2, format!("diff: extra operand 'c'\n{TRY}")));
    let (rc, out, err) = run(&sc, &["--from-file=t1"]);
    assert_eq!((rc, out.as_str(), err.as_str()), (0, "", ""));
    let (rc, _, err) = run(&sc, &["-e", "-u", "t1", "t2"]);
    assert_eq!(
        (rc, err),
        (2, format!("diff: conflicting output style options\n{TRY}"))
    );
    let (rc, _, err) = run(&sc, &["--ign", "t1", "t2"]);
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        format!(
            "diff: option '--ign' is ambiguous; possibilities: '--ignore-all-space' \
             '--ignore-blank-lines' '--ignore-case' '--ignore-file-name-case' \
             '--ignore-matching-lines' '--ignore-space-change' '--ignore-tab-expansion' \
             '--ignore-trailing-space'\n{TRY}"
        )
    );
    let (rc, _, err) = run(&sc, &["-L", "a", "-L", "b", "-L", "c", "t1", "t2"]);
    assert_eq!(
        (rc, err.as_str()),
        (2, "diff: too many file label options\n")
    );
    let (rc, _, err) = run(&sc, &["--from-file=t1", "--from-file=t2", "t1"]);
    assert_eq!(
        (rc, err),
        (
            2,
            format!("diff: conflicting --from-file option value 't2'\n{TRY}")
        )
    );
}

/// #2004.7: invalid numeric values are errors, per option.
#[test]
fn invalid_numeric_values() {
    let sc = ScratchCtx::new("diff_numbers");
    tabs_fixture(&sc);
    let cases: [(&[&str], String); 8] = [
        (
            &["--tabsize=x"],
            format!("diff: invalid tabsize 'x'\n{TRY}"),
        ),
        (
            &["--tabsize=0"],
            format!("diff: invalid tabsize '0'\n{TRY}"),
        ),
        (&["-W", "0"], format!("diff: invalid width '0'\n{TRY}")),
        (&["--width=-1"], format!("diff: invalid width '-1'\n{TRY}")),
        (&["-W", "1x"], format!("diff: invalid width '1x'\n{TRY}")),
        (
            &["-U", "-5"],
            format!("diff: invalid context length '-5'\n{TRY}"),
        ),
        (
            &["-W", "10", "-W", "12"],
            "diff: conflicting width options\n".to_string(),
        ),
        (
            &["--tabsize=4", "--tabsize=8"],
            "diff: conflicting tabsize options\n".to_string(),
        ),
    ];
    for (opts, want) in cases {
        let mut args = opts.to_vec();
        args.extend_from_slice(&["t1", "t2"]);
        let (rc, out, err) = run(&sc, &args);
        assert_eq!(rc, 2, "{opts:?}");
        assert!(out.is_empty(), "{opts:?}");
        assert_eq!(err, want, "{opts:?}");
    }
    // Repeating the same value is not a conflict; context clamps.
    let (rc, _, err) = run(&sc, &["-W", "40", "-W", "40", "--context=", "t1", "t2"]);
    assert_eq!(rc, 1, "{err}");
    let (rc, out, _) = run(
        &sc,
        &[
            "-U",
            "99999999999999999999999",
            "-L",
            "A",
            "-L",
            "B",
            "t1",
            "t2",
        ],
    );
    assert_eq!(rc, 1);
    assert!(out.contains("@@ -1,3 +1,3 @@"));
}

/// #2004.8: --palette is parsed when colors are on; a bad value warns
/// and diff continues without color.
#[test]
fn palette_handling() {
    let sc = ScratchCtx::new("diff_palette");
    tabs_fixture(&sc);
    let plain = "1c1\n< a\tb\n---\n> a\tB\n3c3\n< c\n---\n> C\n";
    let (rc, out, err) = run(&sc, &["--palette=xx", "t1", "t2"]);
    assert_eq!((rc, out.as_str(), err.as_str()), (1, plain, ""));
    let (rc, out, err) = run(&sc, &["--color=always", "--palette=xx", "t1", "t2"]);
    assert_eq!((rc, out.as_str()), (1, plain));
    assert_eq!(err, "diff: unparsable value for --palette\n");
    let (rc, out, err) = run(&sc, &["--color=always", "--palette=zz=1", "t1", "t2"]);
    assert_eq!((rc, out.as_str()), (1, plain));
    assert_eq!(
        err,
        "diff: unrecognized prefix: zz\ndiff: unparsable value for --palette\n"
    );
    let (rc, out, err) = run(
        &sc,
        &["--palette=ad=1;32:de=1;31", "--color=always", "t1", "t2"],
    );
    assert_eq!((rc, err.as_str()), (1, ""));
    assert_eq!(
        out,
        "\x1b[36m1c1\x1b[0m\n\x1b[1;31m< a\tb\x1b[0m\n---\n\x1b[1;32m> a\tB\x1b[0m\n\
         \x1b[36m3c3\x1b[0m\n\x1b[1;31m< c\x1b[0m\n---\n\x1b[1;32m> C\x1b[0m\n"
    );
    let (rc, out, _) = run(
        &sc,
        &["--color=always", "-u", "-L", "A", "-L", "B", "t1", "t2"],
    );
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "\x1b[1m--- A\x1b[0m\n\x1b[1m+++ B\x1b[0m\n\x1b[36m@@ -1,3 +1,3 @@\x1b[0m\n\
         \x1b[31m-a\tb\x1b[0m\n\x1b[32m+a\tB\x1b[0m\n \n\x1b[31m-c\x1b[0m\n\x1b[32m+C\x1b[0m\n"
    );
    // --color=auto follows the terminal fact the host injects.
    let owned: Vec<OsString> = ["--color", "t1", "t2"].iter().map(OsString::from).collect();
    let mut io = MemIo::new("");
    let rc = diff_with_meta(
        &owned,
        &mut io.split(),
        &sc.ctx(),
        &StdioMeta::with_tty([false, true, false]),
    )
    .unwrap();
    assert_eq!(rc, 1);
    assert!(io.out().starts_with("\x1b[36m1c1\x1b[0m\n"));
    let (rc, _, err) = run(&sc, &["--color=sometimes", "t1", "t2"]);
    assert_eq!(
        (rc, err),
        (2, format!("diff: invalid color 'sometimes'\n{TRY}"))
    );
}

#[test]
fn missing_newline_markers() {
    let sc = ScratchCtx::new("diff_nl");
    fs::write(sc.path("nn1"), b"a\nb").unwrap();
    fs::write(sc.path("nn2"), b"a\nc").unwrap();
    let (rc, out, _) = run(&sc, &["nn1", "nn2"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "2c2\n< b\n\\ No newline at end of file\n---\n> c\n\\ No newline at end of file\n"
    );
    let (rc, out, _) = run(&sc, &["-u", "-L", "A", "-L", "B", "nn1", "nn2"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "--- A\n+++ B\n@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+c\n\\ No newline at end of file\n"
    );
    let (rc, out, _) = run(&sc, &["-n", "nn1", "nn2"]);
    assert_eq!((rc, out.as_str()), (1, "d2 1\na2 1\nc"));
    let (rc, out, err) = run(&sc, &["-e", "nn1", "nn2"]);
    assert_eq!((rc, out.as_str()), (2, "2c\nc\n.\n"));
    assert_eq!(
        err,
        "diff: nn1: No newline at end of file\n\ndiff: nn2: No newline at end of file\n\n"
    );
    fs::write(sc.path("full"), b"a\nb\n").unwrap();
    let (rc, out, _) = run(&sc, &["nn1", "full"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "2c2\n< b\n\\ No newline at end of file\n---\n> b\n")
    );
}

#[test]
fn side_by_side_and_stdin() {
    let sc = ScratchCtx::new("diff_side");
    let (rc, out, _) = run_in(&sc, &["-y", "-", "-"], "p\nq\n");
    assert_eq!(rc, 0);
    assert_eq!(out, b"p\t\t\t\t\t\t\t\tp\nq\t\t\t\t\t\t\t\tq\n");
    let (rc, out, _) = run_in(&sc, &["-s", "-", "-"], "p\n");
    assert_eq!(
        (rc, out.as_slice()),
        (0, b"Files - and - are identical\n".as_slice())
    );
    tabs_fixture(&sc);
    let (rc, out, _) = run(&sc, &["-y", "-W", "30", "t1", "t2"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "a\tb     |\ta\tB\n\nc\t      |\tC\n")
    );
    fs::write(sc.path("nn1"), b"a\nb").unwrap();
    fs::write(sc.path("nn2"), b"a\nc").unwrap();
    let (rc, out, _) = run(&sc, &["-y", "nn1", "nn2"]);
    assert_eq!(rc, 1);
    assert_eq!(out, "a\t\t\t\t\t\t\t\ta\nb\t\t\t\t\t\t\t      |\tc");
    let (rc, out, _) = run(&sc, &["--sdiff-merge-assist", "-W", "30", "t1", "t2"]);
    assert_eq!(rc, 1);
    assert_eq!(out, "c1,1\na\tb     |\ta\tB\ni1,1\n\nc1,1\nc\t      |\tC\n");
}

#[test]
fn ifdef_and_formats() {
    let sc = ScratchCtx::new("diff_ifdef");
    tabs_fixture(&sc);
    let (rc, out, _) = run(&sc, &["-D", "X", "t1", "t2"]);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "#ifndef X\na\tb\n#else /* X */\na\tB\n#endif /* X */\n\n#ifndef X\nc\n#else /* X */\nC\n#endif /* X */\n"
    );
    let (rc, out, _) = run(&sc, &["--line-format=%L", "t1", "t2"]);
    assert_eq!((rc, out.as_str()), (1, "a\tb\na\tB\n\nc\nC\n"));
    let (rc, out, _) = run(
        &sc,
        &[
            "--changed-group-format=[%<|%>]",
            "--unchanged-group-format==%=",
            "t1",
            "t2",
        ],
    );
    assert_eq!((rc, out.as_str()), (1, "[a\tb\n|a\tB\n]=\n[c\n|C\n]"));
    let (rc, out, _) = run(
        &sc,
        &[
            "--old-line-format=-%l%c'\\012'",
            "--new-line-format=+%3dn:%L",
            "--unchanged-line-format= %L",
            "t1",
            "t2",
        ],
    );
    assert_eq!((rc, out.as_str()), (1, "-a\tb\n+  1:a\tB\n \n-c\n+  3:C\n"));
    let (rc, out, _) = run(
        &sc,
        &[
            "--changed-group-format=%dF-%dL %(N=1?one:many)\n",
            "t1",
            "t2",
        ],
    );
    assert_eq!((rc, out.as_str()), (1, "1-1 one\n\n3-3 one\n"));
}

#[test]
fn context_digits_and_function_lines() {
    let sc = ScratchCtx::new("diff_digits");
    tabs_fixture(&sc);
    let (rc, out, _) = run(&sc, &["-1", "-2", "-u", "-L", "A", "-L", "B", "t1", "t2"]);
    assert_eq!(rc, 1);
    assert!(out.starts_with("--- A\n+++ B\n@@ -1,3 +1,3 @@\n"), "{out}");
    let (rc, out, _) = run(&sc, &["--context", "-c", "-L", "A", "-L", "B", "t1", "t2"]);
    assert_eq!(rc, 1);
    assert!(out.starts_with("*** A\n--- B\n***************\n*** 1,3 ****\n"));

    fs::write(
        sc.path("f1"),
        b"int main()\n{\n  a;\n  b;\n  c;\n  d;\n  e;\n}\n",
    )
    .unwrap();
    fs::write(
        sc.path("f2"),
        b"int main()\n{\n  a;\n  b;\n  c;\n  d;\n  E;\n}\n",
    )
    .unwrap();
    let (rc, out, _) = run(&sc, &["-p", "-L", "A", "-L", "B", "f1", "f2"]);
    assert_eq!(rc, 1);
    assert!(
        out.contains("*************** int main()\n*** 4,8 ****\n"),
        "{out}"
    );
    let (rc, out, _) = run(&sc, &["-u", "-F", "^int", "-L", "A", "-L", "B", "f1", "f2"]);
    assert_eq!(rc, 1);
    assert!(out.contains("@@ -4,5 +4,5 @@ int main()\n"), "{out}");
}

#[test]
fn ignore_options_and_brief() {
    let sc = ScratchCtx::new("diff_ignore");
    fs::write(sc.path("a.txt"), b"hello   world\n").unwrap();
    fs::write(sc.path("b.txt"), b"HELLO world\n").unwrap();
    let (rc, out, _) = run(&sc, &["-i", "-w", "-s", "a.txt", "b.txt"]);
    assert_eq!(
        (rc, out.as_str()),
        (0, "Files a.txt and b.txt are identical\n")
    );
    let (rc, out, _) = run(&sc, &["-q", "a.txt", "b.txt"]);
    assert_eq!((rc, out.as_str()), (1, "Files a.txt and b.txt differ\n"));
    // -B only ignores empty lines unless white space is ignored too.
    fs::write(sc.path("c.txt"), b"x\n  \ny\n").unwrap();
    fs::write(sc.path("d.txt"), b"x\ny\n").unwrap();
    let (rc, _, _) = run(&sc, &["-B", "c.txt", "d.txt"]);
    assert_eq!(rc, 1);
    let (rc, _, _) = run(&sc, &["-B", "-Z", "c.txt", "d.txt"]);
    assert_eq!(rc, 0);
    fs::write(sc.path("e.txt"), b"keep\nskip-1\nend\n").unwrap();
    fs::write(sc.path("f.txt"), b"keep\nskip-2\nend\n").unwrap();
    let (rc, out, _) = run(&sc, &["-I", "^skip-", "e.txt", "f.txt"]);
    assert_eq!((rc, out.as_str()), (0, ""));
    // --strip-trailing-cr changes the text that is printed, too.
    fs::write(sc.path("crlf"), b"a\r\nb\r\n").unwrap();
    fs::write(sc.path("lf"), b"a\nc\n").unwrap();
    let (rc, out, _) = run(&sc, &["--strip-trailing-cr", "crlf", "lf"]);
    assert_eq!((rc, out.as_str()), (1, "2c2\n< b\n---\n> c\n"));
}

#[test]
fn directory_and_file_operands() {
    let sc = ScratchCtx::new("diff_dirfile");
    fs::create_dir_all(sc.path("d1")).unwrap();
    fs::write(sc.path("d1/f1"), b"inner\n").unwrap();
    fs::write(sc.path("f1"), b"hello\n").unwrap();
    let (rc, out, _) = run(&sc, &["d1", "f1"]);
    assert_eq!((rc, out.as_str()), (1, "1c1\n< inner\n---\n> hello\n"));
    let (rc, _, err) = run(&sc, &["d1", "nope"]);
    assert_eq!(
        (rc, err.as_str()),
        (2, "diff: nope: No such file or directory\n")
    );
    fs::write(sc.path("other"), b"x\n").unwrap();
    let (rc, _, err) = run(&sc, &["d1", "other"]);
    assert_eq!(
        (rc, err.as_str()),
        (2, "diff: d1/other: No such file or directory\n")
    );
    let (rc, _, err) = run_in(&sc, &["-", "d1"], "x\n");
    assert_eq!(
        (rc, err.as_str()),
        (2, "diff: cannot compare '-' to a directory\n")
    );
}

#[test]
fn help_and_version() {
    let sc = ScratchCtx::new("diff_help");
    let (rc, out, _) = run(&sc, &["--help", "--bogus"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("Usage: diff [OPTION]... FILES\nCompare FILES line by line.\n"));
    assert!(out.ends_with("General help using GNU software: <https://www.gnu.org/gethelp/>\n"));
    assert!(!out.contains("--diff-program") && !out.contains("--exclude-dir"));
    let (rc, out, _) = run(&sc, &["-v"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("diff (GNU diffutils) 3.10\n"));
    assert!(out.ends_with(
        "Written by Paul Eggert, Mike Haertel, David Hayes,\nRichard Stallman, and Len Tower.\n"
    ));
}
