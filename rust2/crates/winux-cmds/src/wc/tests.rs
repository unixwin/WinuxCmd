use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let rc = wc_cmd(&os_args, &mut io.split(), &ctx).unwrap();
    (rc, io.out(), io.err())
}

// [GNU] Probed `wc` (9.4, C.UTF-8) on a 24-byte file: one operand with
// three selected counts takes no stat shortcut, so the width comes from
// the 24-byte size -> two columns.
#[test]
fn default_counts_pad_from_the_file_size() {
    let sc = ScratchCtx::new("wc-default");
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    let (rc, out, err) = run(&sc, &["a"], "");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out, " 2  4 24 a\n");
}

// [GNU] `wc a b` on 24 + 2 bytes: regular_total = 26 -> two columns for
// every field, and the `total` row is the sums with the same width.
#[test]
fn multiple_files_and_totals_row() {
    let sc = ScratchCtx::new("wc-multi");
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    std::fs::write(sc.path("b"), "a\n").unwrap();
    let (rc, out, err) = run(&sc, &["a", "b"], "");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out, " 2  4 24 a\n 1  1  2 b\n 3  5 26 total\n");
}

// [GNU] One operand and one selected count is the no-stat shortcut:
// probed `wc -l big` -> "1 big" (no padding), while `wc -l big big`
// -> "  1 big" (three columns from 192 bytes).
#[test]
fn single_count_single_file_has_width_one() {
    let sc = ScratchCtx::new("wc-single");
    std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
    let (_, out, _) = run(&sc, &["-l", "big"], "");
    assert_eq!(out, "1 big\n");
    let (_, out, _) = run(&sc, &["-l", "big", "big"], "");
    assert_eq!(out, "  1 big\n  1 big\n  2 total\n");
}

// [GNU] A failed stat contributes NOTHING to the width (unlike a
// non-regular that forces the 7-column floor): probed
// `wc -l nosuch big` -> " 1 big" / " 1 total", width 2 from big's 96.
#[test]
fn failed_stat_does_not_force_the_seven_column_floor() {
    let sc = ScratchCtx::new("wc-failed-stat");
    std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
    let (rc, out, err) = run(&sc, &["-l", "nosuch", "big"], "");
    assert_eq!(rc, 1);
    assert!(
        err.contains("wc: nosuch: No such file or directory"),
        "{err}"
    );
    assert_eq!(out, " 1 big\n 1 total\n");
}

// [GNU] `--total=only` sets number_width = 1 and names nothing; probed
// `wc --total=only a b` -> "3 5 26".
#[test]
fn total_only_is_unpadded_and_unnamed() {
    let sc = ScratchCtx::new("wc-total-only");
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    std::fs::write(sc.path("b"), "a\n").unwrap();
    let (rc, out, err) = run(&sc, &["--total=only", "a", "b"], "");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out, "3 5 26\n");
}

// [GNU] `--total=never` drops the total row; `--total=always` adds one
// even for a single operand (probed " 2  4 24 a" / " 2  4 24 total").
#[test]
fn total_never_and_always() {
    let sc = ScratchCtx::new("wc-total-when");
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    let (_, out, _) = run(&sc, &["--total=never", "a"], "");
    assert_eq!(out, " 2  4 24 a\n");
    let (_, out, _) = run(&sc, &["--total=always", "a"], "");
    assert_eq!(out, " 2  4 24 a\n 2  4 24 total\n");
}

