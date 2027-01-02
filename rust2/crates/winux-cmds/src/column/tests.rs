use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run_in(sc: &ScratchCtx, stdin: &str, args: &[&str]) -> (u32, String, String) {
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    let mut io = MemIo::new(stdin);
    let rc = column_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
    (rc, io.out(), io.err())
}

#[test]
fn tree_reorders_children_and_preserves_orphans() {
    let sc = ScratchCtx::new("column-tree");
    let input = "2 1 a\n1 0 r\n3 1 b\n4 2 c\n5 6 orphan\n";
    let (rc, out, _) = run_in(&sc, input, &["-t", "-r", "3", "-i", "1", "-p", "2"]);
    assert_eq!(rc, 0);
    assert_eq!(
        out,
        "1  0  r\n2  1  ├─a\n4  2  │ └─c\n3  1  └─b\n5  6  orphan\n"
    );
    let (_, json, _) = run_in(
        &sc,
        input,
        &["-J", "-N", "ID,P,Name", "-r", "Name", "-i", "ID", "-p", "P"],
    );
    assert_eq!(json.matches("\"children\": [").count(), 2);
    assert!(!json.contains('└'));
    let (_, cycle, _) = run_in(&sc, "1 2 a\n2 1 b\n", &["-r3", "-i1", "-p2"]);
    assert_eq!(cycle, "1  2  a\n2  1  └─b\n");
    assert_eq!(decode_cells(b"x\xff\xfe\xef\xbf\xbd"), "x\\xff\\xfe�");
}

#[test]
fn json_tree_closes_children_before_next_root() {
    let sc = ScratchCtx::new("column-json-depth");
    let (rc, out, err) = run_in(
        &sc,
        "1 0\n2 1\n3 2\n4 0\n",
        &["-J", "-N", "ID,P", "-r1", "-i1", "-p2"],
    );
    assert_eq!(rc, 0, "{err}");
    assert_eq!(
        out.split_whitespace().collect::<String>(),
        r#"{"table":[{"id":"1","p":"0","children":[{"id":"2","p":"1","children":[{"id":"3","p":"2"}]}]},{"id":"4","p":"0"}]}"#
    );
}

#[test]
fn upstream_width_order_and_escapes() {
    let sc = ScratchCtx::new("column-widths");
    assert_eq!(decode_cells(b"abc\xff"), "abc\\xff");
    let input = "a abcdefghijklmn 1\nbbb xy 123\n";
    assert_eq!(run_in(&sc, input, &["-t", "-m", "-c", "25"]).1,
               "a    abcdefghijklmn   1  \nbbb  xy               123\n");
    let input = format!("abc 中文行日本語\nlonglongword a\n{}", "a bb\n".repeat(10));
    let output = run_in(&sc, &input, &["-t", "-T", "1,2", "-c", "10"]).1;
    assert!(output.starts_with("ab  中文行\nlo  a\n"), "{output}");
}

#[test]
fn table_and_json_and_fillrows() {
    let sc = ScratchCtx::new("column-basic");
    let (rc, out, err) = run_in(&sc, "a:1\nbbb:22\n", &["-t", "-s", ":", "-o", " | "]);
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(out, "a   | 1\nbbb | 22\n");

    let (rc_j, out_j, err_j) = run_in(
        &sc,
        "alice 10\nbob \n",
        &["-t", "-J", "-N", "Name,Score", "-n", "Users"],
    );
    assert_eq!(rc_j, 0, "err_j={err_j}");
    assert!(out_j.contains("\"users\": ["));
    assert!(out_j.contains("\"name\": \"alice\""));
    assert!(out_j.contains("\"score\": null"));

    let (rc_x, out_x, _) = run_in(&sc, "a\nb\nc\nd\n", &["-x", "-c", "20"]);
    assert_eq!(rc_x, 0);
    assert_eq!(out_x, "a\tb\nc\td\n");
}

