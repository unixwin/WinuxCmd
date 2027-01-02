use std::ffi::OsString;
use winux_core::test_support::{MemIo, ScratchCtx};

struct Run {
    rc: u32,
    out: String,
    err: String,
    dir: std::path::PathBuf,
    // keeps the scratch dir alive so files can be inspected after run()
    _sc: ScratchCtx,
}

fn run(setup: &[(&str, &str)], args: &[&str]) -> Run {
    let sc = ScratchCtx::new("csplit");
    for (name, content) in setup {
        std::fs::write(sc.path(name), content).unwrap();
    }
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let rc = super::csplit_cmd(&owned, &mut io.split(), &ctx).unwrap();
    Run {
        rc,
        out: io.out(),
        err: io.err(),
        dir: sc.dir.clone(),
        _sc: sc,
    }
}

fn file(dir: &std::path::Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_default()
}

const F_TXT: &str = "a\nb\n--\nc\nd\n--\ne\n";
const G_TXT: &str = "Header\nl1\nl2\nFooter\nl3\nHeader\nl4\n";

#[test]
fn regex_and_line_splits() {
    // GNU probed: sizes 4 12; xx00 "a\nb\n", xx01 "--\nc\nd\n--\ne\n"
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "/--/"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "4\n12\n");
    assert_eq!(file(&r.dir, "xx00"), "a\nb\n");
    assert_eq!(file(&r.dir, "xx01"), "--\nc\nd\n--\ne\n");

    // GNU probed: sizes 2 5 9
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "2", "4"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "2\n5\n9\n");
    assert_eq!(file(&r.dir, "xx02"), "c\nd\n--\ne\n");
}