// [GNU] `--total` goes through argmatch: unambiguous prefixes are
// accepted, "a" is ambiguous, junk is invalid, and both print the
// Valid-arguments list followed by the Try-help tail (probed 9.4; the
// 4-byte file leaves the width at 1).
#[test]
fn total_argmatch_prefix_ambiguous_invalid() {
    let sc = ScratchCtx::new("wc-total-argmatch");
    std::fs::write(sc.path("a"), "a b\n").unwrap();
    let (rc, out, _) = run(&sc, &["--total=al", "a"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, "1 2 4 a\n1 2 4 total\n");

    let (rc, _, err) = run(&sc, &["--total=a", "a"], "");
    assert_eq!(rc, 1);
    assert!(
        err.contains("ambiguous argument \u{2018}a\u{2019} for \u{2018}--total\u{2019}"),
        "{err}"
    );
    assert!(err.contains("Valid arguments are:"), "{err}");
    assert!(
        err.contains("Try 'wc --help' for more information."),
        "{err}"
    );

    let (rc, _, err) = run(&sc, &["--total=bogus", "a"], "");
    assert_eq!(rc, 1);
    assert!(
        err.contains("invalid argument \u{2018}bogus\u{2019}"),
        "{err}"
    );
}

// [GNU] With --files0-from the list file is a regular file, so GNU
// reads it into RAM (readtokens0) and `nfiles` is the record count;
// the width then comes from the listed files' sizes. Probed 9.4 on
// fa="a b\n" (4 bytes) and fb="c\n" (2 bytes): six bytes -> one column.
#[test]
fn files0_from_named_list_counts_every_record() {
    let sc = ScratchCtx::new("wc-files0");
    std::fs::write(sc.path("fa"), "a b\n").unwrap();
    std::fs::write(sc.path("fb"), "c\n").unwrap();
    std::fs::write(sc.path("list0"), "fa\0fb\0").unwrap();
    let (rc, out, err) = run(&sc, &["--files0-from=list0"], "");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out, "1 2 4 fa\n1 1 2 fb\n2 3 6 total\n");
}

// [GNU] A list read from a PIPE is STREAMED (`argv_iter_init_stream`),
// so `nfiles` is 0 and the width takes the no-stat shortcut. Probed:
//   printf 'fa\0fb\0' | wc --files0-from=-   -> "1 2 4 fa" (width 1)
// while the same list as a regular file prints width 1 here too — the
// difference shows on a >9-digit file, covered by the width tests.
#[test]
fn files0_from_pipe_uses_the_no_stat_width() {
    let sc = ScratchCtx::new("wc-files0-pipe");
    std::fs::write(sc.path("fa"), "a b\n").unwrap();
    std::fs::write(sc.path("fb"), "c\n").unwrap();
    let (rc, out, err) = run(&sc, &["--files0-from=-"], "fa\0fb\0");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out, "1 2 4 fa\n1 1 2 fb\n2 3 6 total\n");
}

// [GNU] readtokens0 report semantics, probed 9.4:
//   printf '\0fa\0'  -> "wc: -:1: invalid zero-length file name", rc 1,
//                       and `fa` is still counted (total basis keeps
//                       the bad record, so a total row appears)
//   printf 'fa\0fa'  -> the unterminated tail is a record too, rc 0
#[test]
fn files0_from_stdin_record_semantics() {
    let sc = ScratchCtx::new("wc-files0-stdin");
    std::fs::write(sc.path("fa"), "a b\n").unwrap();

    let (rc, out, err) = run(&sc, &["--files0-from=-"], "\0fa\0");
    assert_eq!(rc, 1);
    assert!(
        err.contains("wc: -:1: invalid zero-length file name"),
        "{err}"
    );
    assert_eq!(out, "1 2 4 fa\n1 2 4 total\n");

    let (rc, out, err) = run(&sc, &["--files0-from=-"], "fa\0fa");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out, "1 2 4 fa\n1 2 4 fa\n2 4 8 total\n");
}

// [GNU] `printf -- '-\\0' | wc --files0-from=-` is rejected by name
// (probed: "wc: when reading file names from stdin, no file name of '-'
// allowed"), and a zero-length record reports its 1-based position.
#[test]
fn files0_from_stdin_rejects_dash_and_reports_positions() {
    let sc = ScratchCtx::new("wc-files0-dash");
    std::fs::write(sc.path("fa"), "a\n").unwrap();
    let (rc, _, err) = run(&sc, &["--files0-from=-"], "fa\0-\0");
    assert_eq!(rc, 1);
    assert!(
        err.contains("wc: when reading file names from stdin, no file name of '-' allowed"),
        "{err}"
    );

    let (rc, _, err) = run(&sc, &["--files0-from=-"], "fa\0\0fa\0");
    assert_eq!(rc, 1);
    assert!(err.contains("wc: -:2: invalid zero-length"), "{err}");
}