#[test]
fn validates_mutually_exclusive_and_table_opts() {
    let sc = ScratchCtx::new("column-err");
    let (rc1, _, err1) = run_in(&sc, "", &["-t", "-x"]);
    assert_eq!(rc1, 1);
    assert!(err1.contains("mutually exclusive arguments: --table --fillrows"));

    let (rc2, _, err2) = run_in(&sc, "", &["-N", "A,B"]);
    assert_eq!(rc2, 1);
    assert!(err2.contains("option --table required for all --table-*"));
}

#[test]
fn empty_separators_and_leading_whitespace_width_match_util_linux() {
    let sc = ScratchCtx::new("column-1979");
    let (rc_o, out_o, _) = run_in(&sc, "a b\nc d\n", &["-t", "-o", ""]);
    assert_eq!(rc_o, 0);
    assert_eq!(out_o, "ab\ncd\n");

    let (rc_s, out_s, _) = run_in(&sc, "a b\nc d\n", &["-t", "-s", ""]);
    assert_eq!(rc_s, 0);
    assert_eq!(out_s, "a b\nc d\n");

    let (rc_c, out_c, _) = run_in(&sc, "a\nb\nc\nd\n", &["-x", "-c", " 20"]);
    assert_eq!(rc_c, 0);
    assert_eq!(out_c, "a\tb\nc\td\n");
}

#[test]
fn width_range_error_and_zero_negative_column_selectors() {
    let sc = ScratchCtx::new("column-1979-range");

    let (rc_neg, _, err_neg) = run_in(&sc, "", &["-c", "-5"]);
    assert_eq!(rc_neg, 1);
    assert_eq!(
        err_neg.trim(),
        "column: invalid columns argument: '-5': Numerical result out of range"
    );

    let (rc_ovf, _, err_ovf) = run_in(&sc, "", &["-c", "99999999999"]);
    assert_eq!(rc_ovf, 1);
    assert_eq!(
        err_ovf.trim(),
        "column: invalid columns argument: '99999999999': Numerical result out of range"
    );

    let (rc_inv, _, err_inv) = run_in(&sc, "", &["-c", "abc"]);
    assert_eq!(rc_inv, 1);
    assert_eq!(err_inv.trim(), "column: invalid columns argument: 'abc'");

    // -R 0 right-aligns all columns.
    let (rc_all, out_all, _) = run_in(&sc, "a 1\nbbb 22\n", &["-t", "-R", "0"]);
    assert_eq!(rc_all, 0);
    assert_eq!(out_all, "  a   1\nbbb  22\n");

    // -R -1 right-aligns the last column.
    let (rc_last, out_last, _) = run_in(&sc, "a 1\nbbb 22\n", &["-t", "-R", "-1"]);
    assert_eq!(rc_last, 0);
    assert_eq!(out_last, "a     1\nbbb  22\n");

    // -R 2--1 right-aligns columns 2 through last.
    let (rc_rng, out_rng, _) = run_in(&sc, "a 1 x\nbbb 22 yyy\n", &["-t", "-R", "2--1"]);
    assert_eq!(rc_rng, 0);
    assert_eq!(out_rng, "a     1    x\nbbb  22  yyy\n");

    // -R 1-10 clamps the upper endpoint to the column count instead of dropping the range.
    let (rc_clamp, out_clamp, _) = run_in(&sc, "a 1 x\nbbb 22 yyy\n", &["-t", "-R", "1-10"]);
    assert_eq!(rc_clamp, 0);
    assert_eq!(out_clamp, "  a   1    x\nbbb  22  yyy\n");

    // -R -4 with 3 columns must not underflow/panic; out-of-range selector is ignored.
    let (rc_oob, out_oob, _) = run_in(&sc, "a 1 x\nbbb 22 yyy\n", &["-t", "-R", "-4"]);
    assert_eq!(rc_oob, 0);
    assert_eq!(out_oob, "a    1   x\nbbb  22  yyy\n");
}

