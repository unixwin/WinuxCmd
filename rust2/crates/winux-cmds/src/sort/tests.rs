use std::ffi::OsString;
use winux_core::test_support::{MemIo, ScratchCtx};

#[cfg(windows)]
#[test]
fn whole_line_en_us_collation_and_precedence() {
    let input = "apple\nBanana\nbanana\nÄpfel\nárvore\n中文行\n日本語\nzebra\n10\n2\n_under\n";
    let expected = "10\n2\nÄpfel\napple\nárvore\nbanana\nBanana\n_under\nzebra\n中文行\n日本語\n";
    let check = |all: &str, collate: &str, args: &[&str], data: &str| {
        let mut sc = ScratchCtx::new("sort-collate");
        sc.env.set("LC_ALL", all);
        sc.env.set("LC_COLLATE", collate);
        sc.env.set("LANG", "en_US.UTF-8");
        let mut io = MemIo::new(data);
        let args: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = super::sort_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(io.err(), "");
        (rc, io.out())
    };
    for args in [&[][..], &["-f"]] {
        assert_eq!(check("en_US.UTF-8", "C", args, input), (0, expected.into()));
        assert_eq!(check("", "en_US.utf8", args, input), (0, expected.into()));
        assert_eq!(check("", "", args, input), (0, expected.into()));
    }
    // GNU 9.4 en_US: symbols break whole-line ties after letters and case.
    let marks = "ab\na_b\na/b\na.b\na-b\na+b\na!b\na b\n";
    let by_mark = "a b\na!b\na+b\na-b\na.b\na/b\na_b\nab\n";
    for args in [&[][..], &["-f"], &["-fu"]] {
        assert_eq!(check("en_US.UTF-8", "C", args, marks), (0, by_mark.into()));
    }
    assert_eq!(check("", "", &["-C"], by_mark).0, 0);
    assert_eq!(check("", "", &["-C"], "a-b\na b\n").0, 1);
    assert_eq!(
        check("", "en_US.utf8", &["-fu"], "A-b\na b\na-b\nab\n"),
        (0, "a b\nA-b\nab\n".into())
    );
    assert_eq!(check("", "", &["-C"], expected).0, 0);
    assert_eq!(check("", "", &["-C"], input).0, 1);
    for loc in ["C", "POSIX", "C.UTF-8"] {
        assert_eq!(
            check(loc, "en_US.UTF-8", &[], "a\nB\n"),
            (0, "B\na\n".into())
        );
    }
}

#[cfg(windows)]
#[test]
fn en_us_merge_keeps_the_order_of_individually_sorted_inputs() {
    let mut sc = ScratchCtx::new("sort-merge-collate");
    sc.env.set("LC_ALL", "en_US.UTF-8");
    std::fs::write(sc.path("first"), "a b\na-b\n").unwrap();
    std::fs::write(sc.path("second"), "a-b\né\n").unwrap();
    let check = |args: &[&str], input: &str, expected: &str| {
        let mut io = MemIo::new(input);
        let args = winux_core::test_support::os(args);
        let rc = super::sort_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!((rc, io.err()), (0, String::new()), "{args:?}");
        assert_eq!(io.out(), expected, "{args:?}");
    };
    for file in ["first", "second"] {
        check(&["-Cu", file], "", "");
    }
    let expected = "a b\na-b\né\n";
    for option in ["-mu", "-u", "-fmu"] {
        check(&[option, "first", "second"], "", expected);
    }
    check(&["-Cu"], expected, "");
    check(&[], "ab!\nab\na-b\né\n", "a-b\nab\nab!\né\n");
}

#[cfg(windows)]
#[test]
fn en_us_merge_with_non_text_bytes_keeps_earlier_inputs_sorted() {
    let mut sc = ScratchCtx::new("sort-merge-bytes");
    sc.env.set("LC_ALL", "en_US.UTF-8");
    let check = |args: &[&str], data: &[u8], expected: &[u8]| {
        let mut io = MemIo::new("");
        io.input = std::io::Cursor::new(data.to_vec());
        let args = winux_core::test_support::os(args);
        let rc = super::sort_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!((rc, io.err()), (0, String::new()), "{args:?}");
        assert_eq!(io.output, expected, "{args:?}");
    };
    std::fs::write(sc.path("first"), b"apple\nZebra\n").unwrap();
    for second in [b"Zebra\nzz\xff\n".as_slice(), b"Zebra\nzz\0x\n"] {
        std::fs::write(sc.path("second"), second).unwrap();
        for file in ["first", "second"] {
            check(&["-Cu", file], b"", b"");
        }
        let expected = [b"apple\n".as_slice(), second].concat();
        for option in ["-mu", "-u", "-fmu"] {
            check(&[option, "first", "second"], b"", &expected);
        }
        check(&["-Cu"], &expected, b"");
    }
    check(&["-f"], b"b\0z\nB\0a\nB\n", b"B\nB\0a\nb\0z\n");
    check(
        &["-u"],
        b"Zebra\nb\xff\nb\0x\napple\n\xff\na\xffz\n",
        b"\xff\napple\na\xffz\nb\0x\nb\xff\nZebra\n",
    );
}

#[cfg(windows)]
#[test]
fn en_us_currency_precedes_internal_separators() {
    let mut sc = ScratchCtx::new("sort-currency");
    sc.env.set("LC_ALL", "en_US.UTF-8");
    for flag in ["-u", "-fu"] {
        let mut io = MemIo::new("a+b\na€b\na b\na$b\na¥b\na£b\nab\na0\nab！\nab!\nab€\n！ab\n");
        let args = winux_core::test_support::os(&[flag]);
        let rc = super::sort_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!((rc, io.err()), (0, String::new()));
        assert_eq!(
            io.out(),
            "a$b\na£b\na¥b\na€b\na0\n！ab\na b\na+b\nab\nab!\nab！\nab€\n"
        );
    }
}