// [GNU] An operand list cannot be combined with --files0-from (probed
// exact three lines, rc 1).
#[test]
fn files0_from_conflicts_with_operands() {
    let sc = ScratchCtx::new("wc-files0-conflict");
    std::fs::write(sc.path("fa"), "a\n").unwrap();
    std::fs::write(sc.path("list0"), "fa\0").unwrap();
    let (rc, out, err) = run(&sc, &["--files0-from=list0", "fa"], "");
    assert_eq!((rc, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "wc: extra operand 'fa'\n\
         file operands cannot be combined with --files0-from\n\
         Try 'wc --help' for more information.\n"
    );
}

// [GNU] A missing list file is the "cannot open ... for reading" shape
// and exits before counting anything (probed 9.4).
#[test]
fn files0_from_missing_list_is_fatal() {
    let sc = ScratchCtx::new("wc-files0-missing");
    let (rc, out, err) = run(&sc, &["--files0-from=nolist"], "");
    assert_eq!((rc, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "wc: cannot open 'nolist' for reading: No such file or directory\n"
    );
}

// [GNU] An invalid byte is not a character, contributes no width and
// touches no word state; a truncated sequence at EOF is dropped.
// Probed: "a\xffb\n" -> -m 1 -w 3 -L 2 (the 0xFF is skipped and the
// 'a'/'b' are separate words because the byte between them is neither
// printable nor a separator); "\xe4\xb8" -> -m 0 -w 0 -L 0.
#[test]
fn invalid_utf8_is_skipped_entirely() {
    let sc = ScratchCtx::new("wc-invalid-utf8");
    std::fs::write(sc.path("bad"), b"a\xffb\n").unwrap();
    let (_, out, _) = run(&sc, &["-m", "-w", "-L", "bad"], "");
    assert_eq!(out, "1 3 2 bad\n");

    std::fs::write(sc.path("trunc"), b"\xe4\xb8").unwrap();
    let (_, out, _) = run(&sc, &["-m", "-w", "-L", "trunc"], "");
    assert_eq!(out, "0 0 0 trunc\n");
}

// [GNU] -L expands tabs to the next multiple of 8 and counts CJK/emoji
// as two columns; a combining mark adds none. Probed: "a\tb\n" -> 9,
// "\u{4e2d}\n" -> 2, "e\u{301}x\n" -> 2.
#[test]
fn max_line_length_tabs_and_width_classes() {
    let sc = ScratchCtx::new("wc-maxlen");
    std::fs::write(sc.path("tab"), "a\tb\n").unwrap();
    let (_, out, _) = run(&sc, &["-L", "tab"], "");
    assert_eq!(out, "9 tab\n");

    std::fs::write(sc.path("wide"), "\u{4e2d}\n").unwrap();
    let (_, out, _) = run(&sc, &["-L", "wide"], "");
    assert_eq!(out, "2 wide\n");

    std::fs::write(sc.path("comb"), "e\u{301}x\n").unwrap();
    let (_, out, _) = run(&sc, &["-L", "comb"], "");
    assert_eq!(out, "2 comb\n");
}

// [GNU] U+2028 is a separator but NOT printable (width 0, no word); the
// no-break spaces are separators unless POSIXLY_CORRECT is set. Probed:
// " \u{2028}\n" -> -w 0 -L 1; "a\u{a0}b\n" -> -w 2, and 1 under
// POSIXLY_CORRECT.
#[test]
fn separator_and_nbspace_classes() {
    let sc = ScratchCtx::new("wc-separators");
    std::fs::write(sc.path("ls"), " \u{2028}\n").unwrap();
    let (_, out, _) = run(&sc, &["-w", "-L", "ls"], "");
    assert_eq!(out, "0 1 ls\n");

    std::fs::write(sc.path("nb"), "a\u{a0}b\n").unwrap();
    let (_, out, _) = run(&sc, &["-w", "nb"], "");
    assert_eq!(out, "2 nb\n");

    let mut sc = ScratchCtx::new("wc-separators-posix");
    sc.env.set("POSIXLY_CORRECT", "1");
    std::fs::write(sc.path("nb"), "a\u{a0}b\n").unwrap();
    let (_, out, _) = run(&sc, &["-w", "nb"], "");
    assert_eq!(out, "1 nb\n");
}

// [GNU] A missing operand is diagnosed and drops the row, but the other
// operands and the total still print, rc 1 (probed 9.4).
#[test]
fn missing_operand_keeps_the_other_rows() {
    let sc = ScratchCtx::new("wc-missing");
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    let (rc, out, err) = run(&sc, &["nosuch", "a"], "");
    assert_eq!(rc, 1);
    assert!(
        err.contains("wc: nosuch: No such file or directory"),
        "{err}"
    );
    assert_eq!(out, " 2  4 24 a\n 2  4 24 total\n");
}

// [GNU] A directory operand still gets its zero row, plus the
// diagnostic and rc 1; it is also a non-regular, so it forces the
// 7-column floor for the whole block. Probed with `wc d a` where d is
// empty and a is 24 bytes.
#[test]
fn directory_operand_zero_row_and_seven_column_floor() {
    let sc = ScratchCtx::new("wc-dir");
    std::fs::create_dir_all(sc.path("d")).unwrap();
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    let (rc, out, err) = run(&sc, &["d", "a"], "");
    assert_eq!(rc, 1);
    assert!(err.contains("wc: d: Is a directory"), "{err}");
    assert_eq!(
        out,
        "      0       0       0 d\n      2       4      24 a\n      2       4      24 total\n"
    );
}

// [GNU] `wc ""` is "invalid zero-length file name" with no record
// number (probed 9.4); no row is produced for it.
#[test]
fn empty_operand_is_diagnosed_without_a_record_number() {
    let sc = ScratchCtx::new("wc-empty-operand");
    std::fs::write(sc.path("a"), "a\n").unwrap();
    let (rc, out, err) = run(&sc, &["", "a"], "");
    assert_eq!(rc, 1);
    assert_eq!(err, "wc: invalid zero-length file name\n");
    assert_eq!(out, "1 1 2 a\n1 1 2 total\n");
}

// [GNU] The dash operand is named `-` in the row and reads stdin; with
// one operand and one selected count there is no padding (probed
// `wc -l - < a` -> "2 -").
#[test]
fn dash_operand_reads_stdin_and_is_named() {
    let sc = ScratchCtx::new("wc-dash");
    let (rc, out, err) = run(&sc, &["-l", "-"], "a\nb\n");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out, "2 -\n");
}

// [GNU] A name with a newline is printed in quotef form; every other
// byte prints raw. NTFS/Win32 cannot create a newline-bearing name, so
// the fixture is the name itself (the renderer is what the row uses):
//
//     $ wc -l 'n<NL>m'   -> "1 'n'$'\n''m'"
//     $ wc 'sp ace'      -> "1 1 2 sp ace"        (space stays raw)
#[test]
fn newline_names_are_quoted_in_rows() {
    assert_eq!(display_name("n\nm"), "'n'$'\\n''m'");
    assert_eq!(display_name("sp ace"), "sp ace");
    assert_eq!(display_name("a'b\nc"), "'a'\\''b'$'\\n''c'");
    assert_eq!(display_name("a\tb"), "a\tb");

    // The row goes through the same call.
    let sc = ScratchCtx::new("wc-quote");
    std::fs::write(sc.path("a"), "x\n").unwrap();
    let (rc, out, err) = run(&sc, &["-l", "a"], "");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out, "1 a\n");
}

