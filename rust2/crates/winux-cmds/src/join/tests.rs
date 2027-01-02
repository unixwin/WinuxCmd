use std::ffi::OsString;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn scratch(tag: &str) -> winux_core::test_support::ScratchCtx {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    winux_core::test_support::ScratchCtx::new(&format!("{}-{}", tag, n))
}
use winux_core::test_support::{MemIo, ScratchCtx};

fn run_files(setup: &[(&str, &str)], args: &[&str], stdin: &str) -> (u32, String, String) {
    let sc = scratch("join");
    for (name, content) in setup {
        std::fs::write(sc.path(name), content).unwrap();
    }
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = super::join_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
    run_files(&[], args, stdin)
}

const F1: &str = "f1";
const F1C: &str = "a 1\nb 2\n";
const F2: &str = "f2";
const F2C: &str = "a X\nb Y\n";

#[test]
fn basic_and_output_formats() {
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &[F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a 1 X\nb 2 Y\n"));
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "1.2 2.2", F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "1 X\n2 Y\n"));
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "0,1.2", F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a 1\nb 2\n"));
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "auto", F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a 1 X\nb 2 Y\n"));
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "0 0", F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a a\nb b\n"));
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "1.1 2.1", F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a a\nb b\n"));
    // field beyond the line is empty (or -e)
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "2.9", F1, F2], "");
    assert_eq!(out, "\n\n");
    let _ = r;
}

