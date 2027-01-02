use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run_mem(args: &[&str], stdin_str: &str) -> (u32, String, String) {
    let sc = ScratchCtx::new("col");
    let mut io = MemIo::new(stdin_str);
    let ctx = sc.ctx();
    let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let rc = col_cmd(&os_args, &mut io.split(), &ctx).unwrap();
    (rc, io.out(), io.err())
}

/// Byte-exact variant for the R9/R10 shapes, whose output is not text
/// (backspaces, wrapped columns) in the strict sense.
fn run_mem_bytes(args: &[&str], stdin_bytes: &[u8]) -> (u32, Vec<u8>, String) {
    let sc = ScratchCtx::new("col");
    let mut io = MemIo::new("");
    io.input = std::io::Cursor::new(stdin_bytes.to_vec());
    let ctx = sc.ctx();
    let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let rc = col_cmd(&os_args, &mut io.split(), &ctx).unwrap();
    (rc, io.output.clone(), io.err())
}

#[test]
fn tabs_spaces_and_backspaces() {
    let (rc, out, err) = run_mem(&[], "a       b\n");
    assert_eq!(rc, 0);
    assert!(err.is_empty());
    assert_eq!(out, "a\tb\n");

    let (rc, out, _) = run_mem(&["--spaces"], "a       b\n");
    assert_eq!(rc, 0);
    assert_eq!(out, "a       b\n");

    let (rc, out, _) = run_mem(&["-b"], "abc\x08d\n");
    assert_eq!(rc, 0);
    assert_eq!(out, "abd\n");
}

// The DECLARED shape: col's own table registers help/version, so the empty
// long name (`--=`) must be judged against twelve candidates with each
// long listed exactly once. Before the shared-candidate dedup this shape
// was the one that worked and the undeclared one that did not; the two are
// now the same judgement, and this pins the declared half so a future
// change cannot fix users by breaking col.
//
// The possibility order is the table's declaration order (util-linux
// declares help before version, WinuxCmd the reverse); ordering is not
// gated, the membership and the no-duplicate property are.
#[test]
fn empty_long_name_lists_each_long_once_r9c() {
    let (rc, _, err) = run_mem(&["--=v"], "");
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("col: option '--=v' is ambiguous; possibilities: "),
        "{err:?}"
    );
    for long in [
        "--no-backspaces",
        "--fine",
        "--pass",
        "--tabs",
        "--spaces",
        "--lines",
        "--help",
        "--version",
    ] {
        assert!(
            err.contains(&format!("'{long}'")),
            "{long} missing from {err:?}"
        );
        assert_eq!(
            err.matches(&format!("'{long}'")).count(),
            1,
            "{long} listed more than once: {err:?}"
        );
    }
    assert!(err.ends_with("Try 'col --help' for more information.\n"), "{err:?}");

    // A non-empty value suffix changes nothing: the empty long name is
    // ambiguous whatever follows the '='.
    let (rc, _, err_eq) = run_mem(&["--="], "");
    assert_eq!(rc, 1);
    assert!(err_eq.contains("option '--=' is ambiguous"), "{err_eq:?}");
    assert_eq!(
        err_eq.matches("'--version'").count(),
        1,
        "{err_eq:?}"
    );

    // Control: a prefix that does identify one long still resolves, so the
    // empty-name path did not swallow ordinary abbreviation handling.
    let (rc, _, err) = run_mem(&["--ta"], "");
    assert_eq!(rc, 0, "{err:?}");
}

#[test]
fn validation_and_conflicts() {
    let (rc, _, err) = run_mem(&["--lines", "bogus"], "hello\n");
    assert_eq!(rc, 1);
    assert!(err.contains("bad -l argument"));

    let (rc, _, _) = run_mem(&["-h", "-x"], "hello\n");
    assert_eq!(rc, 1);
}