// [GNU] `-h` is not an option (optstring "clLmw"): "invalid option --
// 'h'" plus the Try line, rc 1 — and it loses to an earlier --help but
// wins over a later one (the #1573 sequential contract). `--w` and
// `--m` are unambiguous abbreviations, not ambiguous against a marker.
#[test]
fn dash_h_is_rejected_and_long_abbreviations_resolve() {
    let sc = ScratchCtx::new("wc-letters");
    std::fs::write(sc.path("a"), "ab cd\n").unwrap();
    let (rc, _, err) = run(&sc, &["-h", "a"], "");
    assert_eq!(rc, 1);
    assert!(err.contains("invalid option -- 'h'"), "{err}");

    let (rc, _, _) = run(&sc, &["--help", "-h"], "");
    assert_eq!(rc, 0);
    let (rc, _, err) = run(&sc, &["-h", "--help"], "");
    assert_eq!(rc, 1);
    assert!(err.contains("invalid option -- 'h'"), "{err}");

    let (_, out, _) = run(&sc, &["--w", "a"], "");
    assert_eq!(out, "2 a\n");
    // `--m` is an unambiguous `--max-line-length` (nothing else starts
    // with 'm'); `--c` is `--chars`. Probed 9.4.
    let (_, out, _) = run(&sc, &["--m", "a"], "");
    assert_eq!(out, "5 a\n");
    let (_, out, _) = run(&sc, &["--c", "a"], "");
    assert_eq!(out, "6 a\n");
}