#[test]
fn separators() {
    let c1 = "c1";
    let (r, out, _) = run_files(
        &[(c1, "a,1\nb,2\n"), (F2, "a,X\nb,Y\n")],
        &["-t", ",", c1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "a,1,X\nb,2,Y\n"));
    // -t '' makes whole lines the fields: matching lines join with '\n'
    let (r, out, _) = run_files(
        &[(F1, "a 1\nb 2\n"), (F2, "a 1\nb 2\n")],
        &["-t", "", F1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "a 1\nb 2\n"));
    // NUL separator via the "\0" spelling: records still end at
    // newline, fields at the NUL byte
    let (r, out, _) = run_files(
        &[(F1, "k 1\0x\n"), (F2, "k 1\0y\n")],
        &["-t", "\\0", F1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "k 1\0x\0y\n"));
    // multi-character and multi-byte tabs are rejected
    let (r, _, err) = run(&["-t", "ab", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("multi-character tab 'ab'"));
    let (r, _, err) = run(&["-t", "中", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("multi-character tab"));
    // a different second -t is fatal
    let (r, _, err) = run(&["-t", ",", "-t", ":", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("incompatible tabs"));
}

#[test]
fn field_options() {
    let g1 = "g1";
    let (r, out, _) = run_files(
        &[(g1, "a 1\n"), (F2, "1 x\n")],
        &["-1", "2", "-2", "1", g1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "1 a x\n"));
    let (r, out, _) = run_files(&[(g1, "a 1\n"), (F2, "x a\n")], &["-j", "2", g1, F2], "");
    assert_eq!(out, "");
    // -j then conflicting -1 reports the zero-based pair in GNU order
    let (r, _, err) = run(&["-j", "3", "-1", "2", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("incompatible join fields 2, 1"));
    // -j 1 -1 1 is compatible
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-j", "1", "-1", "1", F1, F2], "");
    assert_eq!(r, 0);
    assert_eq!(out, "a 1 X\nb 2 Y\n");
    // xstrtol shapes: 01 is 1, huge clamps to keyless (never pairs)
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-j", "01", F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a 1 X\nb 2 Y\n"));
    let (r, out, _) = run_files(
        &[(F1, F1C), (F2, F2C)],
        &["-1", "99999999999999999999", F1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, ""));
    // zero or negative field numbers are errors
    let (r, _, err) = run(&["-1", "0", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("invalid field number: '0'"));
    let (r, _, err) = run(&["-1", "x", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("invalid field number: 'x'"));
}

#[test]
fn unpaired_modes() {
    let u1 = "u1";
    let u1c = "a 1\nc 3\n";
    let (r, out, _) = run_files(&[(u1, u1c), (F2, F2C)], &["-a", "1", u1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a 1 X\nc 3\n"));
    let (r, out, _) = run_files(&[(u1, u1c), (F2, F2C)], &["-a", "1", "-a", "2", u1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a 1 X\nb Y\nc 3\n"));
    let (r, out, _) = run_files(&[(u1, u1c), (F2, F2C)], &["-v", "1", u1, F2], "");
    assert_eq!((r, out.as_str()), (0, "c 3\n"));
    let (r, out, _) = run_files(&[(u1, u1c), (F2, F2C)], &["-v", "2", u1, F2], "");
    assert_eq!((r, out.as_str()), (0, "b Y\n"));
    let (r, out, _) = run_files(&[(u1, u1c), (F2, F2C)], &["-v", "1", "-a", "2", u1, F2], "");
    assert_eq!((r, out.as_str()), (0, "b Y\nc 3\n"));
    // -a 3 / -v 0 are invalid file numbers
    let (r, _, err) = run(&["-a", "3", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("invalid field number: '3'"));
    let (r, _, err) = run(&["-v", "0", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("invalid field number: '0'"));
}

#[test]
fn empty_field_replacement() {
    let e1 = "e1";
    let (r, out, _) = run_files(
        &[(e1, "a\nc\n"), (F2, F2C)],
        &["-a", "1", "-e", "EMP", "-o", "0 1.2 2.2", e1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "a EMP X\nc EMP EMP\n"));
    // without -o, missing fields contribute nothing
    let (r, out, _) = run_files(
        &[(e1, "a\nc\n"), (F2, F2C)],
        &["-a", "1", "-e", "EMP", e1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "a X\nc\n"));
    // -o auto + -a: unpaired lines pad to the auto list
    let (r, out, _) = run_files(
        &[("u2", "a 1\nc 3\n"), (F2, F2C)],
        &["-a", "1", "-e", "EMP", "-o", "auto", "u2", F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "a 1 X\nc 3 EMP\n"));
    // conflicting -e values are fatal
    let (r, _, err) = run(&["-e", "a", "-e", "b", "-o", "0", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("conflicting empty-field replacement strings"));
}

#[test]
fn order_checking() {
    let s1 = "s1";
    let s1c = "b 2\na 1\n";
    // default: warn (stderr) and end "input is not in sorted order" rc 1
    let (r, out, err) = run_files(&[(s1, s1c), (F2, F2C)], &[s1, F2], "");
    assert_eq!(r, 1);
    assert_eq!(out, "b 2 Y\n");
    assert!(err.contains("join: s1:2: is not sorted: a 1"));
    assert!(err.contains("join: input is not in sorted order"));
    // --check-order: fatal immediately, no further output
    let (r, out, err) = run_files(&[(s1, s1c), (F2, F2C)], &["--check-order", s1, F2], "");
    assert_eq!(r, 1);
    assert_eq!(out, "");
    assert!(err.contains("is not sorted: a 1"));
    assert!(!err.contains("input is not in sorted order"));
    // --nocheck-order never checks (last wins even after --check-order)
    let (r, out, err) = run_files(
        &[(s1, s1c), (F2, F2C)],
        &["--check-order", "--nocheck-order", s1, F2],
        "",
    );
    assert_eq!(r, 0);
    assert_eq!(out, "b 2 Y\n");
    assert!(err.is_empty());
    // --nocheck-order + -a1 still prints the unpaired tail
    let (r, out, _) = run_files(
        &[(s1, s1c), (F2, F2C)],
        &["--nocheck-order", "-a", "1", s1, F2],
        "",
    );
    assert_eq!(r, 0);
    assert_eq!(out, "b 2 Y\na 1\n");
    // default + -a1: warning then final message, rc 1
    let (r, out, err) = run_files(&[(s1, s1c), (F2, F2C)], &["-a", "1", s1, F2], "");
    assert_eq!(r, 1);
    assert_eq!(out, "b 2 Y\na 1\n");
    assert!(err.contains("input is not in sorted order"));
    // a disorder discovered in the tail still triggers the fatal path
    let s2 = "s2";
    let (r, out, err) = run_files(
        &[(s2, "a 1\nc 3\nb 2\n"), (F2, F2C)],
        &["--check-order", s2, F2],
        "",
    );
    assert_eq!(r, 1);
    assert_eq!(out, "a 1 X\n");
    assert!(err.contains("join: s2:3: is not sorted: b 2"));
}

#[test]
fn header_and_zero_terminated() {
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["--header", F1, F2], "");
    assert_eq!((r, out.as_str()), (0, "a 1 X\nb 2 Y\n"));
    // one empty side contributes nothing but the header still prints
    let emp = "emp";
    let (r, out, _) = run_files(&[(F1, F1C), (emp, "")], &["--header", F1, emp], "");
    assert_eq!((r, out.as_str()), (0, "a 1\n"));
    let (r, out, _) = run_files(
        &[(F1, "h1 h\0a 1\0"), (F2, "h2 h\0a X\0")],
        &["-z", "--header", F1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "h1 h h\0a 1 X\0"));
}

// #1713: -z sets eolchar=NUL (GNU join.c:1106-1107), so a
// newline-terminated file reads as ONE record; '\n' is still a
// field boundary (GNU system.h:163-166 field_sep) and a record
// ending in a separator yields a trailing empty field
// (join.c:302-303 final extract_field).
#[test]
fn zero_terminated_newline_input_is_one_record() {
    let (r, out, _) = run_files(
        &[(F1, "a 1\nb 2\n"), (F2, "a X\nb Y\n")],
        &["-z", F1, F2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "a 1 b 2  X b Y \0"));
}

#[test]
fn operand_errors_and_stdin() {
    let (r, _, err) = run(&[F1], "");
    assert_eq!(r, 1);
    assert!(err.contains("join: missing operand after 'f1'"));
    assert!(err.contains("Try 'join --help' for more information."));
    let (r, _, err) = run(&[], "");
    assert_eq!(r, 1);
    assert!(err.contains("join: missing operand"));
    let (r, _, err) = run(&[F1, F2, F1], "");
    assert_eq!(r, 1);
    assert!(err.contains("join: extra operand 'f1'"));
    let (r, _, err) = run(&["-", "-"], "a 1\n");
    assert_eq!(r, 1);
    assert!(err.contains("join: both files cannot be standard input"));
    let (r, _, err) = run(&["join-nosuch-file", F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("join: join-nosuch-file: No such file or directory"));
    // dash reads stdin on one side
    let (r, out, _) = run_files(&[(F2, F2C)], &["-", F2], "a 1\nb 2\n");
    assert_eq!((r, out.as_str()), (0, "a 1 X\nb 2 Y\n"));
}

#[test]
fn keyless_lines_and_ignore_case() {
    let b1 = "b1";
    let b2 = "b2";
    // a line whose join field is missing never pairs, even keyless-vs-keyless
    let (r, out, _) = run_files(&[(b1, "a\n"), (b2, "a\n")], &["-1", "3", b1, b2], "");
    assert_eq!((r, out.as_str()), (0, ""));
    // but it prints as an unpaired line with an empty key
    let (r, out, _) = run_files(
        &[(b1, "a\n"), (b2, "a X Y\n")],
        &["-1", "3", "-a", "1", "-a", "2", b1, b2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, " a\na X Y\n"));
    // -i folds key case
    let i1 = "i1";
    let i2 = "i2";
    let (r, out, _) = run_files(&[(i1, "A 1\n"), (i2, "a X\n")], &["-i", i1, i2], "");
    assert_eq!((r, out.as_str()), (0, "A 1 X\n"));
}

#[test]
fn folded_duplicate_keys_keep_each_original_spelling() {
    let (rc, out, err) = run_files(
        &[("left", "A 1\na 2\n"), ("right", "a X\nA Y\n")],
        &["-i", "-o", "0 1.2 2.2", "left", "right"],
        "",
    );
    assert_eq!(rc, 0);
    assert!(err.is_empty());
    assert_eq!(out, "A 1 X\nA 1 Y\na 2 X\na 2 Y\n");
}

#[test]
fn duplicate_keys_cross_product() {
    let d1 = "d1";
    let d2 = "d2";
    let (r, out, _) = run_files(
        &[(d1, "a 1\na 2\n"), (d2, "a X\na Y\n")],
        &["-o", "0 1.2 2.2", d1, d2],
        "",
    );
    assert_eq!((r, out.as_str()), (0, "a 1 X\na 1 Y\na 2 X\na 2 Y\n"));
}

#[test]
fn output_format_errors() {
    for (spec, msg) in [
        ("0.1", "invalid field specifier: '0.1'"),
        ("1x", "invalid field specifier: '1x'"),
        ("", "invalid file number in field spec: ''"),
        ("0,", "invalid file number in field spec: ''"),
        ("1.2.3", "invalid field number: '2.3'"),
        ("1.0", "invalid field number: '0'"),
    ] {
        let (r, _, err) = run(&["-o", spec, F1, F2], "");
        assert_eq!(r, 1, "rc for -o {spec:?}");
        assert!(err.contains(msg), "msg for -o {spec:?}: {err}");
    }
    // space-separated lists are fine
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "1.1 2.1", F1, F2], "");
    assert_eq!(r, 0);
    assert_eq!(out, "a a\nb b\n");
}

// [GNU] join.c operand_status/add_file_name absorption, probed on WSL
// coreutils 9.4 (wave3b wiring matrix, #1488): a third file name
// arriving while -o/-j1/-j2 still owe an argument becomes that
// argument instead of an extra operand.
#[test]
fn obsolete_o_argument_absorption() {
    // -o 1.2 2.2 f1 f2: "2.2" joins the list, files f1 f2.
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "1.2", "2.2", F1, F2], "");
    assert_eq!(r, 0);
    assert_eq!(out, "1 X\n2 Y\n");

    // chained absorption: "abc" decodes as a spec and dies.
    let (r, _, err) = run_files(
        &[(F1, F1C), (F2, F2C)],
        &["-o", "1.2", "2.2", "abc", F1, F2],
        "",
    );
    assert_eq!(r, 1);
    assert!(
        err.contains("invalid file number in field spec: 'abc'"),
        "{err}"
    );

    // operand before -o: the THIRD name resolves as the -o argument.
    let (r, _, err) = run_files(&[(F1, F1C), (F2, F2C)], &["X", "-o", "1.2", F1, F2], "");
    assert_eq!(r, 1);
    assert!(
        err.contains("invalid file number in field spec: 'f1'"),
        "{err}"
    );

    // repeated -o still works (option-time adds, no absorption).
    let (r, out, _) = run_files(
        &[(F1, F1C), (F2, F2C)],
        &["-o", "1.2", "-o", "2.2", F1, F2],
        "",
    );
    assert_eq!(r, 0);
    assert_eq!(out, "1 X\n2 Y\n");

    // plain extra operand is unchanged.
    let (r, _, err) = run_files(&[(F1, F1C), (F2, F2C)], &[F1, F2, "f3"], "");
    assert_eq!(r, 1);
    assert!(err.contains("extra operand 'f3'"), "{err}");

    // -o auto keeps MUST_BE_OPERAND status: no absorption.
    let (r, _, err) = run_files(&[(F1, F1C), (F2, F2C)], &["-o", "auto", "x", F1, F2], "");
    assert_eq!(r, 1);
    assert!(err.contains("extra operand 'f2'"), "{err}");
}

#[test]
fn obsolete_j1_j2_argument_absorption() {
    // -j1 2: field 1 of file 1 is 2; f1.field2 (1/2) never matches
    // f2.field1 (a/b) -> empty output rc 0.
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-j1", "2", F1, F2], "");
    assert_eq!(r, 0);
    assert_eq!(out, "");

    // -j2 1: field 2 of file 2 is 1 -> ordinary field-1 join.
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-j2", "1", F1, F2], "");
    assert_eq!(r, 0);
    assert_eq!(out, "a 1 X\nb 2 Y\n");

    // -j1 without a separate argument falls back to -j 1.
    let (r, out, _) = run_files(&[(F1, F1C), (F2, F2C)], &["-j1", F1, F2], "");
    assert_eq!(r, 0);
    assert_eq!(out, "a 1 X\nb 2 Y\n");
}