#[test]
fn bre_dialect_plus_and_question_are_literal_escaped_are_operators() {
    // #187: csplit passes POSIX BRE, where `+`/`?` are LITERALS and the
    // operators are `\+`/`\?` — the opposite of the gnulib/tac dialect
    // `crate::bre` speaks. Input a\nxxx\nb\n (8 bytes), GNU 9.4 probed
    // with NO offset:
    //   /x+/   -> no literal "x+" -> match not found (rc 1, prints 8)
    //   /x\+/  -> quantifier, matches "xxx" -> splits [a][xxx b] = 2 6
    //   /x?/   -> no literal "x?" -> match not found (rc 1, prints 8)
    //   /x\?/  -> quantifier, empty match on line 1 -> 0 8
    //   /x*/   -> quantifier, empty match on line 1 -> 0 8
    let data = [("b1.txt", "a\nxxx\nb\n")];

    let r = run(&data, &["b1.txt", "/x+/"]);
    assert_eq!(r.rc, 1, "bare + must be a literal (no literal x+ present)");
    assert!(r.err.contains("'/x+/': match not found"));
    assert_eq!(r.out, "8\n");

    let r = run(&data, &["b1.txt", "/x\\+/"]);
    assert_eq!(r.rc, 0, "\\+ must be the one-or-more operator");
    assert_eq!(r.out, "2\n6\n");
    assert_eq!(file(&r.dir, "xx00"), "a\n");
    assert_eq!(file(&r.dir, "xx01"), "xxx\nb\n");

    let r = run(&data, &["b1.txt", "/x?/"]);
    assert_eq!(r.rc, 1, "bare ? must be a literal");
    assert!(r.err.contains("'/x?/': match not found"));

    // \? is optional: /x\?/ is an empty match on line 1 -> sizes 0 8.
    let r = run(&data, &["b1.txt", "/x\\?/"]);
    assert_eq!(r.rc, 0, "\\? must be the optional operator");
    assert_eq!(r.out, "0\n8\n");

    // A character class is copied verbatim, so a bare `+` after it is
    // still a literal (no "x+" after one x on any line -> no match).
    let r = run(&data, &["b1.txt", "/[x]+/"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "8\n");

    // Anchored escaped-plus matches the run and splits before it.
    let r = run(&data, &["b1.txt", "/^x\\+/"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "2\n6\n");

    // `*` stays the quantifier in both dialects (empty match on line 1).
    let r = run(&data, &["b1.txt", "/x*/"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "0\n8\n");

    // A literal "x+": /x\+x/ means one-or-more x then x, matching "xxx";
    // /x+x/ is a literal "x+x" and only matches on that line.
    let lit = [("b2.txt", "a\nxxx\nx+x\nb\n")];
    let r = run(&lit, &["b2.txt", "/x\\+x/"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "2\n10\n");
    let r = run(&lit, &["b2.txt", "/x+x/"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "6\n6\n");

    // The `%…%` skip delimiter is interchangeable with `/…/` for the
    // dialect; the gate uses it for the escaped-operator rows because a
    // lone `\` inside a `/…/` operand is rewritten by the MSYS transport.
    // Skip patterns emit only the final remainder, so `%x\+%` prints just
    // the trailing segment (GNU 9.4: 6), not a leading size.
    let r = run(&data, &["b1.txt", "%x\\+%"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "6\n");
    let r = run(&data, &["b1.txt", "%x+%"]);
    assert_eq!(r.rc, 1, "%x+% still means a literal x+ -> no match");
}

#[test]
fn skip_percent_and_repeat_star() {
    // %Header% skips to the first Header without an output file.
    let r = run(&[("g.txt", G_TXT)], &["g.txt", "%Header%"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "33\n");
    assert_eq!(file(&r.dir, "xx00"), G_TXT);

    // /Header/ {*}: GNU probed sizes 0 23 10
    let r = run(&[("g.txt", G_TXT)], &["g.txt", "/Header/", "{*}"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "0\n23\n10\n");
    assert_eq!(file(&r.dir, "xx01"), "Header\nl1\nl2\nFooter\nl3\n");
    assert_eq!(file(&r.dir, "xx02"), "Header\nl4\n");

    // /--/ {1} repeats the previous pattern once more: GNU sizes 4 7 5
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "/--/", "{1}"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "4\n7\n5\n");
    assert_eq!(file(&r.dir, "xx02"), "--\ne\n");
}

#[test]
fn suppress_and_elide() {
    let r = run(
        &[("g.txt", G_TXT)],
        &["--suppress-matched", "g.txt", "/Header/"],
    );
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "0\n26\n");
    assert_eq!(file(&r.dir, "xx01"), "l1\nl2\nFooter\nl3\nHeader\nl4\n");

    // -z: the empty first file is elided entirely (GNU probed 33, rc 1
    // path is separate); plain no-match leaves empty xx00 without -z.
    let r = run(&[("g.txt", G_TXT)], &["g.txt", "/Header/"]);
    assert_eq!(r.out, "0\n33\n");
    assert_eq!(file(&r.dir, "xx00"), "");
}

#[test]
fn prefix_digits_suffix_format() {
    let r = run(
        &[("f.txt", F_TXT)],
        &["-f", "ch", "-n", "3", "-s", "f.txt", "/--/"],
    );
    assert_eq!(r.rc, 0);
    assert!(r.out.is_empty());
    assert!(r.dir.join("ch000").exists());
    assert!(r.dir.join("ch001").exists());

    // -b %03o renders width-3 zero-padded octal (GNU probed:
    // xx000/xx001)
    let r = run(&[("f.txt", F_TXT)], &["-b", "%03o", "-s", "f.txt", "/--/"]);
    assert_eq!(r.rc, 0);
    assert!(r.dir.join("xx000").exists());
    assert!(r.dir.join("xx001").exists());

    // %04d and %02x render their conversions
    let r = run(&[("f.txt", F_TXT)], &["-b", "%04d", "-s", "f.txt", "/--/"]);
    assert_eq!(r.rc, 0);
    assert!(r.dir.join("xx0000").exists());
    let r = run(&[("f.txt", F_TXT)], &["-b", "%02x", "-s", "f.txt", "/--/"]);
    assert_eq!(r.rc, 0);
    assert!(r.dir.join("xx00").exists());
    assert!(r.dir.join("xx01").exists());

    // invalid conversions die at option-parse time with the GNU
    // wording, before any file is created (no size lines on stdout)
    let r = run(&[("f.txt", F_TXT)], &["-b", "%#d", "-s", "f.txt", "/--/"]);
    assert_eq!(r.rc, 1);
    assert!(r.out.is_empty());
    assert!(r
        .err
        .contains("invalid flags in conversion specification: %#d"));
    let r = run(&[("f.txt", F_TXT)], &["-b", "%'o", "-s", "f.txt", "/--/"]);
    assert_eq!(r.rc, 1);
    assert!(r
        .err
        .contains("invalid flags in conversion specification: %'o"));
    let r = run(&[("f.txt", F_TXT)], &["-b", "zz", "-s", "f.txt", "/--/"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid suffix format"));
}

#[test]
fn offsets() {
    // /l1/ /Header/+1: GNU probed sizes 7 23 3
    let r = run(&[("g.txt", G_TXT)], &["g.txt", "/l1/", "/Header/+1"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "7\n23\n3\n");
    assert_eq!(file(&r.dir, "xx00"), "Header\n");
    assert_eq!(file(&r.dir, "xx01"), "l1\nl2\nFooter\nl3\nHeader\n");

    // negative offset: GNU probed sizes 7 13 13
    let r = run(&[("g.txt", G_TXT)], &["g.txt", "/l1/", "/Header/-1"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "7\n13\n13\n");
    assert_eq!(file(&r.dir, "xx01"), "l1\nl2\nFooter\n");
    assert_eq!(file(&r.dir, "xx02"), "l3\nHeader\nl4\n");
}

#[test]
fn error_paths() {
    // match not found: in-progress file flushed (size 16 = whole file),
    // then deleted without -k. GNU probed: stdout "16", rc 1.
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "/zzz/"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "16\n");
    assert!(!r.dir.join("xx00").exists());

    // -k keeps the flushed file
    let r = run(&[("f.txt", F_TXT)], &["-k", "f.txt", "/zzz/"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "16\n");
    assert_eq!(file(&r.dir, "xx00"), F_TXT);

    // line number out of range: same flush (GNU probed 16, rc 1)
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "99"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "16\n");
    assert!(r.err.contains("line number out of range"));

    // match-not-found flushes everything scanned (GNU streams; the C++
    // audit pinned flush-all on this path): sizes 7 then 26 (= 33 - 7).
    let r = run(&[("g.txt", G_TXT)], &["g.txt", "/l1/", "/zzz/-3"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "7\n26\n");

    // An out-of-range NEGATIVE offset (boundary crossing below the
    // split start) buffers instead: the in-progress file is EMPTY.
    let r = run(&[("g.txt", G_TXT)], &["g.txt", "/l1/", "/Header/-99"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "7\n0\n");
    assert!(r.err.contains("line number out of range"));

    // no such file: GNU wording, rc 1, nothing on stdout
    let r = run(&[], &["nosuch.txt", "1"]);
    assert_eq!(r.rc, 1);
    assert!(r.out.is_empty());
    assert!(r.err.contains("cannot open 'nosuch.txt' for reading"));
}

#[test]
fn pattern_parse_errors() {
    let cases: [(&[&str], &str); 8] = [
        (&["f.txt", "0"], "0: line number must be greater than zero"),
        (&["f.txt", ""], "invalid pattern"),
        (&["f.txt", "/[a/"], "invalid regular expression"),
        (&["f.txt", "/--/", "{1"], "'}' is required in repeat count"),
        (&["f.txt", "/a"], "missing pattern delimiter"),
        (&["f.txt", "/--/", "x"], "invalid pattern"),
        (&["f.txt"], "missing operand after 'f.txt'"),
        (&[], "missing operand"),
    ];
    for (args, expected) in cases {
        let r = run(&[("f.txt", F_TXT)], args);
        assert_eq!(r.rc, 1, "args={args:?}");
        assert!(r.err.contains(expected), "args={args:?} err={}", r.err);
        if expected.contains("operand") {
            assert!(r.err.contains("Try 'csplit --help'"), "err={}", r.err);
        }
    }
    // decreasing line numbers abort before any output
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "4", "2"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("is smaller than preceding line number, 4"));
    assert!(!r.dir.join("xx00").exists());

    // equal line numbers warn and proceed (GNU probed 2 0 14)
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "2", "2"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "2\n0\n14\n");
    assert!(r.err.contains("warning: line number '2' is the same as"));
}

#[test]
fn stdin_and_options() {
    // "-" reads stdin (MemIo input)
    let mut io = MemIo::new(F_TXT);
    let sc = ScratchCtx::new("csplit-stdin");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["-", "/--/"].iter().map(Into::into).collect();
    let rc = super::csplit_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "4\n12\n");
    assert!(sc.path("xx00").exists());

    // -q silences sizes; --quiet same
    let r = run(&[("f.txt", F_TXT)], &["-q", "f.txt", "/--/"]);
    assert_eq!((r.rc, r.out.as_str()), (0, ""));
    let r = run(&[("f.txt", F_TXT)], &["--quiet", "f.txt", "/--/"]);
    assert_eq!((r.rc, r.out.as_str()), (0, ""));

    // -n 0: zero-digit names
    let r = run(&[("f.txt", F_TXT)], &["-n", "0", "f.txt", "/--/"]);
    assert_eq!(r.rc, 0);
    assert!(r.dir.join("xx0").exists());
    assert!(r.dir.join("xx1").exists());

    // -f '' produces bare digit names (GNU: prefix set unconditionally)
    let r = run(&[("f.txt", F_TXT)], &["-f", "", "f.txt", "/--/"]);
    assert_eq!(r.rc, 0);
    assert!(r.dir.join("00").exists());

    // invalid digits option
    let r = run(&[("f.txt", F_TXT)], &["-n", "x", "f.txt", "/--/"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid number: 'x'"));

    // help/version surfaces
    let r = run(&[], &["--help"]);
    assert_eq!(r.rc, 0);
    assert!(r
        .out
        .starts_with("Usage: csplit [OPTION]... FILE PATTERN...\n"));
    assert!(r.out.ends_with("info '(coreutils) csplit invocation'\n"));
    let r = run(&[], &["--version"]);
    assert_eq!(r.rc, 0);
    assert!(r
        .out
        .ends_with("Written by Stuart Kemp and David MacKenzie.\n"));
}

#[test]
fn last_delimiter_regex_rule() {
    // /a\/b/: the LAST '/' closes, so the regexp is "a\/b" ("a/b");
    // GNU probed: match not found, rc 1. GNU quotes the whole argument
    // with quote() (gnulib shell-escape style), which doubles each
    // backslash inside it: '/a\\/b/'.
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "/a\\/b/"]);
    assert_eq!(r.rc, 1);
    assert!(
        r.err.contains("'/a\\\\/b/': match not found"),
        "err={}",
        r.err
    );
}

#[test]
fn pattern_diagnostics_quote_the_argument() {
    // The three content deltas the shadow-stderr pass found (#1488):
    // every GNU csplit pattern diagnostic is `%s: ...` with
    // quote(argv[i]) -- single-quoted, backslashes doubled, and the
    // empty argument rendered as ''. This port keeps the ASCII quote
    // glyph (LC_ALL=C convention, like tail.rs); the glyph itself is
    // the separate quote-locale item, so the assertions below compare
    // the ASCII spelling and the *content* (the whole argument plus
    // the doubled backslashes) is what must match GNU:
    //   GNU C.UTF-8: csplit: <Q>/[a/<q>: invalid regular expression: Unmatched [, [^, [:, [., or [=
    //   GNU C.UTF-8: csplit: <Q><q>: invalid pattern
    //   GNU C.UTF-8: csplit: <Q>/ab\\/cd/<q>: match not found
    let cases: [(&[&str], &str); 3] = [
        (
            &["f.txt", "/[a/"],
            "csplit: '/[a/': invalid regular expression: Unmatched [, [^, [:, [., or [=",
        ),
        (&["f.txt", ""], "csplit: '': invalid pattern"),
        (
            &["f.txt", "/ab\\/cd/"],
            "csplit: '/ab\\\\/cd/': match not found",
        ),
    ];
    for (args, expected) in cases {
        let r = run(&[("f.txt", F_TXT)], args);
        assert_eq!(r.rc, 1, "args={args:?}");
        assert_eq!(r.err.trim_end(), expected, "args={args:?}");
    }
    // The integer-pattern diagnostics keep GNU's bare operand: no
    // quote() around the `0:` line-number message.
    let r = run(&[("f.txt", F_TXT)], &["f.txt", "0"]);
    assert_eq!(r.rc, 1);
    assert_eq!(
        r.err.trim_end(),
        "csplit: 0: line number must be greater than zero"
    );
}

#[test]
fn crlf_lines_count_bytes_with_cr() {
    // CRLF input: lines keep their \r (GNU counts its byte too)
    let r = run(&[("w.txt", "x\r\n--\r\ny\r\n")], &["w.txt", "/--/"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "3\n7\n");
    assert_eq!(file(&r.dir, "xx00"), "x\r\n");
    assert_eq!(file(&r.dir, "xx01"), "--\r\ny\r\n");
}

#[test]
fn short_h_is_rejected_like_gnu() {
    // GNU coreutils 9.4 probed: `-h` is "invalid option -- 'h'" rc 1.
    let r = run(&[], &["-h"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "");
    assert_eq!(
        r.err,
        "csplit: invalid option -- 'h'\nTry 'csplit --help' for more information.\n"
    );
}

#[test]
fn wildcard_operand_stays_literal() {
    // GNU 9.4 probe: csplit '*.txt' '/separator/' opens argv verbatim ->
    // "cannot open '*.txt' for reading: No such file or directory", rc 1.
    // The 1.x applet glob-expanded inside the command; that extension is
    // retired (GNU never globs), which is what the ctest re-pin checks.
    let r = run(
        &[
            ("a.txt", "line1\nseparator\n"),
            ("b.txt", "line2\nseparator\n"),
        ],
        &["*.txt", "/separator/"],
    );
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "");
    assert!(r
        .err
        .contains("cannot open '*.txt' for reading: No such file or directory"));
    assert!(!r.dir.join("xx00").exists());
}

#[cfg(windows)]
#[test]
fn prefix_drive_dialect_writes_named_directory() {
    // #1276: the /X drive dialect must name its native directory even
    // when ctx.cwd sits on the same drive; the fold is the same
    // shell-namespace boundary the input operand uses.
    let sc = ScratchCtx::new("csplit-dialect");
    std::fs::write(sc.path("test.txt"), "aaa\nbbb\nccc\n").unwrap();
    std::fs::create_dir_all(sc.path("out")).unwrap();
    let native = sc.path("out").to_string_lossy().into_owned();
    let dialect = format!(
        "/{}{}",
        native[..1].to_ascii_lowercase(),
        native[2..].replace('\\', "/")
    );
    let prefix = format!("{dialect}/seg-");
    let args = ["-f", prefix.as_str(), "test.txt", "2"];
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let rc = super::csplit_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "4\n8\n");
    assert_eq!(
        std::fs::read_to_string(sc.path("out/seg-00")).unwrap(),
        "aaa\n"
    );
    assert_eq!(
        std::fs::read_to_string(sc.path("out/seg-01")).unwrap(),
        "bbb\nccc\n"
    );
}

#[test]
fn suffix_format_preserves_trailing_literals_and_utf8() {
    let sample = "a\nb\n--\nc\n";
    let r = run(
        &[("f.txt", sample)],
        &["-b", "_%02d%%.txt", "-s", "f.txt", "/--/"],
    );
    assert_eq!(r.rc, 0);
    assert!(r.dir.join("xx_00%.txt").exists());
    assert!(r.dir.join("xx_01%.txt").exists());

    let r_utf8 = run(
        &[("f.txt", sample)],
        &["-b", "_%02d_章.txt", "-s", "f.txt", "/--/"],
    );
    assert_eq!(r_utf8.rc, 0);
    assert!(r_utf8.dir.join("xx_00_章.txt").exists());
    assert!(r_utf8.dir.join("xx_01_章.txt").exists());
}