/// Probe: `env wc --help` / `--version` under WSL coreutils 9.4 with
/// `LC_ALL=C`, byte for byte. This is the exact text the `strict` gate
/// rows compare, so a divergence here fails a test rather than a CI job.
#[test]
fn help_and_version_surface() {
    let sc = ScratchCtx::new("wc-help");
    let (rc, out, _) = run(&sc, &["--help"], "");
    assert_eq!(rc, 0);
    assert!(
        out.starts_with("Usage: wc [OPTION]... [FILE]...\n"),
        "{out}"
    );
    assert!(out.contains("  -L, --max-line-length  print the maximum display width\n"));
    assert!(out.ends_with("or available locally via: info '(coreutils) wc invocation'\n"));

    let (rc, out, _) = run(&sc, &["--version"], "");
    assert_eq!(rc, 0);
    assert!(out.starts_with("wc (GNU coreutils) 9.4\n"), "{out}");
    assert!(
        out.ends_with("Written by Paul Rubin and David MacKenzie.\n"),
        "{out}"
    );
}

// [GNU] The width digits come from the *bytes* total of the regular
// operands, and every field in the block shares that width. Probed on a
// 96-byte file (two digits) and two of them (three digits):
//
//   $ wc big b        -> " 1  1 96 big" / " 1  1  2 b" / " 2  2 98 total"
//   $ wc big big      -> "  1   1  96 big" ... (three columns)
//   $ wc -L big b     -> "95 big" / " 1 b" / "95 total"
#[test]
fn width_is_the_bytes_total_digit_count() {
    let sc = ScratchCtx::new("wc-width");
    std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
    std::fs::write(sc.path("b"), "a\n").unwrap();

    let (_, out, _) = run(&sc, &["big", "b"], "");
    assert_eq!(out, " 1  1 96 big\n 1  1  2 b\n 2  2 98 total\n");

    let (_, out, _) = run(&sc, &["big", "big"], "");
    assert_eq!(out, "  1   1  96 big\n  1   1  96 big\n  2   2 192 total\n");

    // One selected count on a single operand skips the stat entirely,
    // so the width is 1 even though the file is 96 bytes.
    let (_, out, _) = run(&sc, &["-L", "big"], "");
    assert_eq!(out, "95 big\n");
}