#[test]
fn undefined_column_name_exits_one() {
    let sc = ScratchCtx::new("column-1979-undef");
    let (rc, out, err) = run_in(
        &sc,
        "a 1\nb 2\n",
        &["-t", "-N", "Name,Val", "-R", "Missing"],
    );
    assert_eq!(rc, 1);
    assert_eq!(out, "");
    assert_eq!(err.trim(), "column: undefined column name 'Missing'");

    // Out-of-range integer exceeding i64::MAX stays a numeric selector (ignored, rc=0).
    let (rc_ovf, out_ovf, err_ovf) = run_in(&sc, "a 1\n", &["-t", "-R", "9223372036854775808"]);
    assert_eq!(rc_ovf, 0);
    assert_eq!(out_ovf, "a  1\n");
    assert_eq!(err_ovf, "");

    // Unresolved numeric selector still falls back to an exact matching column name.
    let (rc_num_name, out_num_name, err_num_name) =
        run_in(&sc, "a 1\nbbb 22\n", &["-t", "-N", "9,Val", "-R", "9"]);
    assert_eq!(rc_num_name, 0);
    assert_eq!(out_num_name, "  9  Val\n  a  1\nbbb  22\n");
    assert_eq!(err_num_name, "");

    // `--table-hide -` sentinel hides unnamed extra columns instead of erroring.
    let (rc_dash, out_dash, err_dash) = run_in(
        &sc,
        "a 1\n",
        &["-t", "-J", "-N", "Name", "--table-hide", "-"],
    );
    assert_eq!(rc_dash, 0);
    assert!(out_dash.contains("\"name\": \"a\""));
    assert_eq!(err_dash, "");
}