/// util-linux parses -l with strtou32_or_err (strtoul): leading
/// whitespace and a sign are accepted, and a value above UINT32_MAX is
/// reported as "Numerical result out of range". Verified with
/// `col -l <v>` on util-linux 2.39.3 (Ubuntu 24.04).
#[test]
fn lines_value_matches_strtoul() {
    assert_eq!(parse_lines_value("32"), Ok(64));
    assert_eq!(parse_lines_value(" 32"), Ok(64));
    assert_eq!(parse_lines_value("+32"), Ok(64));
    assert_eq!(parse_lines_value("-0"), Ok(0));
    assert_eq!(
        parse_lines_value("4294967295"),
        Ok(0xFFFF_FFFFusize.saturating_mul(2))
    );

    assert!(matches!(parse_lines_value("32x"), Err(LinesError::Bad)));
    assert!(matches!(parse_lines_value(""), Err(LinesError::Bad)));
    assert!(matches!(parse_lines_value("-"), Err(LinesError::Bad)));
    assert!(matches!(parse_lines_value("+ 1"), Err(LinesError::Bad)));

    // strtoul wraps a negative value to a huge unsigned number.
    let (rc, _, err) = run_mem(&["-l", "-1"], "x\n");
    assert_eq!(rc, 1);
    assert!(err.contains("'-1'"));
    assert!(err.contains("Numerical result out of range"));

    let (rc, _, err) = run_mem(&["-l", "4294967296"], "x\n");
    assert_eq!(rc, 1);
    assert!(err.contains("Numerical result out of range"));

    // A leading space is a valid separator, not a syntax error.
    let (rc, _, err) = run_mem(&["-l", " 32"], "x\n");
    assert_eq!(rc, 0);
    assert!(err.is_empty());
}

/// col.c walks wchar_t values and uses wcwidth, so a wide (CJK) glyph
/// occupies two columns and a backspace steps back over the whole glyph.
/// Byte-at-a-time handling produced "你\u{8}X" instead of "你\u{8}\u{8}X".
/// Every expectation below was verified against util-linux 2.39.3 col.
#[test]
fn wide_chars_step_by_wcwidth() {
    // One backspace steps back two columns, landing on the second (final)
    // column of the wide glyph, so the overstrike needs two backspaces.
    let (rc, out, _) = run_mem(&[], "你\u{8}X\n");
    assert_eq!(rc, 0);
    assert_eq!(out, "你\u{8}\u{8}X\n");

    // Two wide glyphs then one backspace: column 4 -> 2, which is the
    // second glyph's first column, again a two-column rub-out.
    let (rc, out, _) = run_mem(&[], "你你\u{8}X\n");
    assert_eq!(rc, 0);
    assert_eq!(out, "你你\u{8}\u{8}X\n");

    // Two backspaces from the end return to column 0; the wide glyph is
    // still stored at column 0, so the overstrike reproduces it.
    let (rc, out, _) = run_mem(&[], "你\u{8}\u{8}X\n");
    assert_eq!(rc, 0);
    assert_eq!(out, "你\u{8}\u{8}X\n");

    // Tab advances to the next 8-column stop after the wide glyph.
    let (rc, out, _) = run_mem(&[], "你\tX\n");
    assert_eq!(rc, 0);
    assert_eq!(out, "你\tX\n");
}

/// Invalid UTF-8 bytes hit the EILSEQ path in col.c and are rendered as
/// the literal printable text "\xNN".
#[test]
fn invalid_utf8_rendered_as_escape() {
    let (rc, out, _) = run_mem_bytes(&[], b"a\xffb\n");
    assert_eq!(rc, 0);
    assert_eq!(out, b"a\\xffb\n");
}

// ===== R9a / R9b / R10: oracle-probed shapes =====