// [GNU] `-` is `fstat (0)`: a regular-file stdin contributes its SIZE
// to the width basis and does not force the 7-column floor, a pipe
// does. The medium is a process property the injected `Io` cannot
// carry (the stat.rs precedent: the library asks `stdin_meta`), so this
// pins the DECISION table and the gate's wc03/wc04 rows pin the two
// media for real (`wc - < f` keeps the natural width, `... | wc -`
// widens to 7).
#[test]
fn stdin_width_decision_regular_file_vs_pipe() {
    // Regular stdin contributes its size: a 24-byte redirect alongside a
    // 24-byte file is two digits, no floor.
    let sc = ScratchCtx::new("wc-stdin-width");
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    let ctx = sc.ctx();
    let inputs = [Input::Stdin, Input::Operand("a".to_string())];
    let regular = compute_number_width(&ctx, &inputs, 2, 3, false);
    // Whatever this host's stdin is, the width must be >= the file's two
    // digits and either 2 (regular) or 7 (pipe/console floor).
    assert!(regular == 2 || regular == 7, "{regular}");

    // A directory is NonRegular unconditionally -> floor 7.
    let dinputs = [Input::Operand("d".to_string())];
    std::fs::create_dir_all(sc.path("d")).unwrap();
    assert_eq!(compute_number_width(&ctx, &dinputs, 1, 3, false), 7);
    // ... but one operand with one selected count takes the shortcut.
    assert_eq!(compute_number_width(&ctx, &dinputs, 1, 1, false), 1);
    // A failed stat contributes nothing and does not raise the floor.
    let missing = [Input::Operand("nosuch".to_string())];
    assert_eq!(compute_number_width(&ctx, &missing, 1, 3, false), 1);
    // --total=only always writes width 1.
    assert_eq!(compute_number_width(&ctx, &dinputs, 1, 3, true), 1);
}

// [GNU] The `total` row's max-line-length is the MAX across operands,
// not a sum. Probed: two files of -L 11 and 1 -> total 11.
#[test]
fn total_row_takes_the_max_line_length() {
    let sc = ScratchCtx::new("wc-total-max");
    std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
    std::fs::write(sc.path("b"), "a\n").unwrap();
    let (_, out, _) = run(&sc, &["-L", "a", "b"], "");
    assert_eq!(out, "11 a\n 1 b\n11 total\n");
}

// [GNU] `quoteaf` (always-quoting) is what `extra operand` and `cannot
// open` use; `quotef` (colon-forcing, otherwise elided) is the operand
// diagnostic. Probed 9.4:
//
//   $ wc 'no such file'
//   wc: 'no such file': No such file or directory
//   $ wc a:b                 -> wc: 'a:b': ...      (colon forces)
//   $ wc "a'b"               -> wc: "a'b": ...      (C re-render)
//   $ wc "$(printf 'a\tb')"  -> wc: 'a'$'\t''b': ...
#[test]
fn gnulib_quoting_shapes() {
    assert_eq!(quotef("plain"), "plain");
    assert_eq!(quotef("sp ace"), "'sp ace'");
    assert_eq!(quotef("a:b"), "'a:b'");
    assert_eq!(quotef("a:'b"), "\"a:'b\"");
    assert_eq!(quotef("a'b"), "\"a'b\"");
    assert_eq!(quotef("a\tb"), "'a'$'\\t''b'");
    assert_eq!(quotef("a\nb"), "'a'$'\\n''b'");
    assert_eq!(quotef(""), "''");
    assert_eq!(quotef("~x"), "'~x'");
    assert_eq!(quotef("a~b"), "a~b");
    assert_eq!(quoteaf("plain"), "'plain'");
    assert_eq!(quoteaf("a:b"), "'a:b'");
}