#[test]
fn wide_wrap_table_batches_width_reductions() {
    let sc = ScratchCtx::new("column-1979-batch-wrap");
    let cell = "a".repeat(200);
    let input = format!("{} {} {}\n", cell, cell, cell);
    let (rc, out, err) = run_in(&sc, &input, &["-t", "-W", "0", "-c", "40"]);
    assert_eq!(rc, 0, "stderr={err}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(!lines.is_empty());
    assert!(lines.iter().all(|l| text_width(l) <= 40), "out={out}");
}

#[test]
fn cjk_display_width_and_table_wrap() {
    let sc = ScratchCtx::new("column-1979-wcwidth-wrap");

    // CJK characters have display width 2, so "中文" (width 4) aligns with "abcd" (width 4).
    let (rc_cjk, out_cjk, err_cjk) = run_in(&sc, "中文 1\nabcd 2\n", &["-t"]);
    assert_eq!(rc_cjk, 0);
    assert_eq!(err_cjk, "");
    assert_eq!(out_cjk, "中文  1\nabcd  2\n");

    // Combining acute accent has width 0, so "e\u{0301}x" (width 2) aligns with "ab" (width 2).
    let (rc_comb, out_comb, err_comb) = run_in(&sc, "e\u{0301}x 1\nab 2\n", &["-t"]);
    assert_eq!(rc_comb, 0);
    assert_eq!(err_comb, "");
    assert_eq!(out_comb, "e\u{0301}x  1\nab  2\n");

    // -W shrinks the wrapped column to fit -c and wraps ASCII cells across continuation lines.
    let (rc_wrap, out_wrap, err_wrap) =
        run_in(&sc, "k1 abcdefghij\nk2 xy\n", &["-t", "-c", "8", "-W", "2"]);
    assert_eq!(rc_wrap, 0);
    assert_eq!(err_wrap, "");
    assert_eq!(out_wrap, "k1  abcd\n    efgh\n    ij\nk2  xy\n");

    // -W wraps CJK cells on display-width char boundaries without corrupting UTF-8.
    let (rc_cjk_wrap, out_cjk_wrap, err_cjk_wrap) =
        run_in(&sc, "a 中文测试\n", &["-t", "-c", "8", "-W", "2"]);
    assert_eq!(rc_cjk_wrap, 0);
    assert_eq!(err_cjk_wrap, "");
    assert_eq!(out_cjk_wrap, "a  中文\n   测试\n");

    // Zero-width combining mark alone in -x still emits its trailing newline.
    let (rc_zw, out_zw, err_zw) = run_in(&sc, "\u{0301}\n", &["-x", "-c", "8"]);
    assert_eq!(rc_zw, 0);
    assert_eq!(err_zw, "");
    assert_eq!(out_zw, "\u{0301}\n");

    // Wrapping column keeps at least its widest character's display width (CJK = 2).
    let (rc_minw, out_minw, err_minw) =
        run_in(&sc, "abcd 中文\n", &["-t", "-W", "0", "-c", "5"]);
    assert_eq!(rc_minw, 0);
    assert_eq!(err_minw, "");
    assert_eq!(out_minw, "a  中\nb  文\nc  \nd  \n");

    // Wrap-only column preserves heading width so headings stay aligned with body columns.
    let (rc_hdr, out_hdr, err_hdr) = run_in(
        &sc,
        "abcd x\n",
        &["-t", "-N", "Name,V", "-W", "1", "-c", "4"],
    );
    assert_eq!(rc_hdr, 0);
    assert_eq!(err_hdr, "");
    assert_eq!(out_hdr, "Name  V\nabcd  x\n");
}

#[test]
fn hidden_headings_keep_their_layout_width() {
    let sc = ScratchCtx::new("column-2262");
    // util-linux 2.39.3: -d suppresses the heading row, not the name width.
    for (names, limit, expected) in [
        ("A,B", "30", "x  abcdefgh\n"),
        ("LONGHEADERNAME,B", "30", "x               abcdefgh\n"),
        ("LONGHEADERNAME,B", "12", "x               abcdefgh\n"),
        (
            "LONGHEADERNAME,B",
            "20",
            "x               abcd\n                efgh\n",
        ),
    ] {
        let (rc, out, err) = run_in(
            &sc,
            "x abcdefgh\n",
            &["-t", "-d", "-N", names, "-W", "2", "-c", limit],
        );
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        assert_eq!(out, expected, "{names} -c {limit}");
    }
}

#[test]
fn one_cell_hidden_names_keep_wrapping_below_minimum_width() {
    let sc = ScratchCtx::new("column-2262-minimum");
    // Three cells cannot fit two one-cell fields and the separator.
    // Keep the four-cell layout instead of abandoning wrapping.
    for limit in ["3", "4"] {
        let (rc, out, err) = run_in(
            &sc,
            "x abcdefghij\n",
            &["-t", "-d", "-N", "A,B", "-W", "2", "-c", limit],
        );
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        assert_eq!(
            out,
            "x  a\n   b\n   c\n   d\n   e\n   f\n   g\n   h\n   i\n   j\n"
        );
    }
}

#[test]
fn equal_wrap_profiles_keep_the_rightmost_reduction() {
    let sc = ScratchCtx::new("column-tied-profiles");
    for (data, args, expected) in [
        (
            "aaaaaaaaaa bbbbbbbbbb\n",
            &["-t", "-N", "A,B", "-d", "-W", "0", "-c", "19"][..],
            "aaaaaaaaaa  bbbbbbb\n            bbb\n",
        ),
        (
            "aaaaaaaaaa bbbbbbbbbb\naa bb\n",
            &["-t", "-W", "0", "-c", "19"][..],
            "aaaaaaaaaa  bbbbbbb\n            bbb\naa          bb\n",
        ),
        (
            "aaaaaaaaaa bbbbbbbbbb xx\n",
            &["-t", "-W", "1,2", "-c", "23"][..],
            "aaaaaaaaaa  bbbbbbb  xx\n            bbb      \n",
        ),
        (
            "aaaaaaaaaa bbbbbbbbbb x\n",
            &["-t", "-W", "1,2", "-c", "22"][..],
            "aaaaaaaaaa  bbbbbbb  x\n            bbb      \n",
        ),
    ] {
        let (rc, out, err) = run_in(&sc, data, args);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(err, "");
        assert_eq!(out, expected, "{args:?}");
    }
}

#[test]
fn equal_wrap_widths_follow_util_linux_2393() {
    let sc = ScratchCtx::new("column-2262-tie");
    // -W 0 selects both columns. With three cells of excess the
    // entire first reduction goes to the rightmost column.
    for (limit, expected) in [
        ("18", "aaaaaaaaa  bbbbbbb\na          bbb\n"),
        ("19", "aaaaaaaaaa  bbbbbbb\n            bbb\n"),
        ("20", "aaaaaaaaaa  bbbbbbbb\n            bb\n"),
        ("21", "aaaaaaaaaa  bbbbbbbbb\n            b\n"),
        ("22", "aaaaaaaaaa  bbbbbbbbbb\n"),
    ] {
        let (rc, out, err) = run_in(
            &sc,
            "aaaaaaaaaa bbbbbbbbbb\n",
            &["-t", "-W", "0", "-c", limit],
        );
        assert_eq!(rc, 0, "{err}");
        assert_eq!(err, "");
        assert_eq!(out, expected, "-c {limit}");
    }
    // Three columns, with a partial reduction in the second round.
    let (rc, out, err) = run_in(
        &sc,
        "aaaaaaaaaa bbbbbbbbbb cccccccccc\n",
        &["-t", "-W", "1,2,3", "-c", "28"],
    );
    assert_eq!(rc, 0, "{err}");
    assert_eq!(err, "");
    assert_eq!(
        out,
        "aaaaaaaaa  bbbbbbbbb  cccccc\na          b          cccc\n"
    );

    // Once the last column hits its floor, the next reduction moves left.
    let (rc, out, err) = run_in(&sc, "aaa bbb ccc\n", &["-t", "-W", "0", "-c", "10"]);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(err, "");
    assert_eq!(out, "aaa  bb  c\n     b   c\n         c\n");
}

#[test]
fn table_maxout_distributes_remainder_from_the_right() {
    let sc = ScratchCtx::new("column-maxout-remainder");
    let (rc, out, err) = run_in(&sc, "a b\n", &["-t", "-m", "-c", "9"]);
    assert_eq!(rc, 0);
    assert_eq!(err, "");
    assert_eq!(out, "a    b   \n");

    let (rc, out, err) = run_in(&sc, "a b c\n", &["-t", "-m", "-c", "12"]);
    assert_eq!(rc, 0);
    assert_eq!(err, "");
    assert_eq!(out, "a   b    c  \n");
}

#[test]
fn table_maxout_pads_fitted_and_wrapped_rows() {
    let sc = ScratchCtx::new("column-maxout-fit");
    let check = |args: &[&str], expected: &str| {
        let (rc, out, err) = run_in(&sc, "1 a\n2 bbb\n", args);
        assert_eq!((rc, err), (0, String::new()), "{args:?}");
        assert_eq!(out, expected, "{args:?}");
    };
    for width in ["6", "0", "unlimited"] {
        check(&["-t", "-m", "-c", width], "1  a  \n2  bbb\n");
    }
    check(
        &["-t", "--table-maxout", "-c", "5", "-W", "2"],
        "1  a \n2  bb\n   b \n",
    );
    check(&["-t", "-m", "-c", "5", "-T", "2"], "1  a \n2  bb\n");
    check(&["-t", "-c", "6"], "1  a\n2  bbb\n");
    check(&["-t", "-m", "-c", "6", "-R", "2"], "1    a\n2  bbb\n");

    let (rc, out, err) = run_in(
        &sc,
        "a bbb\n\nx y\n",
        &["-t", "-m", "-c", "10", "-o", "|", "-L"],
    );
    assert_eq!((rc, err), (0, String::new()));
    assert_eq!(out, "a  |bbb   \n   |      \nx  |y     \n");
}

#[test]
fn table_maxout_fills_available_width() {
    let sc = ScratchCtx::new("column-1979-maxout");

    // Two visible columns with default 2-space separator: base width = 1 + 2 + 1 = 4.
    // With -c 10 and -m, extra = 6 -> +3 to each column (widths = 4, 4).
    let (rc, out, err) = run_in(&sc, "a b\n", &["-t", "-m", "-c", "10"]);
    assert_eq!(rc, 0);
    assert_eq!(err, "");
    assert_eq!(out, "a     b   \n");

    // Single visible column still receives maxout padding.
    let (rc1, out1, err1) = run_in(&sc, "a\n", &["-t", "-m", "-c", "10"]);
    assert_eq!(rc1, 0);
    assert_eq!(err1, "");
    assert_eq!(out1, "a         \n");

    // The second column receives the extra cell before right alignment.
    let (rc2, out2, err2) = run_in(
        &sc,
        "a b\n",
        &["-t", "--table-maxout", "-R", "2", "-c", "9"],
    );
    assert_eq!(rc2, 0);
    assert_eq!(err2, "");
    assert_eq!(out2, "a       b\n");

    // When -c is smaller than natural width, -m does not override shrinking.
    let (rc3, out3, err3) = run_in(&sc, "abcdef ghijkl\n", &["-t", "-m", "-c", "10"]);
    assert_eq!(rc3, 0);
    assert_eq!(err3, "");
    assert_eq!(out3, "abcdef  ghijkl\n");

    // libsmartcols measures separators without expanding tab stops.
    let (rc4, out4, err4) = run_in(&sc, "a b\n", &["-t", "-m", "-c", "10", "-o", "\t"]);
    assert_eq!(rc4, 0);
    assert_eq!(err4, "");
    assert_eq!(out4, "a    \tb    \n");

    // Do not pad the final column when the table cannot fit.
    let (rc5, out5, err5) = run_in(&sc, "a abcdefgh\nb x\n", &["-t", "-m", "-c", "3"]);
    assert_eq!(rc5, 0);
    assert_eq!(err5, "");
    assert_eq!(out5, "a  abcdefgh\nb  x\n");
}

#[test]
fn header_repeat_alone_preserves_default_columnation() {
    let sc = ScratchCtx::new("column-header-repeat-alone");
    for flag in ["-e", "--table-header-repeat"] {
        let (rc, out, err) = run_in(&sc, "a b\nc d\ne f\n", &[flag]);
        assert_eq!(rc, 0, "{flag}: {err}");
        assert_eq!(out, "a b\tc d\te f\n");
        assert_eq!(err, "");
    }
    let (rc, _, err) = run_in(&sc, "", &["-e", "-N", "A,B"]);
    assert_eq!(rc, 1);
    assert!(err.contains("option --table required for all --table-*"));
}

#[test]
fn table_header_repeat_repeats_per_page() {
    let mut sc = ScratchCtx::new("column-header-repeat");
    sc.env.set("LINES", "3");
    let (rc, out, err) = run_in(&sc, "1 a\n2 b\n3 c\n4 d\n", &["-t", "-e", "-N", "ID,VAL"]);
    assert_eq!(rc, 0);
    assert_eq!(err, "");
    assert_eq!(out, "ID  VAL\n1   a\n2   b\n3   c\nID  VAL\n4   d\n");

    // util-linux 2.39.3 libsmartcols/src/print.c advances termlines_used
    // on record and wrap boundaries, not within a literal separator.
    // Confirm both sides of the boundary (also verified on 2.41.5).
    let mut sc = ScratchCtx::new("column-repeat-separator");
    sc.env.set("LINES", "4");
    let (rc_nl, out_nl, err_nl) = run_in(
        &sc,
        "1 2\n3 4\n5 6\n7 8\n9 0\n",
        &["-t", "-e", "-N", "A,B", "-o", "\n"],
    );
    assert_eq!(rc_nl, 0);
    assert_eq!(err_nl, "");
    assert_eq!(out_nl, "A\nB\n1\n2\n3\n4\n5\n6\n7\n8\nA\nB\n9\n0\n");

    let mut sc = ScratchCtx::new("column-repeat-pipe");
    sc.env.set("LINES", "2");
    let (rc_pipe, out_pipe, err_pipe) =
        run_in(&sc, "1\n2\n3\n", &["-t", "-e", "-N", "N", "-c", "0"]);
    assert_eq!(rc_pipe, 0);
    assert_eq!(err_pipe, "");
    assert_eq!(out_pipe, "N\n1\n2\n3\n");

    // A wrapped row fills the page before the next record.
    let mut sc = ScratchCtx::new("column-repeat-wrap");
    sc.env.set("LINES", "3");
    let (rc_tall, out_tall, err_tall) = run_in(
        &sc,
        "abc\nd\n",
        &["-t", "-e", "-N", "A", "-W", "1", "-c", "1"],
    );
    assert_eq!(rc_tall, 0);
    assert_eq!(err_tall, "");
    assert_eq!(out_tall, "A\na\nb\nc\nA\nd\n");
}