#[cfg(windows)]
#[test]
fn en_us_undefined_weights_keep_the_first_original_record() {
    let mut sc = ScratchCtx::new("sort-undefined");
    sc.env.set("LC_ALL", "en_US.UTF-8");
    let check = |args: &[&str], data: &[u8], status: u32, expected: &[u8]| {
        let mut io = MemIo::new("");
        io.input = std::io::Cursor::new(data.to_vec());
        let args = winux_core::test_support::os(args);
        let rc = super::sort_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!((rc, io.err()), (status, String::new()), "{args:?}");
        assert_eq!(io.output, expected, "{args:?}");
    };
    for pair in [
        b"\x01\n\xff\n".as_slice(),
        b"\xff\n\x01\n",
        b"z\x01a\nz\xffa\n",
        b"\xcd\xb8\x80\n\xff\xff\xff\n",
        b"\xee\x80\x80\n\xff\xff\xff\n",
        b"z\0\xff\nz\0\xfe\n",
    ] {
        check(&["-C"], pair, 0, b"");
        check(&["-Cu"], pair, 1, b"");
        check(&["-s"], pair, 0, pair);
        check(&["-u"], pair, 0, &pair[..pair.len() / 2]);
    }
    check(&["-fu"], b"Z\xff\nz\x80\nz\xfe\n", 0, b"Z\xff\n");
    check(
        &["-u"],
        b"z\x80\nz\x80\xff\nz\xff\n",
        0,
        b"z\x80\nz\x80\xff\n",
    );
    check(&["-u"], b"\xffx\nx\xff\n", 0, b"\xffx\nx\xff\n");
    std::fs::write(sc.path("left"), b"zz\xff\n").unwrap();
    std::fs::write(sc.path("right"), b"zz\x80\n").unwrap();
    check(&["-mu", "left", "right"], b"", 0, b"zz\xff\n");
    check(&["-mu", "right", "left"], b"", 0, b"zz\x80\n");
}

fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
    let mut io = MemIo::new(stdin);
    let sc = ScratchCtx::new("sort");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = super::sort_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn collate_precedence() {
    let mut sc = ScratchCtx::new("sort-locale");
    sc.env.set("LANG", "zh_CN.UTF-8");
    assert_eq!(super::collation_name(&sc.ctx()).as_deref(), Some("zh-CN"));
    sc.env.set("LC_COLLATE", "en_US.UTF-8");
    assert_eq!(super::collation_name(&sc.ctx()).as_deref(), Some("en-US"));
    sc.env.set("LC_ALL", "C.UTF-8");
    assert_eq!(super::collation_name(&sc.ctx()), None);
}

#[cfg(windows)]
#[test]
fn linguistic_sort_and_check() {
    let mut sc = ScratchCtx::new("sort-nls");
    sc.env.set("LC_COLLATE", "en_US.UTF-8");
    for args in [vec![], vec!["-f"], vec!["-k1,1"], vec!["-c"]] {
        let check = args.contains(&"-c");
        let mut io = MemIo::new("zebra\nÄpfel\n");
        let argv: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = super::sort_cmd(&argv, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, u32::from(check));
        if !check {
            assert_eq!(io.out(), "Äpfel\nzebra\n");
        }
    }
}

#[cfg(windows)]
#[test]
fn named_locale_bypasses_byte_prefix_ranking() {
    let mut sc = ScratchCtx::new("sort-nls-ranked");
    sc.env.set("LC_ALL", "en_US.UTF-8");
    // Enough distinct prefixes to activate the byte-ranking optimization in C.
    let mut input = String::from("zebra\n");
    for i in (0..64).rev() {
        input.push_str(&format!("Äpfel{i:02}\n"));
    }
    let mut io = MemIo::new(&input);
    let args = ["-k1,1"].map(OsString::from);
    assert_eq!(
        super::sort_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(),
        0
    );
    assert!(io.out().starts_with("Äpfel00\n"));
    assert!(io.out().ends_with("Äpfel63\nzebra\n"));
}

#[cfg(windows)]
#[test]
fn chinese_mixed_scripts_and_punctuation() {
    let mut sc = ScratchCtx::new("sort-zh-mixed");
    sc.env.set("LC_ALL", "zh_CN.UTF-8");
    for args in [vec![], vec![OsString::from("-f")]] {
        let mut io = MemIo::new(
            "apple\nBanana\nbanana\nÄpfel\nárvore\n中文行\n日本語\nzebra\n10\n2\n_under\n",
        );
        assert_eq!(
            super::sort_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(),
            0
        );
        assert_eq!(
            io.out(),
            "10\n2\n日本語\n中文行\nÄpfel\napple\nárvore\nbanana\nBanana\n_under\nzebra\n"
        );
    }
}