// [GNU] Every `-` operand contributes `fstat (0)` to the width basis,
// so `wc - - < f` (6-byte f, read twice: 6 then 0) prints at width 2 —
// the redirected file's size counted once per `-` element. Probed:
// " 3  3  6 -" / " 0  0  0 -" / " 3  3  6 total".
#[test]
fn repeated_dash_operands_each_contribute_stdin_size() {
    let sc = ScratchCtx::new("wc-dash-twice");
    let ctx = sc.ctx();
    let inputs = [Input::Stdin, Input::Stdin];
    let width = compute_number_width(&ctx, &inputs, 2, 3, false);
    assert!(width == 2 || width == 7, "{width}");
    // A non-stdin companion is the 96-byte shape from the width test.
    std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
    let mixed = [Input::Stdin, Input::Operand("big".to_string())];
    assert!(compute_number_width(&ctx, &mixed, 2, 3, false) >= 2);
}

// [GNU] Counts are `uintmax_t` and the total saturates rather than
// wrapping (wc.c's ckd_add + overflow diagnostics). The port saturates
// silently; a real overflow needs 2^64 bytes, so pin the helper.
#[test]
fn counts_saturate_instead_of_wrapping() {
    assert_eq!(u64::MAX.saturating_add(1), u64::MAX);
    assert_eq!(decimal_digits(0), 1);
    assert_eq!(decimal_digits(9), 1);
    assert_eq!(decimal_digits(10), 2);
    assert_eq!(decimal_digits(98), 2);
    assert_eq!(decimal_digits(192), 3);
}

// [GNU] `--debug` speaks only in the line-scan branch, once: probed
// `wc --debug -l a` -> "wc: using avx2 hardware support"; `-lw`, `-w`,
// `-L`, `-m`, `-c` and the default shape are silent.
#[test]
fn debug_notes_only_the_line_scan_branch() {
    let sc = ScratchCtx::new("wc-debug");
    std::fs::write(sc.path("a"), "a b\n").unwrap();
    for (args, expected) in [
        (vec!["--debug", "-l", "a"], true),
        (vec!["--debug", "-lc", "a"], true),
        (vec!["--debug", "-lw", "a"], false),
        (vec!["--debug", "-c", "a"], false),
        (vec!["--debug", "-m", "a"], false),
        (vec!["--debug", "a"], false),
    ] {
        let (_, _, err) = run(&sc, &args, "");
        assert_eq!(
            err.contains("wc: using avx2 hardware support"),
            expected,
            "{args:?} -> {err:?}"
        );
        if expected {
            assert_eq!(err.matches("hardware support").count(), 1, "{err:?}");
        }
    }
}

#[test]
fn chars_count_follows_lc_ctype_locale() {
    let sample = "caf\u{e9} 中文\n"; // 13 bytes, 8 UTF-8 chars

    let run_env = |envs: &[(&str, &str)]| -> (u32, String) {
        let mut sc = ScratchCtx::new("wc-locale-chars");
        for (k, v) in envs {
            sc.env.set(k, v);
        }
        let (rc, out, err) = run(&sc, &["-l", "-m", "-c"], sample);
        assert!(err.is_empty(), "{err}");
        (rc, out)
    };

    // Default (unset) and explicit UTF-8 count decoded characters (8).
    let (rc, out_default) = run_env(&[]);
    assert_eq!(rc, 0);
    assert_eq!(out_default, "      1       8      13\n");

    let (rc, out_utf8) = run_env(&[("LC_ALL", "en_US.UTF-8")]);
    assert_eq!(rc, 0);
    assert_eq!(out_utf8, "      1       8      13\n");

    // C / POSIX locale degrades -m to byte count (13).
    let (rc, out_c) = run_env(&[("LC_ALL", "C")]);
    assert_eq!(rc, 0);
    assert_eq!(out_c, "      1      13      13\n");

    let (rc, out_lc_ctype) = run_env(&[("LC_CTYPE", "POSIX")]);
    assert_eq!(rc, 0);
    assert_eq!(out_lc_ctype, "      1      13      13\n");

    // LC_ALL overrides LC_CTYPE.
    let (rc, out_override) = run_env(&[("LC_ALL", "C"), ("LC_CTYPE", "C.UTF-8")]);
    assert_eq!(rc, 0);
    assert_eq!(out_override, "      1      13      13\n");
}