/// R9a: the column counter is size_t and wraps. `A你` reaches column 3;
/// backspacing twice subtracts 2 (the glyph's width) and then 1, landing
/// on SIZE_MAX, and the clamp at store time keeps that value, so `X` is
/// stored past the glyph and prints after it.
#[test]
fn wide_char_over_backspace_keeps_the_glyph_r9a() {
    let (rc, out, err) = run_mem_bytes(&[], "A你\x08\x08X\n".as_bytes());
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out, "A你X\n".as_bytes());
    assert!(err.is_empty(), "{err}");

    // One backspace is the ordinary two-column rub-out.
    let (rc, out, _) = run_mem_bytes(&[], "A你\x08X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, "A你\x08\x08X\n".as_bytes());

    // The short-prefix shape: at column 0 nothing is subtracted.
    let (rc, out, _) = run_mem_bytes(&[], "你\x08\x08X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, "你\x08\x08X\n".as_bytes());
}

/// R9b: an invalid byte becomes four independent width-1 objects, so a
/// backspace eats into the middle of the "\xff" text. Probed:
/// `a\xff\x08\x08X` -> `a\xff\x08Xf`.
#[test]
fn eilseq_bytes_stack_one_column_at_a_time_r9b() {
    let (rc, out, err) = run_mem_bytes(&[], b"a\xff\x08\x08X\n");
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out, b"a\\xf\x08Xf\n");
    assert!(err.is_empty(), "{err}");

    let (rc, out, _) = run_mem_bytes(&[], b"a\xff\x08X\n");
    assert_eq!(rc, 0);
    assert_eq!(out, b"a\\xff\x08X\n");

    let (rc, out, _) = run_mem_bytes(&[], b"a\xff\x08\x08\x08X\n");
    assert_eq!(rc, 0);
    assert_eq!(out, b"a\\x\x08Xff\n");
}