#[cfg(windows)]
#[test]
fn chinese_pinyin_collation_and_c_override() {
    let mut sc = ScratchCtx::new("sort-pinyin");
    sc.env.set("LC_COLLATE", "zh_CN.UTF-8");
    // U+4E2D precedes U+963F by code point. Pinyin orders a before zhong.
    for expected in ["阿\n中\n", "中\n阿\n"] {
        let mut io = MemIo::new("中\n阿\n");
        assert_eq!(super::sort_cmd(&[], &mut io.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(io.out(), expected);
        sc.env.set("LC_ALL", "C");
    }
}

fn run_files(args: &[&str], files: &[(&str, &str)], stdin: &str) -> (u32, String, String) {
    let sc = ScratchCtx::new("sortf");
    for (name, body) in files {
        std::fs::write(sc.path(name), body).unwrap();
    }
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = super::sort_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

fn expect(args: &[&str], stdin: &str, want: &str) {
    let (r, out, err) = run(args, stdin);
    assert_eq!(r, 0, "rc for {args:?} (stderr {err:?})");
    assert_eq!(out, want, "stdout for {args:?}");
}

#[test]
fn plain_key_prefix_ties() {
    let input = "z x abcdefg2\ny x abcdefg1\na x abcdefg1\nb x a\0\nc x a\nmissing\n";
    // Enough distinct prefixes to exercise the cached comparison.
    let extra: String = (0..128).map(|i| format!("d x {i:03}\n")).collect();
    let reversed: String = (0..128).rev().map(|i| format!("d x {i:03}\n")).collect();
    let input = &format!("{input}{extra}");
    expect(
        &["-k3,3"],
        input,
        &format!("missing\n{extra}c x a\nb x a\0\na x abcdefg1\ny x abcdefg1\nz x abcdefg2\n"),
    );
    expect(
        &["-s", "-k3,3r"],
        input,
        &format!("z x abcdefg2\ny x abcdefg1\na x abcdefg1\nb x a\0\nc x a\n{reversed}missing\n"),
    );
    expect(
        &["-u", "-k3,3"],
        input,
        &format!("missing\n{extra}c x a\nb x a\0\ny x abcdefg1\nz x abcdefg2\n"),
    );
    expect(&["-k3,2", "-s"], input, input);
}

// ---------- core default sort ----------

#[test]
fn default_byte_order() {
    expect(&[], "a b\na  c\nab\n", "a  c\na b\nab\n");
    expect(&[], "b\na\n", "a\nb\n");
    expect(&[], "", "");
    // missing trailing newline is supplied in output (probed p5)
    expect(&[], "b\na", "a\nb\n");
}

#[test]
fn reverse_stable_unique() {
    expect(&["-r"], "b\na\n", "b\na\n");
    // -u dedups whole lines (the key IS the line)
    expect(&["-u"], "b\na\nB\na\nc\n", "B\na\nb\nc\n");
    // -s without keys still sorts whole lines (there is no key run
    // to stabilize; the last resort is the only comparison)
    expect(&["-s"], "b 2\na 2\na 1\n", "a 1\na 2\nb 2\n");
    // with keys, -s keeps input order for equal keys (probed p2)
    expect(&["-s", "-k1,1"], "b 2\na 2\na 1\n", "a 2\na 1\nb 2\n");
}

// ---------- field syntax (probed p1) ----------

#[test]
fn key_field_ranges() {
    let inp = "a b\na  c\nab\n";
    expect(&["-k2"], inp, "ab\na  c\na b\n");
    expect(&["-k2,2"], inp, "ab\na  c\na b\n");
    expect(&["-k2b,2b"], inp, "ab\na b\na  c\n");
    expect(&["-k1"], inp, "a  c\na b\nab\n");
    // leading blanks kept in the field without b (probed p1)
    expect(&["-k1"], "  x y\nz w\n q  r\n", "  x y\n q  r\nz w\n");
    expect(&["-k1b"], "  x y\nz w\n q  r\n", " q  r\n  x y\nz w\n");
}

#[test]
fn key_char_positions() {
    expect(&["-k1.2"], "ab\naa\n", "aa\nab\n");
    // char position past field end -> empty key -> last resort
    expect(&["-k9,9"], "a\nb\n", "a\nb\n");
}

#[test]
fn tab_separator() {
    expect(&["-t:", "-k2n"], "a:2\na:10\nb:1\n", "b:1\na:2\na:10\n");
    expect(&["-t:", "-k2,2"], "a:2\na:10\nb:1\n", "b:1\na:10\na:2\n");
    // leading separator creates an empty first field with -t
    expect(&["-t:", "-k1"], "::a\nb::c\n", "::a\nb::c\n");
}

#[test]
fn key_errors() {
    let (r, _, err) = run(&["-k0"], "x\n");
    assert_eq!(r, 2);
    assert!(err.contains("field number is zero"));
    assert!(run(&["-k1.0"], "x\n")
        .2
        .contains("character offset is zero"));
    assert!(run(&["-k1,0"], "x\n").2.contains("field number is zero"));
    assert!(run(&["-k1x"], "x\n")
        .2
        .contains("stray character in field spec"));
    assert!(run(&["-k,"], "x\n")
        .2
        .contains("invalid count at start of ','"));
    assert!(run(&["-k-1"], "x\n")
        .2
        .contains("invalid count at start of '-1'"));
    // huge offsets clamp like GNU (probed p1: rc 0)
    expect(&["-k1.99999999999999999999"], "b\na\n", "a\nb\n");
    // plus sign accepted (xstrtoumax), probed p5
    expect(&["-k+1"], "x9\nx10\n", "x10\nx9\n");
    // leading whitespace tolerated (xstrtoumax), probed p4
    expect(&["-k 1"], "b\na\n", "a\nb\n");
}

#[test]
fn tab_errors() {
    assert!(run(&["-t", ""], "x\n").2.contains("empty tab"));
    assert_eq!(run(&["-t", ""], "x\n").0, 2);
    assert!(run(&["-txx"], "x\n").2.contains("multi-character tab 'xx'"));
    assert!(run(&["-t:", "-t,"], "x\n").2.contains("incompatible tabs"));
}

#[test]
fn obsolete_plus_pos() {
    expect(&["+0"], "5\n3\n", "3\n5\n");
    expect(&["+0n"], "x10\nx9\n", "x10\nx9\n");
    // +1 -1: empty key, last resort decides (probed p3)
    expect(&["+1", "-1"], "5 6\n3 4\n7\n", "3 4\n5 6\n7\n");
    // invalid +POS becomes a file -> cannot read rc 2
    let (r, _, err) = run(&["+0x"], "x\n");
    assert_eq!(r, 2);
    assert!(err.contains("cannot read: +0x:"));
    // bad -POS2 spec is fatal (probed p4)
    let (r, _, err) = run(&["+0", "-1x"], "a\n");
    assert_eq!(r, 2);
    assert!(err.contains("invalid field specification '-1x'"));
}

// ---------- numeric sorts ----------

#[test]
fn numeric_mixed() {
    expect(
        &["-n"],
        "10\n9\n100\n-1\n+5\n 7\n  3x\n\nabc\n",
        "-1\n\n+5\nabc\n  3x\n 7\n9\n10\n100\n",
    );
    expect(&["-n"], "1.5\n1.\n.5\n-.5\n", "-.5\n.5\n1.\n1.5\n");
    // '+' is not a sign for -n; '0x10' compares as 0 (probed p2)
    expect(&["-n"], "0x10\n2\n", "0x10\n2\n");
    // hex parses under -g (16 > 2)
    expect(&["-g"], "0x10\n2\n", "2\n0x10\n");
    // scientific: -n sees 1, -g sees 100
    expect(&["-n"], "1e2\n99\n", "1e2\n99\n");
    expect(&["-g"], "1e2\n99\n", "99\n1e2\n");
}

#[test]
fn numeric_key_fields() {
    expect(&["-t:", "-k2n"], "a:2\na:10\nb:1\n", "b:1\na:2\na:10\n");
    // blanks skipped before the number (probed p2 " 7" position)
    expect(&["-n"], " 7\n3\n", "3\n 7\n");
}

#[test]
fn general_numeric_nan_inf() {
    expect(
        &["-g"],
        "NaN\n1\nnan\n-inf\ninf\n",
        "NaN\nnan\n-inf\n1\ninf\n",
    );
    // conversion errors sort first
    expect(&["-g"], "abc\n2\n", "abc\n2\n");
    expect(&["-g"], "abc\nxyz\n", "abc\nxyz\n");
}

#[test]
fn human_numeric() {
    // suffix order dominates: 2000 < 1K < 999M < 1G; negatives first;
    // Y/R/Q top out (probed p2)
    expect(
        &["-h"],
        "1K\n2000\n999M\n1G\n1023K\n-1M\n1R\n1Q\n1Y\n",
        "-1M\n2000\n1K\n1023K\n999M\n1G\n1Y\n1R\n1Q\n",
    );
    expect(&["-h"], " 2K\n1.5M\n", " 2K\n1.5M\n");
}

// ---------- month sort ----------

#[test]
fn month_sort() {
    // unknown keys all 0, last resort byte order among them
    expect(
        &["-M"],
        "dec\nJan\nJANX\napril\nmar\nfoooo\n\nmar\n",
        "\nfoooo\nJANX\nJan\nmar\nmar\napril\ndec\n",
    );
    // prefix matching: JUNE matches JUN
    expect(&["-M"], "JUNE\nmay\njuly\n", "may\nJUNE\njuly\n");
}

// ---------- dictionary / fold / nonprinting ----------

#[test]
fn dictionary_fold_ignore() {
    expect(&["-d"], "a1\nA2\nB!\nb\n", "A2\nB!\na1\nb\n");
    // fold: keys tie (A/a fold to A), last resort is raw byte order
    expect(&["-f"], "b\nA\na\nB\n", "A\na\nB\nb\n");
    expect(&["-i"], "ab\x01\naab\n", "aab\nab\x01\n");
    expect(&["-df"], "A!\na\n", "A!\na\n");
    // -nd incompatible (probed p4)
    assert_eq!(run(&["-nd"], "x\n").0, 2);
    assert!(run(&["-nd"], "x\n")
        .2
        .contains("options '-dn' are incompatible"));
    // -k1n -k2M is fine (per-key check), probed p4
    expect(&["-k1n", "-k2M"], "a b\n", "a b\n");
}

// ---------- random / version ----------

#[test]
fn random_sort_groups_keys() {
    // deterministic: same input twice -> same output
    let (r1, o1, _) = run(&["-R"], "b\na\na\nc\n");
    let (r2, o2, _) = run(&["-R"], "b\na\na\nc\n");
    assert_eq!(r1, 0);
    assert_eq!(r2, 0);
    assert_eq!(o1, o2);
    // identical keys adjacent in the output (hash order is free)
    let mut in_a = false;
    let mut a_block_done = false;
    let mut ok = true;
    for line in o1
        .as_bytes()
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
    {
        if line == b"a" {
            if a_block_done {
                ok = false;
            }
            in_a = true;
        } else if in_a {
            a_block_done = true;
        }
    }
    assert!(ok, "identical keys not grouped: {o1:?}");
}

#[test]
fn version_sort() {
    expect(&["-V"], "a5\na1\na10\na2\n", "a1\na2\na5\na10\n");
    // Debian ~ rule: 1.0~ < 1.0 (probed WSL 9.4)
    expect(&["-V"], "1.0~\n1.0\n", "1.0~\n1.0\n");
}

// ---------- global inheritance ----------

#[test]
fn global_flag_inheritance() {
    // -n global: whole line is one numeric key
    expect(&["-n"], "5\n10\n", "5\n10\n");
    // global -b applies to a plain key
    expect(&["-b", "-k1"], "  a\na\n", "  a\na\n");
    // a key with flags does NOT inherit (GNU gotcha): -k2f ignores -n
    // and -b alike
    expect(&["-n", "-k2f"], "a B\nb a\n", "b a\na B\n");
    // -n inherited into a default key (field 1 = "a" for both: key
    // tie, last resort byte order, probed p6)
    expect(&["-n", "-k1,1"], "a 10\na 9\n", "a 10\na 9\n");
    // numeric inheritance decides when the key carries the number
    expect(&["-n", "-k1"], "10 a\n9 b\n", "9 b\n10 a\n");
}

// ---------- merge ----------

#[test]
fn merge_mode() {
    let (r, out, err) = run_files(
        &["-m", "m1", "m2"],
        &[("m1", "1\n3\n5\n"), ("m2", "2\n4\n6\n")],
        "",
    );
    assert_eq!(r, 0, "{err}");
    assert_eq!(out, "1\n2\n3\n4\n5\n6\n");
    // stable across files on ties
    let (r, out, _) = run_files(
        &["-m", "m1", "m2"],
        &[("m1", "a 1\nb 2\n"), ("m2", "a 0\nb 1\n")],
        "",
    );
    assert_eq!(r, 0);
    assert_eq!(out, "a 0\na 1\nb 1\nb 2\n");
    // merge with -u
    let (r, out, _) = run_files(
        &["-m", "-u", "m1", "m2"],
        &[("m1", "1\n1\n3\n"), ("m2", "1\n2\n")],
        "",
    );
    assert_eq!(r, 0);
    assert_eq!(out, "1\n2\n3\n");
    // stdin participates via "-"
    let (r, out, _) = run_files(&["-m", "-"], &[], "0\n9\n");
    assert_eq!(r, 0);
    assert_eq!(out, "0\n9\n");
}

// ---------- check mode ----------

#[test]
fn check_modes() {
    let (r, out, err) = run_files(&["-c", "ck"], &[("ck", "a\nb\nc\n")], "");
    assert_eq!(r, 0, "{err}");
    assert_eq!(out, "");
    let (r, _, err) = run_files(&["-c", "ck"], &[("ck", "a\nc\nb\n")], "");
    assert_eq!(r, 1);
    assert_eq!(err, "sort: ck:3: disorder: b\n");
    // -C is silent
    let (r, _, err) = run_files(&["-C", "ck"], &[("ck", "a\nc\nb\n")], "");
    assert_eq!(r, 1);
    assert_eq!(err, "");
    // duplicate keys fail with -u (probed p2)
    let (r, _, err) = run_files(&["-c", "-u", "ck"], &[("ck", "a\na\n")], "");
    assert_eq!(r, 1);
    assert_eq!(err, "sort: ck:2: disorder: a\n");
    // missing trailing eol still reported with eol appended (probed p5)
    let (r, _, err) = run_files(&["-c", "ck"], &[("ck", "b\na")], "");
    assert_eq!(r, 1);
    assert_eq!(err, "sort: ck:2: disorder: a\n");
    // -s: key-equal lines are fine
    let (r, _, _) = run_files(&["-c", "-s", "-k1,1", "ck"], &[("ck", "a 2\na 1\nb\n")], "");
    assert_eq!(r, 0);
    // -r checks descending order
    let (r, _, _) = run_files(&["-c", "-r", "ck"], &[("ck", "c\nb\na\n")], "");
    assert_eq!(r, 0);
    let (r, _, _) = run_files(&["-c", "-r", "ck"], &[("ck", "c\na\nb\n")], "");
    assert_eq!(r, 1);
    // stdin named "-"
    let (r, _, err) = run(&["-c"], "b\na\n");
    assert_eq!(r, 1);
    assert_eq!(err, "sort: -:2: disorder: a\n");
}

#[test]
fn check_usage_errors() {
    // second operand rejected
    let (r, _, err) = run_files(&["-c", "c1", "c2"], &[("c1", "a\n"), ("c2", "a\n")], "");
    assert_eq!(r, 2);
    assert!(err.contains("extra operand 'c2' not allowed with -c"));
    // -c -o incompatible
    let (r, _, err) = run_files(&["-c", "-o", "out", "c1"], &[("c1", "a\n")], "");
    assert_eq!(r, 2);
    assert!(err.contains("options '-co' are incompatible"));
    // -cC incompatible
    assert!(run(&["-cC"], "x\n")
        .2
        .contains("options '-cC' are incompatible"));
    assert_eq!(run(&["-cc"], "a\n").0, 0);
    // missing file: open failed (probed p5)
    let (r, _, err) = run(&["-c", "nosuchfile"], "");
    assert_eq!(r, 2);
    assert!(err.contains("open failed: nosuchfile: No such file or directory"));
}

#[test]
fn check_extra_operand_wording() {
    // GNU wording covered by the -c usage test above; here the -c -m
    // combination still checks (probed p4: rc 0 for sorted input)
    let (r, _, _) = run_files(&["-c", "-m", "ck"], &[("ck", "a\nb\n")], "");
    assert_eq!(r, 0);
}

// ---------- input / output plumbing ----------

#[test]
fn multiple_inputs_concatenate() {
    let (r, out, err) = run_files(&["f1", "f2"], &[("f1", "b\n"), ("f2", "a\n")], "");
    assert_eq!(r, 0, "{err}");
    assert_eq!(out, "a\nb\n");
    // first file without trailing eol: the fixup lands between files
    let (r, out, _) = run_files(&["f1", "f2"], &[("f1", "b"), ("f2", "a\n")], "");
    assert_eq!(r, 0);
    assert_eq!(out, "a\nb\n");
    // -o in-place is safe (all reads happen before the write)
    let sc = ScratchCtx::new("sorto");
    std::fs::write(sc.path("io1"), "b\na\n").unwrap();
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["-o", "io1", "io1"].iter().map(Into::into).collect();
    let r = super::sort_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(r, 0);
    assert_eq!(std::fs::read_to_string(sc.path("io1")).unwrap(), "a\nb\n");
}

#[test]
fn cannot_read_open_failed() {
    let (r, _, err) = run(&["nosuchfile"], "");
    assert_eq!(r, 2);
    assert!(err.contains("cannot read: nosuchfile: No such file or directory"));
    // directory operand dies at the read like GNU (probed p4)
    let sc = ScratchCtx::new("sortd");
    std::fs::create_dir(sc.path("sdir")).unwrap();
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["sdir"].iter().map(Into::into).collect();
    let r = super::sort_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(r, 2);
    assert_eq!(io.err(), "sort: read failed: sdir: Is a directory\n");
}

#[test]
fn zero_terminated() {
    expect(&["-z"], "b\0a\0", "a\0b\0");
    expect(&["-z"], "b\0a", "a\0b\0");
}

// ---------- option surface ----------

#[test]
fn help_version_surface() {
    let (r, out, err) = run(&["--help"], "");
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert!(out.starts_with("Usage: sort [OPTION]... [FILE]...\n"));
    assert!(out.ends_with("info '(coreutils) sort invocation'\n"));
    let (r, out, _) = run(&["--version"], "");
    assert_eq!(r, 0);
    assert!(out.starts_with("sort (GNU coreutils) 9.4\n"));
    assert!(out.ends_with("Written by Mike Haertel and Paul Eggert.\n"));
}

#[test]
fn unknown_options() {
    let (r, _, err) = run(&["--bogus"], "");
    assert_eq!(r, 2);
    assert!(err.contains("unrecognized option '--bogus'"));
    assert!(err.contains("Try 'sort --help' for more information."));
    let (r, _, err) = run(&["-Q"], "");
    assert_eq!(r, 2);
    assert!(err.contains("invalid option -- 'Q'"));
    // ambiguous abbreviation lists the possibilities (probed p4)
    let (_, _, err) = run(&["--c"], "");
    assert!(
        err.contains("option '--c' is ambiguous; possibilities: '--check' '--compress-program'")
    );
}

#[test]
fn sort_word_and_check_word() {
    expect(&["--sort=numeric"], "10\n9\n", "9\n10\n");
    expect(&["--sort=num"], "10\n9\n", "9\n10\n"); // prefix match
    expect(&["--sort=month"], "dec\njan\n", "jan\ndec\n");
    let (r, _, err) = run(&["--sort=bogus"], "x\n");
    assert_eq!(r, 1);
    assert!(err.contains("invalid argument 'bogus' for '--sort'"));
    assert!(err.contains("Valid arguments are:"));
    // --check with word argument
    let (r, _, _) = run_files(&["--check=silent", "ck"], &[("ck", "b\na\n")], "");
    assert_eq!(r, 1);
    let (r, _, err) = run_files(&["--check=diagnose-first", "ck"], &[("ck", "b\na\n")], "");
    assert_eq!(r, 1);
    assert!(err.contains("disorder"));
    // bare --check does not eat the next operand (the file is checked)
    let (r, _, err) = run_files(&["--check", "ck"], &[("ck", "b\na\n")], "");
    assert_eq!(r, 1);
    assert!(err.contains("disorder"));
    let (r, _, err) = run(&["--check=bogus"], "");
    assert_eq!(r, 1);
    assert!(err.contains("invalid argument 'bogus' for '--check'"));
    // empty prefix is "ambiguous argument" (probed p5)
    let (r, _, err) = run(&["--check="], "");
    assert_eq!(r, 1);
    assert!(err.contains("ambiguous argument '' for '--check'"));
}

#[test]
fn buffer_size_and_parallel() {
    expect(&["-S100k"], "b\na\n", "a\nb\n");
    expect(&["-S0"], "b\na\n", "a\nb\n");
    let (r, _, err) = run(&["-Sx"], "x\n");
    assert_eq!(r, 2);
    assert!(err.contains("invalid -S argument 'x'"));
    let (r, _, err) = run(&["-S1X"], "x\n");
    assert_eq!(r, 2);
    assert!(err.contains("invalid suffix in -S argument '1X'"));
    let (r, _, err) = run(&["--parallel=0"], "x\n");
    assert_eq!(r, 2);
    assert!(err.contains("number in parallel must be nonzero"));
    // GNU's rlimit paths print no usage tail (probed p7)
    assert!(!err.contains("Try 'sort --help'"), "{err:?}");
    let (r, _, err) = run(&["--parallel=x"], "x\n");
    assert_eq!(r, 2);
    assert!(err.contains("invalid --parallel argument 'x'"));
    expect(&["--parallel=4"], "b\na\n", "a\nb\n");
    expect(&["-T", "nope-dir"], "b\na\n", "a\nb\n");
    let (r, _, err) = run(&["--batch-size=0"], "x\n");
    assert_eq!(r, 2);
    assert!(err.contains("minimum --batch-size argument is '2'"));
    assert!(!err.contains("Try 'sort --help'"), "{err:?}");
    // above the Windows rlimit analogue (3200 - 3)
    let (r, _, err) = run(&["--batch-size=99999"], "x\n");
    assert_eq!(r, 2);
    assert!(
        err.contains("--batch-size argument '99999' too large"),
        "{err:?}"
    );
    assert!(
        err.contains("maximum --batch-size argument with current rlimit is 3197"),
        "{err:?}"
    );
    // 3197 is accepted
    expect(&["--batch-size=3197"], "b\na\n", "a\nb\n");
}

#[test]
fn output_conflicts() {
    let (r, _, err) = run(&["-o", "a", "-o", "b"], "");
    assert_eq!(r, 2);
    assert!(err.contains("multiple output files specified"));
    // same name twice is fine
    let sc = ScratchCtx::new("sortoo");
    std::fs::write(sc.path("same"), "b\na\n").unwrap();
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["-o", "same", "-o", "same", "same"]
        .iter()
        .map(Into::into)
        .collect();
    let r = super::sort_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(r, 0);
    assert_eq!(std::fs::read_to_string(sc.path("same")).unwrap(), "a\nb\n");
}

#[test]
fn random_source_validation() {
    // a random key validates the source eagerly (probed p4)
    let (r, _, err) = run(&["-R", "--random-source=nope-rs"], "b\na\n");
    assert_eq!(r, 2);
    assert!(err.contains("open failed: nope-rs: No such file or directory"));
    // no random key: the source is never touched
    expect(&["--random-source=nope-rs"], "b\na\n", "a\nb\n");
}

#[test]
fn md5_vectors() {
    use super::{md5_seeded, Md5};
    let hex = |d: [u8; 16]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut h = Md5::new();
    h.update(b"");
    assert_eq!(hex(h.finalize()), "d41d8cd98f00b204e9800998ecf8427e");
    let mut h = Md5::new();
    h.update(b"abc");
    assert_eq!(hex(h.finalize()), "900150983cd24fb0d6963f7d28e17f72");
    // the seed is hashed first, exactly like sort.c's live ctx copy
    let seed = *b"0123456789abcdef";
    assert_eq!(
        hex(md5_seeded(&seed, b"")),
        "4032af8d61035123906e58e067140cc5"
    );
}

#[test]
fn random_source_seeds_gnu_md5_order() {
    // GNU 9.4, seed = first 16 bytes of "fixed random source\n"
    // (sort-probes/p2-random-source.out)
    let (r, out, err) = run_files(
        &["-R", "--random-source=seed.bin", "-k1,1", "r.txt"],
        &[
            ("seed.bin", "fixed random source\n"),
            ("r.txt", "alpha 1\nbravo 1\nalpha 2\ncharlie 1\nbravo 2\n"),
        ],
        "",
    );
    assert_eq!(r, 0, "{err:?}");
    assert_eq!(out, "bravo 1\nbravo 2\nalpha 1\nalpha 2\ncharlie 1\n");
    // the reverse comparison uses the same hash order
    let (r, out, err) = run_files(
        &[
            "--random-sort",
            "--random-source",
            "seed.bin",
            "-r",
            "r2.txt",
        ],
        &[
            ("seed.bin", "fixed random source\n"),
            ("r2.txt", "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\n"),
        ],
        "",
    );
    assert_eq!(r, 0, "{err:?}");
    assert_eq!(out, "delta\ncharlie\necho\nalpha\nfoxtrot\nbravo\n");
}

#[test]
fn random_source_short_file_is_eof() {
    // probed p2b: 15 bytes -> end of file, 16 bytes is enough
    let (r, _, err) = run_files(
        &["-R", "--random-source=seed.bin"],
        &[("seed.bin", "0123456789abcde")],
        "a\nb\n",
    );
    assert_eq!(r, 2);
    assert!(err.contains("sort: 'seed.bin': end of file"), "{err:?}");
    let (r, _, err) = run_files(
        &["-R", "--random-source=seed.bin"],
        &[("seed.bin", "0123456789abcdef")],
        "a\nb\n",
    );
    assert_eq!(r, 0, "{err:?}");
}

#[test]
fn y_solaris_quirk() {
    // -y100 attached / -y 100 detached: ignored
    expect(&["-y100"], "b\na\n", "a\nb\n");
    expect(&["-y", "100"], "b\na\n", "a\nb\n");
    // detached non-digits become a file operand (probed p4)
    let (r, _, err) = run(&["-y", "zz"], "b\na\n");
    assert_eq!(r, 2);
    assert!(err.contains("cannot read: zz"));
}

// ---------- comparator unit edges ----------

#[test]
fn numcompare_edges() {
    use super::strnumcmp;
    let c = |a: &str, b: &str| strnumcmp(a.as_bytes(), b.as_bytes()).signum();
    assert_eq!(c("10", "9"), 1);
    assert_eq!(c("9", "10"), -1);
    assert_eq!(c("1.5", "1.5"), 0);
    assert_eq!(c("1.5", "1.4"), 1);
    assert_eq!(c(".5", "1"), -1);
    assert_eq!(c("-2", "1"), -1);
    assert_eq!(c("-20", "-2"), -1); // longer run = smaller (negative)
    assert_eq!(c("-0", "abc"), 0); // both zero-valued
    assert_eq!(c("abc", "7"), -1); // non-number vs number
    assert_eq!(c("+5", "abc"), 0); // '+' is not a sign
    assert_eq!(c("007", "8"), -1);
    assert_eq!(c("1.", "1.5"), -1);
    assert_eq!(c("0.5", ".5"), 0);
}

#[test]
fn unit_order_edges() {
    use super::find_unit_order;
    assert_eq!(find_unit_order(b"2000"), 0);
    assert_eq!(find_unit_order(b"1K"), 1);
    assert_eq!(find_unit_order(b"-1M"), -2);
    assert_eq!(find_unit_order(b"1Q"), 10);
    assert_eq!(find_unit_order(b"abc"), 0); // no digit
    assert_eq!(find_unit_order(b"0"), 0);
    assert_eq!(find_unit_order(b"0.5"), 0); // max digit '0'
}

#[test]
fn month_table_edges() {
    use super::getmonth;
    assert_eq!(getmonth(b"jan"), 1);
    assert_eq!(getmonth(b"  DEC"), 12);
    assert_eq!(getmonth(b"JANX"), 1);
    assert_eq!(getmonth(b"JA"), 0); // needs the full 3 letters
    assert_eq!(getmonth(b""), 0);
    assert_eq!(getmonth(b"foo"), 0);
}

#[test]
fn version_compare_edges() {
    use super::filenvercmp;
    let c = |a: &str, b: &str| filenvercmp(a.as_bytes(), b.as_bytes());
    assert_eq!(c("a1", "a2"), -1);
    assert_eq!(c("a2", "a10"), -1);
    assert_eq!(c("", "x"), -1);
    assert_eq!(c("x", ""), 1);
    assert_eq!(c(".", "a"), -1);
    assert_eq!(c(".", ".."), -1);
    assert_eq!(c("..", ".a"), -1);
    assert_eq!(c("1.0~", "1.0"), -1); // Debian ~ rule
    assert_eq!(c("1.0", "1.0~"), 1);
}

#[test]
fn parse_keyspec_edges() {
    // -k1 == -k1.1 (the sword sentinel kicks in for both)
    expect(&["-k1.1"], "b\na\n", "a\nb\n");
    // -k2.1 starts at field 2's first byte (leading blank included)
    expect(&["-k2.1"], "a b\na c\n", "a b\na c\n");
}

// ---------- --files0-from (probed p1, GNU 9.4) ----------

#[test]
fn files0_from_names_replace_operands() {
    let sc = ScratchCtx::new("sortf0");
    std::fs::write(sc.path("a.txt"), "c\na\n").unwrap();
    std::fs::write(sc.path("b.txt"), "b\nd\n").unwrap();
    std::fs::write(sc.path("list.bin"), b"a.txt\0b.txt\0").unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let args: Vec<OsString> = ["--files0-from", "list.bin"]
        .iter()
        .map(Into::into)
        .collect();
    let r = super::sort_cmd(&args, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0, "stderr {:?}", io.err());
    assert_eq!(io.out(), "a\nb\nc\nd\n");
}

#[test]
fn files0_from_errors_match_gnu() {
    let sc = ScratchCtx::new("sortf0e");
    let ctx = sc.ctx();
    let mut run0 = |list: &[u8]| {
        std::fs::write(sc.path("l.bin"), list).unwrap();
        let mut io = MemIo::new("");
        let args: Vec<OsString> = ["--files0-from", "l.bin"].iter().map(Into::into).collect();
        let r = super::sort_cmd(&args, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    let (r, err) = run0(b"");
    assert_eq!(r, 2);
    assert!(err.contains("sort: no input from 'l.bin'"), "{err:?}");
    let (r, err) = run0(b"\0");
    assert_eq!(r, 2);
    assert!(
        err.contains("sort: l.bin:1: invalid zero-length file name"),
        "{err:?}"
    );
    let (r, err) = run0(b"a\0\0b\0");
    assert_eq!(r, 2);
    assert!(
        err.contains("sort: l.bin:2: invalid zero-length file name"),
        "{err:?}"
    );
    let (r, err) = run0(b"-\0");
    assert_eq!(r, 2);
    assert!(err.contains("no file name of '-' allowed"), "{err:?}");
    // a trailing name without the final NUL is still a name
    std::fs::write(sc.path("a.txt"), "b\na\n").unwrap();
    let (r, err) = run0(b"a.txt");
    assert_eq!(r, 0, "{err:?}");
}

// ---------- --debug annotation (probed p4b..p4f) ----------

#[test]
fn debug_annotates_keys_on_stdout() {
    let (r, out, err) = run(
        &["--debug", "-k2,2n"],
        "beta 10\nalpha 2\nalpha 1\nbeta 2\n",
    );
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "alpha 1\n      _\n_______\n\
         alpha 2\n      _\n_______\n\
         beta 2\n     _\n______\n\
         beta 10\n     __\n_______\n"
    );
    assert!(err.contains(super::DEBUG_HEADER), "{err:?}");
    assert!(
        err.contains("note numbers use '.' as a decimal point in this locale"),
        "{err:?}"
    );
    assert!(!err.contains("sort: debug"), "{err:?}");
}

#[test]
fn debug_plain_tab_and_no_match() {
    let (_, out, _) = run(&["--debug"], "a\tb\na b\n");
    assert_eq!(out, "a>b\n___\na b\n___\n");
    let (_, out, err) = run(&["--debug", "-k2,1"], "a b\nc d\n");
    assert_eq!(
        out,
        "a b\n ^ no match for key\n___\nc d\n ^ no match for key\n___\n"
    );
    assert!(
        err.contains("sort: key 1 has zero width and will be ignored"),
        "{err:?}"
    );
    let (_, out, err) = run(&["--debug", "-n"], "abc\nx9\n");
    assert_eq!(
        out,
        "abc\n^ no match for key\n___\nx9\n^ no match for key\n__\n"
    );
    assert!(err.contains("note numbers use"), "{err:?}");
}

#[test]
fn debug_unique_stable_drop_last_resort_line() {
    let (_, out, err) = run(&["--debug", "-u", "-k1,1"], "b 2\na 2\na 1\n");
    assert_eq!(out, "a 2\n_\nb 2\n_\n");
    assert!(
        err.contains("leading blanks are significant in key 1"),
        "{err:?}"
    );
    let (_, out, _) = run(&["--debug", "-s", "-k1,1"], "b 2\na 2\na 1\n");
    assert_eq!(out, "a 2\n_\na 1\n_\nb 2\n_\n");
}

#[test]
fn debug_month_and_general_underline_the_prefix() {
    let (_, out, _) = run(&["--debug", "-M"], "JANX\nzzz\nfeb\n");
    assert_eq!(
        out,
        "zzz\n^ no match for key\n___\nJANX\n___\n____\nfeb\n___\n___\n"
    );
    let (_, out, _) = run(&["--debug", "-g"], "1.5x\nabc\n2e3y\n");
    assert_eq!(
        out,
        "abc\n^ no match for key\n___\n1.5x\n___\n____\n2e3y\n___\n____\n"
    );
}

#[test]
fn debug_obsolescent_key_warning() {
    // GNU 9.4 (sort-probes/p8-traditional.sh): the +POS/-POS spelling is
    // echoed with its -k equivalent; char offsets never appear.
    let (_, _, err) = run(&["--debug", "+1", "-2"], "b 2\na 10\na 1\n");
    assert!(
        err.contains("obsolescent key '+1 -2' used; consider '-k 2,2' instead"),
        "{err:?}"
    );
    let (_, _, err) = run(&["--debug", "+0"], "b\na\n");
    assert!(
        err.contains("obsolescent key '+0' used; consider '-k 1' instead"),
        "{err:?}"
    );
    let (_, _, err) = run(&["--debug", "+1.2", "-2.3"], "a b c d\n1 2 3 4\n");
    assert!(
        err.contains("obsolescent key '+1 -3' used; consider '-k 2,3' instead"),
        "{err:?}"
    );
}

#[test]
fn debug_reverse_warnings() {
    let (_, out, err) = run(&["--debug", "-k1,1n", "-r"], "b 2\na 10\na 1\n");
    assert_eq!(
        out,
        "b 2\n^ no match for key\n___\na 10\n^ no match for key\n____\na 1\n^ no match for key\n___\n"
    );
    assert!(
        err.contains("option '-r' only applies to last-resort comparison"),
        "{err:?}"
    );
    let (_, _, err) = run(&["--debug", "-k1,1n", "-r", "-s"], "b 2\na 1\n");
    assert!(err.contains("option '-r' is ignored"), "{err:?}");
}

#[test]
fn posix_absolute_glob_operand_expands() {
    // #1973: under WINUX_SHELL_GLOB=native a drive-dialect pattern
    // expands; sort merges both matches into one sorted stream.
    let mut sc = ScratchCtx::new("sort-posix-glob");
    std::fs::write(sc.path("s1.txt"), "beta\n").unwrap();
    std::fs::write(sc.path("s2.txt"), "alpha\n").unwrap();
    sc.env.set("WINUX_SHELL_GLOB", "native");
    let pattern = format!("{}/s*.txt", sc.posix());
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = [pattern.as_str()].iter().map(Into::into).collect();
    let r = super::sort_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!((r, io.out().as_str()), (0, "alpha\nbeta\n"));
}

#[test]
fn unmatched_posix_glob_stays_literal() {
    let mut sc = ScratchCtx::new("sort-posix-nomatch");
    sc.env.set("WINUX_SHELL_GLOB", "native");
    let pattern = format!("{}/zz*.txt", sc.posix());
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = [pattern.as_str()].iter().map(Into::into).collect();
    let r = super::sort_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_ne!(r, 0);
    assert!(io.err().contains(&pattern), "{}", io.err());
}