/// R10: the oracle's glibc calls NBSP graphic and the other Unicode
/// spaces white space; U+2003 therefore advances one column,
/// U+3000 two, and NBSP stores at width 1. Probed with C.UTF-8.
#[test]
fn unicode_spaces_follow_glibc_r10() {
    let (rc, out, _) = run_mem_bytes(&[], "A\u{a0}X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, "A\u{a0}X\n".as_bytes());

    let (rc, out, _) = run_mem_bytes(&[], "A\u{2003}X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, b"A X\n");

    let (rc, out, _) = run_mem_bytes(&[], "A\u{3000}X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, b"A  X\n");

    // Backspacing under them: NBSP steps back its own column and
    // overstrikes, the wide spaces never store anything to overstrike.
    let (rc, out, _) = run_mem_bytes(&[], "A\u{a0}\x08\x08X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, b"A\x08X\xc2\xa0\n");

    let (rc, out, _) = run_mem_bytes(&[], "A\u{2003}\x08X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, b"AX\n");

    let (rc, out, _) = run_mem_bytes(&[], "A\u{3000}\x08X\n".as_bytes());
    assert_eq!(rc, 0);
    assert_eq!(out, b"A X\n");
}

// ===== R3 / R4 / R5: the option surface =====

#[test]
fn help_and_version_print_the_oracle_blocks() {
    for flag in ["--help", "-H"] {
        let (rc, out, err) = run_mem(&[flag], "");
        assert_eq!(rc, 0, "{flag}");
        assert_eq!(out, COL_HELP, "{flag}");
        assert!(err.is_empty(), "{flag}: {err}");
    }
    for flag in ["--version", "-V"] {
        let (rc, out, err) = run_mem(&[flag], "");
        assert_eq!(rc, 0, "{flag}");
        assert_eq!(out, "col from util-linux 2.39.3\n", "{flag}");
        assert!(err.is_empty(), "{flag}: {err}");
    }
}

/// getopt validates an option the moment it returns, so an error at
/// option k interrupts before option k+1 is examined. col.c's
/// err_exclusive_options runs on every return, ahead of the switch.
#[test]
fn option_errors_follow_argv_order() {
    // A bad -l value wins over a later unknown option, and over help.
    let (rc, _, err) = run_mem(&["-l", "bogus", "--bogus"], "a\n");
    assert_eq!(rc, 1);
    assert!(err.contains("bad -l argument: 'bogus'"), "{err}");

    let (rc, _, err) = run_mem(&["-l", "bogus", "-H"], "a\n");
    assert_eq!(rc, 1);
    assert!(err.contains("bad -l argument: 'bogus'"), "{err}");

    // A later error never pre-empts an earlier good option's successor:
    // --help first still exits 0.
    let (rc, out, _) = run_mem(&["-H", "-l", "bogus"], "a\n");
    assert_eq!(rc, 0);
    assert_eq!(out, COL_HELP);

    // The exclusive pair is judged at its position, before later values,
    // whichever spelling came first.
    let (rc, _, err) = run_mem(&["-h", "-x", "-l", "bogus"], "a\n");
    assert_eq!(rc, 1);
    assert!(err.contains("mutually exclusive"), "{err}");

    let (rc, _, err) = run_mem(&["--tabs", "--spaces", "-l", "bogus"], "a\n");
    assert_eq!(rc, 1);
    assert!(err.contains("mutually exclusive"), "{err}");

    // ...and an earlier bad value still wins over a later clash.
    let (rc, _, err) = run_mem(&["-l", "bogus", "-h", "-x"], "a\n");
    assert_eq!(rc, 1);
    assert!(err.contains("bad -l argument: 'bogus'"), "{err}");

    // An unknown option before the clash is the unknown option.
    let (rc, _, err) = run_mem(&["--bogus", "-h", "-x"], "a\n");
    assert_eq!(rc, 1);
    assert!(err.contains("unrecognized option '--bogus'"), "{err}");
}

/// getopt_long validates each option as it arrives, and col.c exits
/// inside the switch: -H wins over anything after it, and an earlier
/// error (or an earlier -V) wins over -H.
#[test]
fn help_and_version_are_sequential() {
    let (rc, out, _) = run_mem(&["-H", "-V"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, COL_HELP);

    let (rc, out, _) = run_mem(&["-V", "-H"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, "col from util-linux 2.39.3\n");

    let (rc, out, _) = run_mem(&["-H", "-q"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, COL_HELP);

    let (rc, _, err) = run_mem(&["-q", "-H"], "");
    assert_eq!(rc, 1);
    assert!(err.contains("invalid option -- 'q'"), "{err}");

    // A conflicting pair before -H still errors.
    let (rc, _, err) = run_mem(&["-h", "-x", "-H"], "");
    assert_eq!(rc, 1);
    assert!(err.contains("mutually exclusive"), "{err}");
}

/// R4: only value-taking long options accept `=value`; every other long
/// spelling is getopt_long's "doesn't allow an argument", rc 1.
#[test]
fn inline_values_only_where_the_option_takes_one_r4() {
    for opt in [
        "--help=x",
        "--version=x",
        "--tabs=x",
        "--spaces=x",
        "--fine=x",
        "--pass=x",
        "--no-backspaces=x",
    ] {
        let (rc, out, err) = run_mem(&[opt], "a\n");
        assert_eq!(rc, 1, "{opt}");
        assert!(out.is_empty(), "{opt}");
        assert!(err.contains("doesn't allow an argument"), "{opt}: {err}");
    }
    // A value-taking option keeps its inline form.
    let (rc, out, err) = run_mem(&["--lines=3"], "a\n");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out, "a\n");
}

/// R5: long options abbreviate like getopt_long's unique-prefix match.
/// `--no-b`, `--lin` and `--ver` are the shapes the review pinned.
#[test]
fn long_option_abbreviations_r5() {
    let (rc, out, err) = run_mem(&["--no-b"], "abc\x08d\n");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out, "abd\n");

    let (rc, _, err) = run_mem(&["--lin"], "a\n");
    assert_eq!(rc, 1);
    assert!(
        err.contains("option '--lines' requires an argument"),
        "{err}"
    );

    let (rc, out, _) = run_mem(&["--lin=3"], "a\n");
    assert_eq!(rc, 0);
    assert_eq!(out, "a\n");

    let (rc, out, _) = run_mem(&["--ver"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, "col from util-linux 2.39.3\n");

    let (rc, out, _) = run_mem(&["--he"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, COL_HELP);

    // `--b` prefixes nothing: `--no-backspaces` does not start with "b".
    let (rc, _, err) = run_mem(&["--b"], "a\n");
    assert_eq!(rc, 1);
    assert!(err.contains("unrecognized option '--b'"), "{err}");
}

#[test]
fn stdin_read_reason_preserves_stream_other_error() {
    let e = std::io::Error::new(
        std::io::ErrorKind::Other,
        "winuxcmd stream: host read error",
    );
    assert_eq!(stdin_read_reason(&e), "winuxcmd stream: host read error");
    let e2 = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    assert_eq!(stdin_read_reason(&e2), "Permission denied");
}
