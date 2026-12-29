use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

#[test]
fn end_address_and_format_diagnostics() {
    let sc = ScratchCtx::new("hexdump-end");
    let mut io = MemIo::new("abc");
    let args = ["-e", r#"1/1 "%02x ""#, "-e", r#""%07_Ax""#].map(OsString::from);
    assert_eq!(hexdump_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
    assert_eq!(io.out(), "61 62 63 0000003");
    for (format, message) in [
        (r#""%q""#, "bad conversion character %q"),
        (r#"1/3 "%d""#, "bad byte count for conversion character d"),
        ("bad", "bad format {bad}"),
    ] {
        let mut io = MemIo::new("abc");
        let args = ["-e", format].map(OsString::from);
        assert_eq!(hexdump_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 1);
        assert_eq!(io.err(), format!("hexdump: {message}\n"));
    }
}

#[test]
fn canonical_and_format_string() {
    let sc = ScratchCtx::new("hexdump-basic");
    let ctx = sc.ctx();

    let mut io1 = MemIo::new("ABC");
    let args1 = vec![OsString::from("-C")];
    assert_eq!(hexdump_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
    assert!(io1.out().contains("00000000  41 42 43"));
    assert!(io1.out().contains("|ABC|"));
    assert!(io1.out().contains("00000003\n"));

    let mut io2 = MemIo::new("AB");
    let args2 = vec![OsString::from("-e"), OsString::from(r#"2/1 "%02x ""#)];
    assert_eq!(hexdump_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
    // util-linux 2.39.3 drops the trailing blank of a repeated unit's
    // last repetition: `printf AB | hexdump -e '2/1 "%02x "'` is
    // b"41 42" (probed), not "41 42 ".
    assert_eq!(io2.out(), "41 42");
}

#[test]
fn squeeze_skip_and_length() {
    let sc = ScratchCtx::new("hexdump-skip");
    let ctx = sc.ctx();

    let mut io = MemIo::new("0123456789");
    let args = vec![
        OsString::from("-s"),
        OsString::from("4"),
        OsString::from("-n"),
        OsString::from("2"),
        OsString::from("-C"),
    ];
    assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    assert!(io.out().contains("00000004  34 35"));
    assert!(io.out().contains("|45|"));
    assert!(io.out().contains("00000006\n"));
}

#[test]
fn explicit_zero_length_dumps_nothing_and_opens_no_operand() {
    // GNU util-linux 2.39: `hexdump -n 0` exits 0 with no output and
    // never opens an operand — probed `-n 0 nosuch`, `-n 0 dir` and
    // `-n 0 <writer-less fifo>` all rc 0 silent. The port used to treat
    // 0 as the absent default and slurp the whole stream (and routed a
    // fifo operand into the rendezvous, which blocks forever).
    let sc = ScratchCtx::new("hexdump-n0");
    let ctx = sc.ctx();
    let missing = sc.path("nosuch.bin");
    let args = vec![
        OsString::from("-n"),
        OsString::from("0"),
        missing.into_os_string(),
    ];
    let mut io = MemIo::new("");
    assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    assert_eq!(io.out(), "");
    assert_eq!(io.err(), "");
}

#[test]
fn stacked_modes_and_long_options() {
    // `-C -x` stacks both display formats per block, and the long
    // aliases resolve to the same handlers (probed util-linux 2.39.3).
    let sc = ScratchCtx::new("hexdump-stacked");
    let ctx = sc.ctx();
    let args = vec![OsString::from("--canonical"), OsString::from("-x")];
    let mut io = MemIo::new("abc");
    assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    let out = io.out();
    assert!(out.starts_with("00000000  61 62 63"), "{out}");
    assert!(out.contains("0000000    6261    0063"), "{out}");
    // The last mode's address width wins on the trailing offset line.
    assert!(out.ends_with("0000003\n"), "{out}");
}

#[test]
fn color_tracks_stdout_unless_forced() {
    let sc = ScratchCtx::new("hexdump-color");
    let base = sc.ctx();
    for tty in [false, true] {
        let mut host = winux_core::host::MapHost::default();
        host.stdio.tty = [!tty, tty, !tty];
        let ctx = Ctx::with_host(base.cwd.clone(), base.env, &host);
        for (option, enabled) in [
            ("", tty),
            ("-L", tty),
            ("--color", tty),
            ("--color=auto", tty),
            ("--color=always", true),
            ("--color=never", false),
        ] {
            let args: Vec<_> = [option, "-e", r#"1/1 "%02x_L[red]""#]
                .into_iter()
                .filter(|s| !s.is_empty())
                .map(OsString::from)
                .collect();
            let mut io = MemIo::new("a");
            assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
            let expected = if enabled { "\x1b[31m61\x1b[0m" } else { "61" };
            assert_eq!(io.out(), expected, "{option} stdout tty={tty}");
        }
    }
}

#[test]
fn escaped_name_float_and_color_units() {
    // %_u prints the util-linux ASCII mnemonics, %e the C float form,
    // and _L[...] colors one conversion (or one byte value) only when
    // color is on (probed util-linux 2.39.3).
    let sc = ScratchCtx::new("hexdump-formats2");
    let ctx = sc.ctx();

    let mut io1 = MemIo::new("");
    let args1 = vec![
        OsString::from("-e"),
        OsString::from("5/1 \"%_u \" \"\\n\""),
        OsString::from(sc.path("u5").to_string_lossy().to_string()),
    ];
    std::fs::write(sc.path("u5"), [0x80u8, 0xff, 0x00, 0x7f, 0x1b]).unwrap();
    assert_eq!(hexdump_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
    assert_eq!(io1.out(), "80 ff nul del esc\n");

    std::fs::write(sc.path("f"), 1.0f32.to_le_bytes()).unwrap();
    let fpath = sc.path("f").to_string_lossy().to_string();
    let mut io2 = MemIo::new("");
    let args2 = vec![
        OsString::from("-e"),
        OsString::from("1/4 \"%e\\n\""),
        OsString::from(fpath),
    ];
    assert_eq!(hexdump_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
    assert_eq!(io2.out(), "1.000000e+00\n");

    let fmt = OsString::from("3/1 \"%02x_L[red:0x62] \" \"\\n\"");
    let mut io3 = MemIo::new("abc");
    let args3 = vec![
        OsString::from("--color=always"),
        OsString::from("-e"),
        fmt.clone(),
    ];
    assert_eq!(hexdump_cmd(&args3, &mut io3.split(), &ctx).unwrap(), 0);
    assert_eq!(io3.out(), "61 \x1b[31m62\x1b[0m 63\n");

    let mut io4 = MemIo::new("abc");
    let args4 = vec![OsString::from("--color=never"), OsString::from("-e"), fmt];
    assert_eq!(hexdump_cmd(&args4, &mut io4.split(), &ctx).unwrap(), 0);
    assert_eq!(io4.out(), "61 62 63\n");
}

#[test]
fn skip_past_end_and_dash_are_operands() {
    // `-s` past EOF still prints the trailing offset line, and "-" is a
    // literal file name (probed util-linux 2.39.3: it reports
    // "-: No such file or directory", rc 1).
    let sc = ScratchCtx::new("hexdump-skip-past");
    let ctx = sc.ctx();
    std::fs::write(sc.path("a3"), b"abc").unwrap();
    let a3 = sc.path("a3").to_string_lossy().to_string();

    let mut io1 = MemIo::new("");
    let args1 = vec![
        OsString::from("-s"),
        OsString::from("100"),
        OsString::from(a3.clone()),
    ];
    assert_eq!(hexdump_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
    assert_eq!(io1.out(), "0000003\n");

    let mut io2 = MemIo::new("abc");
    let args2 = vec![OsString::from("-")];
    assert_eq!(hexdump_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 1);
    assert_eq!(io2.out(), "");
}

#[test]
fn length_caps_an_infinite_synthesized_device() {
    // -n must bound the slurp before EOF, or the synthesized /dev/zero
    // reader (open_read_operand's infinite stream) never returns. GNU
    // `hexdump -n 8 /dev/zero` terminates at 8 bytes.
    let sc = ScratchCtx::new("hexdump-devzero");
    let ctx = sc.ctx();
    let args = vec![
        OsString::from("-n"),
        OsString::from("8"),
        OsString::from("/dev/zero"),
    ];
    let mut io = MemIo::new("");
    assert_eq!(hexdump_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    assert!(io.out().contains("0000 0000 0000 0000"), "{}", io.out());
    assert!(io.out().contains("0000008"), "{}", io.out());
}

// util-linux 2.39.3 diagnostics for bad -e format programs (the #1988
// face 7 residual). Every string below was probed against the WSL
// /usr/bin/hexdump 2.39.3 oracle; the wording follows the completed
// rewrite on fix/1988-hexdump-compat (792fa0e2), landed here against the
// shipped parser.
fn fmt_err(fmt: &str) -> String {
    let sc = ScratchCtx::new("hexdump-fmt-err");
    let ctx = sc.ctx();
    let mut io = MemIo::new("abc");
    let args = vec![OsString::from("-e"), OsString::from(fmt)];
    let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
    assert_eq!(rc, 1, "format {fmt:?} must fail");
    io.err()
}

fn fmt_ok(fmt: &str) -> (String, String) {
    let sc = ScratchCtx::new("hexdump-fmt-ok");
    let ctx = sc.ctx();
    let mut io = MemIo::new("abc");
    let args = vec![OsString::from("-e"), OsString::from(fmt)];
    let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
    (
        rc.to_string(),
        format!("out=[{}] err=[{}]", io.out(), io.err()),
    )
}

#[test]
fn bad_conversion_character_diagnostics() {
    assert_eq!(fmt_err("\"%q\""), "hexdump: bad conversion character %q\n");
    // `%%` is not a literal percent: the second % is the bad character.
    assert_eq!(fmt_err("\"%%\""), "hexdump: bad conversion character %%\n");
    assert_eq!(fmt_err("\"%l\""), "hexdump: bad conversion character %l\n");
    assert_eq!(fmt_err("\"%*\""), "hexdump: bad conversion character %*\n");
    // The `_` family reports the `%`-sequence text through the bad char.
    assert_eq!(
        fmt_err("\"%_q\""),
        "hexdump: bad conversion character %_q\n"
    );
    assert_eq!(fmt_err("\"%_\""), "hexdump: bad conversion character %_\n");
    assert_eq!(
        fmt_err("\"%_Lx\""),
        "hexdump: bad conversion character %_L\n"
    );
    assert_eq!(
        fmt_err("\"%_Aq\""),
        "hexdump: bad conversion character %_Aq\n"
    );
    assert_eq!(
        fmt_err("\"%_ab\""),
        "hexdump: bad conversion character %_ab\n"
    );
}

#[test]
fn bad_byte_count_diagnostics_exact() {
    assert_eq!(
        fmt_err(r#"/3 "%d""#),
        "hexdump: bad byte count for conversion character d\n"
    );
    assert_eq!(
        fmt_err(r#"/9 "%d""#),
        "hexdump: bad byte count for conversion character d\n"
    );
    assert_eq!(
        fmt_err(r#"/3 "%i""#),
        "hexdump: bad byte count for conversion character i\n"
    );
    assert_eq!(
        fmt_err(r#"/3 "%x""#),
        "hexdump: bad byte count for conversion character x\n"
    );
    assert_eq!(
        fmt_err(r#"/3 "%e""#),
        "hexdump: bad byte count for conversion character e\n"
    );
    assert_eq!(
        fmt_err(r#"/5 "%e""#),
        "hexdump: bad byte count for conversion character e\n"
    );
    assert_eq!(
        fmt_err(r#"/2 "%c""#),
        "hexdump: bad byte count for conversion character c\n"
    );
    assert_eq!(
        fmt_err(r#"/2 "%_u""#),
        "hexdump: bad byte count for conversion character _u\n"
    );
    assert_eq!(
        fmt_err(r#"/2 "%_c""#),
        "hexdump: bad byte count for conversion character _c\n"
    );
    assert_eq!(
        fmt_err(r#"/2 "%_p""#),
        "hexdump: bad byte count for conversion character _p\n"
    );
    // A bare %s needs a precision or the byte count.
    assert_eq!(
        fmt_err(r#""%s""#),
        "hexdump: %s requires a precision or a byte count\n"
    );
    // A byte count with two conversions in one unit.
    assert_eq!(
        fmt_err(r#"/4 "%d%d""#),
        "hexdump: byte count with multiple conversion characters\n"
    );
}

#[test]
fn bad_format_structural_diagnostics() {
    // Unquoted program text, a missing closer, junk between units, and a
    // count not followed by white space echo the whole argument.
    assert_eq!(fmt_err("%d"), "hexdump: bad format {%d}\n");
    assert_eq!(fmt_err("\"%d"), "hexdump: bad format {\"%d}\n");
    assert_eq!(
        fmt_err(r#""%d" "%d" /3"#),
        "hexdump: bad format {\"%d\" \"%d\" /3}\n"
    );
    assert_eq!(fmt_err(r#"/3"%d""#), "hexdump: bad format {/3\"%d\"}\n");
    assert_eq!(fmt_err(r#"3"%d""#), "hexdump: bad format {3\"%d\"}\n");
    // A dangling `%` at body end echoes the (escaped) body.
    assert_eq!(fmt_err("\"abc%\""), "hexdump: bad format {abc%}\n");
}

#[test]
fn accepted_quirks_match_oracle() {
    // /0 means "unspecified" — the default conversion size applies.
    let (rc, out) = fmt_ok(r#"/0 "%d""#);
    assert_eq!(rc, "0");
    assert_eq!(out, "out=[6513249] err=[]");
    // Unknown escapes drop the backslash; with no consuming unit the
    // program prints nothing at rc 0.
    let (rc, out) = fmt_ok(r#""a\qb""#);
    assert_eq!(rc, "0");
    assert_eq!(out, "out=[] err=[]");
    // A bare %_a is an accepted address unit rendering nothing.
    let (rc, out) = fmt_ok(r#"1/1 "%02x " "%_a""#);
    assert_eq!(rc, "0");
    assert_eq!(out, "out=[61 62 63 ] err=[]");
    // An empty program is accepted and silent.
    let (rc, out) = fmt_ok("");
    assert_eq!(rc, "0");
    assert_eq!(out, "out=[] err=[]");
    // A no-consuming format is accepted and silent (#1988 face 7 tail).
    let (rc, out) = fmt_ok(r#""hello""#);
    assert_eq!(rc, "0");
    assert_eq!(out, "out=[] err=[]");
    // The reps-then-byte-count grammar: `3 1 "%d"` repeats 3 ints of one
    // byte each.
    let (rc, out) = fmt_ok(r#"3 1 "%d""#);
    assert_eq!(rc, "0");
    assert_eq!(out, "out=[979899] err=[]");
}

/// Runs hexdump with `args` on the stdin bytes `input` and returns
/// (rc, stdout bytes, stderr bytes).
fn run_bytes(args: &[&str], input: &[u8]) -> (u32, Vec<u8>, Vec<u8>) {
    let sc = ScratchCtx::new("hexdump-run");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    let mut mem = MemIo {
        input: std::io::Cursor::new(input.to_vec()),
        output: Vec::new(),
        errout: Vec::new(),
    };
    let rc = hexdump_cmd(&owned, &mut mem.split(), &ctx).unwrap();
    (rc, mem.output, mem.errout)
}

/// stdout bytes of `-e fmt` on stdin `abc` (rc must be 0, stderr empty).
fn stdout_of(fmt: &str) -> Vec<u8> {
    let (rc, out, err) = run_bytes(&["-e", fmt], b"abc");
    let err = String::from_utf8_lossy(&err).into_owned();
    assert_eq!(rc, 0, "format {fmt:?}: {err}");
    assert!(err.is_empty(), "format {fmt:?}: {err}");
    out
}

#[test]
fn multibyte_bytes_around_escapes_are_byte_safe() {
    // util-linux 2.39.3 walks bytes: `-e '"a\éb"'` drops the backslash
    // and copies the first byte of `é`, leaving the second one where it
    // lies (rc 0, no consuming unit, no output). The port used to slice
    // the body as a `str` and panicked at the cut boundary.
    let (rc, out, err) = run_bytes(&["-e", "\"a\\éb\""], b"abc");
    assert_eq!(
        (rc, out.as_slice(), err.as_slice()),
        (0, b"".as_slice(), b"".as_slice())
    );
    // `"\é" 1/1 "%02x "` prints the stale second byte C3 before each int.
    assert_eq!(
        stdout_of("\"\\é\" 1/1 \"%02x \""),
        b"\xc3\xc361 \xc3\xc362 \xc3\xc363 "
    );
    // `"a\é" 1/1 "%02x"`: a, the lone C3, the stale C3; the A9 is
    // where the terminator lands.
    assert_eq!(
        stdout_of("\"a\\é\" 1/1 \"%02x\""),
        b"a\xc3\xc361a\xc3\xc362a\xc3\xc363"
    );
    // Plain multibyte text passes through untouched.
    assert_eq!(stdout_of("\"é\" 1/1 \"%02x \""), "é61 é62 é63 ".as_bytes());
    assert_eq!(
        stdout_of("1/1 \"%02x \" \"é\\n\""),
        "61 é\n62 é\n63 é\n".as_bytes()
    );
    assert_eq!(
        stdout_of("\"中文\" 1/1 \"%02x \""),
        "中文61 中文62 中文63 ".as_bytes()
    );
    // A multibyte character where a conversion character belongs is
    // rejected like any other (util-linux reports the byte it stops at).
    for fmt in ["\"%_é\"", "\"%é\""] {
        let (rc, out, err) = run_bytes(&["-e", fmt], b"abc");
        assert_eq!((rc, out.as_slice()), (1, b"".as_slice()), "format {fmt:?}");
        let err = String::from_utf8_lossy(&err);
        assert!(
            err.starts_with("hexdump: bad conversion character %"),
            "{err}"
        );
    }
}

#[test]
fn escape_decoding_is_util_linux_in_place_rewrite() {
    // escape() rewrites in place, so the bytes after the first collapsed
    // escape stay where they were: `"a\qb"` is the text `aqq` (probed
    // 2.39.3: `-e '"a\qb" 1/1 "%02x "'` prints `aqq61 aqq62 aqq63 `).
    assert_eq!(stdout_of(r#""a\qb" 1/1 "%02x ""#), b"aqq61 aqq62 aqq63 ");
    // Digits are not escape introducers: `\0\1x\n` leaves `01`, a stale
    // backslash and the newline.
    assert_eq!(
        stdout_of(r#""\0\1x\n" 1/1 "%02x""#),
        b"01\\\n6101\\\n6201\\\n63"
    );
    // `\\` keeps one backslash.
    assert_eq!(stdout_of(r#""x\\" 1/1 "%02x""#), b"x\\61x\\62x\\63");
    // A lone trailing backslash ends the text there.
    assert_eq!(stdout_of(r#""a\" 1/1 "%02x""#), b"a61a62a63");
    assert_eq!(stdout_of(r#""\" 1/1 "%02x""#), b"616263");
    // The quote scan ignores backslashes: `\"` closes the body.
    let (rc, out, err) = run_bytes(&["-e", r#""a\"b" 1/1 "%02x""#], b"abc");
    assert_eq!((rc, out.as_slice()), (1, b"".as_slice()));
    assert_eq!(
        String::from_utf8_lossy(&err),
        "hexdump: bad format {\"a\\\"b\" 1/1 \"%02x\"}\n"
    );
}

#[test]
fn excessive_fields_and_wrapped_auto_repeat_are_bounded() {
    for fmt in [
        r#""%99999999999999999999d""#,
        r#""%.99999999999999999999d""#,
    ] {
        assert!(fmt_err(fmt).contains("bad format"));
    }
    let (rc, out, err) = run_bytes(
        &["-e", r#"/2147483648 "%s" /1 "%x""#, "-e", r#"2/1 "%x""#],
        b"ab",
    );
    assert_eq!(rc, 0);
    assert!(err.is_empty());
    assert!(out.ends_with(b"6162") && out.len() <= 8);
}

#[test]
fn count_overflow_is_bad_format_not_a_panic() {
    // next_number() is strtol: a value past the 64-bit long range makes
    // add_fmt report `bad format` with the whole program echoed.
    for fmt in [
        r#"2/9223372036854775808 "%s""#,
        r#"9223372036854775808 "%d""#,
        r#"99999999999999999999999 "%d""#,
        r#"/9223372036854775808 "%s""#,
        r#"/18446744073709551616 "%d""#,
    ] {
        assert_eq!(
            fmt_err(fmt),
            format!("hexdump: bad format {{{fmt}}}\n"),
            "format {fmt:?}"
        );
    }
    // A value that fits the long is stored in a C int, i.e. truncated to
    // 32 bits (probed 2.39.3).
    assert_eq!(stdout_of(r#"/4294967297 "%d""#), b"979899");
    assert_eq!(
        fmt_err(r#"/2147483649 "%d""#),
        "hexdump: bad byte count for conversion character d\n"
    );
    // 0x80000000 and 0x7fffffffffffffff both wrap to a negative count:
    // util-linux prints nothing and exits 0.
    for fmt in [
        r#"2147483648/1 "%d""#,
        r#"9223372036854775807/1 "%d""#,
        r#"/9223372036854775807 "%s""#,
    ] {
        let (rc, out, err) = run_bytes(&["-e", fmt], b"abc");
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            (0, b"".as_slice(), b"".as_slice()),
            "format {fmt:?}"
        );
    }
}

#[test]
fn upper_a_is_the_end_of_data_address() {
    // util-linux marks the `%_A` unit F_IGNORE and prints it once, with
    // the end address, after the last block; the units after it in the
    // same format string are never printed, and a format string whose
    // last unit is the `%_A` one does not repeat its data unit
    // (probed 2.39.3; issue #1988 item 2).
    assert_eq!(stdout_of("1/1 \"%02x \" \"%_Ax\\n\""), b"61 62 63 3\n");
    assert_eq!(stdout_of("1/1 \"%02x\\n\" \"%_Ax\\n\""), b"61\n62\n63\n3\n");
    assert_eq!(stdout_of("3/1 \"%02x \" \"%_Ax\\n\""), b"61 62 633\n");
    assert_eq!(stdout_of("\"%07_Ax\\n\" 1/1 \"%02x \""), b"0000003\n");
    assert_eq!(stdout_of("\"%_Ad\\n\" 1/1 \"%d\""), b"3\n");
    assert_eq!(stdout_of("1/1 \"%02x \" \"%_A\""), b"61 62 63 ");
    // A bare `%_A` is accepted only at the very end of its body.
    assert_eq!(
        fmt_err("1/1 \"%02x \" \"%_A\\n\""),
        "hexdump: bad conversion character %_A\n\n"
    );
    // Text that leads up to a data conversion is that conversion's and
    // is not printed at the end; the trailing text is.
    assert_eq!(stdout_of("1/1 \"%02x \" \"%_Ax %d\\n\""), b"61 3\n");
    assert_eq!(
        stdout_of("1/1 \"%02x \" \"%_Ax\\n\" \"zz\""),
        b"61 62 63 3\n"
    );
    // The last `%_A` unit of the program is the one printed.
    let (rc, out, err) = run_bytes(
        &[
            "-e",
            "\"%_Ax\\n\"",
            "-e",
            "1/1 \"%02x \"",
            "-e",
            "\"%_Ax\\n\"",
        ],
        b"abc",
    );
    assert_eq!(
        (rc, out.as_slice(), err.as_slice()),
        (0, b"61 62 63 3\n".as_slice(), b"".as_slice())
    );
    // An address conversion colors like any other when color is on.
    let (rc, out, _) = run_bytes(
        &["--color=always", "-e", "1/1 \"%02x \" \"%_Ax_L[red]\\n\""],
        b"abc",
    );
    assert_eq!(
        (rc, out.as_slice()),
        (0, b"61 62 63 \x1b[31m3\x1b[0m\n".as_slice())
    );
    let (rc, out, _) = run_bytes(
        &["--color=never", "-e", "1/1 \"%02x \" \"%_Ax_L[red]\\n\""],
        b"abc",
    );
    assert_eq!((rc, out.as_slice()), (0, b"61 62 63 3\n".as_slice()));

    // The end address follows -s and -n, and nothing prints at address 0.
    let sc = ScratchCtx::new("hexdump-endaddr");
    let ctx = sc.ctx();
    std::fs::write(sc.path("a3"), b"abc").unwrap();
    std::fs::write(sc.path("empty"), b"").unwrap();
    let run = |args: &[&str], file: &str| {
        let mut argv: Vec<OsString> = args.iter().map(OsString::from).collect();
        argv.push(sc.path(file).into_os_string());
        let mut io = MemIo::new("");
        let rc = hexdump_cmd(&argv, &mut io.split(), &ctx).unwrap();
        (rc, io.out())
    };
    assert_eq!(
        run(&["-s", "1", "-e", "1/1 \"%02x \" \"%_Ax\\n\""], "a3"),
        (0, "62 63 3\n".to_string())
    );
    assert_eq!(
        run(&["-s", "3", "-e", "\"%_Ax\\n\""], "a3"),
        (0, "3\n".to_string())
    );
    assert_eq!(
        run(&["-s", "100", "-e", "\"%_Ax\\n\""], "a3"),
        (0, "3\n".to_string())
    );
    assert_eq!(
        run(&["-n", "2", "-e", "1/1 \"%02x \" \"%_Ax\\n\""], "a3"),
        (0, "61 62 2\n".to_string())
    );
    // A zero block size reads no block, so the address never leaves 0.
    assert_eq!(run(&["-e", "\"%_Ax\\n\""], "empty"), (0, String::new()));
    assert_eq!(run(&["-e", "\"%_Ax\\n\""], "a3"), (0, String::new()));
}

#[test]
fn byte_count_of_an_address_unit_sets_the_block_size() {
    // block_size() counts a written byte count whatever the conversions
    // are, so `/N "%_a.."` walks N-byte blocks (probed 2.39.3).
    assert_eq!(stdout_of("/1 \"%_ad\\n\""), b"0\n1\n2\n");
    assert_eq!(stdout_of("/2 \"%_ad\""), b"02");
    assert_eq!(stdout_of("1/1 \"%_ax \" \"%_Ax\\n\""), b"0 1 2 3\n");
    // Without a byte count an address-only program reads no block.
    assert_eq!(stdout_of("\"%_ad\""), b"");
}

#[test]
fn s_precision_and_float_default_are_byte_counts() {
    // A `%s` precision is its byte count when the unit has none
    // (rewrite_rules USEPREC), and a float conversion reads 8 bytes by
    // default (probed 2.39.3).
    assert_eq!(stdout_of("\"%.2s \""), b"ab c ");
    assert_eq!(stdout_of("\"%.0s\""), b"");
    assert_eq!(stdout_of("/ \"%e\""), b"3.217973e-317");
}

#[test]
fn string_precision_preserves_explicit_byte_consumption() {
    let data = b"abcdefghijklmnopQRSTUVWXabcdefgh";
    for (fmt, input, expected) in [
        (r#"/16 "%.2s""#, &data[..16], "ab"),
        (r#"/16 "%.2s""#, &data[..], "abQR"),
        (r#"/16 "%.2s" /1 "%02x""#, &data[..17], "ab51"),
        (r#"/16 "%5.2s""#, &data[..16], "   ab"),
        (r#"/16 "%-5.2s""#, &data[..16], "ab   "),
        (r#"/16 "%.0s""#, &data[..16], ""),
        (r#"/16 "%.2s""#, &data[..17], "abQ"),
        (r#"/16 "%.2s""#, &b"a\0cdefghijklmnop"[..], "a"),
        (r#"/16 "%s""#, &data[..16], "abcdefghijklmnop"),
    ] {
        let (rc, out, err) = run_bytes(&["-e", fmt], input);
        assert_eq!(rc, 0, "{fmt}");
        assert!(err.is_empty(), "{fmt}: {err:?}");
        assert_eq!(out, expected.as_bytes(), "{fmt}");
    }
}

#[test]
fn format_file_reports_bad_format_with_the_line_terminator() {
    // getline() keeps the line terminator and util-linux echoes the
    // line as read (probed 2.39.3).
    let sc = ScratchCtx::new("hexdump-fmt-file");
    let ctx = sc.ctx();
    let run = |line: &[u8]| {
        std::fs::write(sc.path("fmt"), line).unwrap();
        let args = vec![OsString::from("-f"), sc.path("fmt").into_os_string()];
        let mut io = MemIo::new("abc");
        let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
        (rc, io.err())
    };
    assert_eq!(
        run(b"%q\n"),
        (1, "hexdump: bad format {%q\n}\n".to_string())
    );
    assert_eq!(run(b"  %q\n"), run(b"%q\n"));
    assert_eq!(
        run(b"2/9223372036854775808 \"%s\"\n"),
        (
            1,
            "hexdump: bad format {2/9223372036854775808 \"%s\"\n}\n".to_string()
        )
    );
    assert_eq!(
        run(b"/3 \"%d\"\n"),
        (
            1,
            "hexdump: bad byte count for conversion character d\n".to_string()
        )
    );
}

#[test]
fn zero_block_program_reports_its_operands() {
    // util-linux opens every operand before its first block, also for a
    // program that reads no block: `-e '"hello"' nosuch` exits 1 with the
    // operand error and `all input file arguments failed`, and a bad -n
    // or -s is still reported (probed 2.39.3). Only -n 0 opens nothing.
    let sc = ScratchCtx::new("hexdump-zero-block");
    let ctx = sc.ctx();
    std::fs::write(sc.path("a3"), b"abc").unwrap();
    let a3 = sc.path("a3").into_os_string();
    let missing = sc.path("nosuch").into_os_string();
    let missing_text = missing.to_string_lossy().into_owned();
    let run = |args: &[OsString]| {
        let mut io = MemIo::new("abc");
        let rc = hexdump_cmd(args, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    };
    let with = |operands: &[OsString]| -> Vec<OsString> {
        let mut args = vec![OsString::from("-e"), OsString::from("\"hello\"")];
        args.extend_from_slice(operands);
        args
    };
    assert_eq!(
        run(&with(&[missing.clone()])),
        (
            1,
            String::new(),
            format!(
                "hexdump: {missing_text}: No such file or directory\n\
                 hexdump: all input file arguments failed\n"
            )
        )
    );
    assert_eq!(
        run(&with(&[OsString::from("-")])),
        (
            1,
            String::new(),
            "hexdump: -: No such file or directory\n\
             hexdump: all input file arguments failed\n"
                .to_string()
        )
    );
    assert_eq!(run(&with(&[a3.clone()])), (0, String::new(), String::new()));
    let one_line = || {
        (
            1,
            String::new(),
            format!("hexdump: {missing_text}: No such file or directory\n"),
        )
    };
    assert_eq!(run(&with(&[missing.clone(), a3.clone()])), one_line());
    assert_eq!(run(&with(&[a3.clone(), missing.clone()])), one_line());
    let option = |flag: &str, value: &str, message: &str| {
        let mut args = vec![OsString::from("-e"), OsString::from("\"hello\"")];
        args.extend([OsString::from(flag), OsString::from(value)]);
        assert_eq!(
            run(&args),
            (1, String::new(), format!("hexdump: {message}\n"))
        );
    };
    option(
        "-n",
        "1.5",
        "failed to parse length: '1.5': Invalid argument",
    );
    option(
        "-s",
        "bogus",
        "failed to parse offset: 'bogus': Invalid argument",
    );
    let mut args = vec![OsString::from("-e"), OsString::from("\"hello\"")];
    args.extend([OsString::from("-n"), OsString::from("0"), missing.clone()]);
    assert_eq!(run(&args), (0, String::new(), String::new()));
}

#[test]
fn star_followed_by_a_count_is_bad_format() {
    // util-linux has no `*` repetition marker: every spelling of it is
    // `bad format` with the whole program echoed (probed 2.39.3). The
    // port keeps its marker where `main` already accepted it; a `*` that
    // is immediately followed by a count is not such a place. The parser
    // used to read that count as the marker unit's byte count, so
    // `*1 "%d "` exited 0 and `*12 "%d "` said `bad byte count`.
    for fmt in [
        r#"*1 "%d ""#,
        r#"*0 "%d ""#,
        r#"*01 "%d ""#,
        r#"*2 "%02x ""#,
        r#"*12 "%d ""#,
        r#"*4294967297 "%d ""#,
        r#"1/1 "%02x " *1 "%d ""#,
    ] {
        assert_eq!(
            fmt_err(fmt),
            format!("hexdump: bad format {{{fmt}}}\n"),
            "format {fmt:?}"
        );
    }
    let expected: (u32, &[u8], &[u8]) = (1, b"", b"hexdump: bad format {*1 \"%d \"}\n");
    let check = |args: &[&str], input: &[u8]| {
        let (rc, out, err) = run_bytes(args, input);
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            expected,
            "args {args:?}"
        );
    };
    // A second -e program after a valid one.
    check(&["-e", r#"1/1 "%02x ""#, "-e", r#"*1 "%d ""#], b"abc");
    // The long option spells the same thing.
    check(&["--format", r#"*1 "%d ""#], b"abc");
    // An empty input reports it as well.
    check(&["-e", r#"*1 "%d ""#], b"");
}

#[test]
fn star_slash_without_a_count_is_bad_format() {
    // Behind a `*` the port keeps only what `main` accepted: the quote
    // right behind the star, or the byte-count slash and a byte count of
    // 1..8. The bare-slash rule above (`/ "%d"` is the default size, as
    // on util-linux) and the byte counts above 8 (`/16 "%s"`, as on
    // util-linux) must not reach a star unit: there every `*` is `bad
    // format` with the program echoed (probed 2.39.3), and `main` exited
    // 1 on each of these. The count rework had let `*/ "%d"`, `*/0 "%d"`
    // and `*/16 "%s"` through at rc 0.
    for fmt in [
        r#"*/ "%d""#,
        r#"*/ "%d\n""#,
        r#"*/"%d""#,
        r#"*/0 "%d""#,
        r#"*/00 "%d""#,
        r#"*/0 "%02x ""#,
        r#"*/ "hello""#,
        r#"*/9 "hello""#,
        r#"*/12 "hello""#,
        r#"*/010 "%d""#,
    ] {
        assert_eq!(
            fmt_err(fmt),
            format!("hexdump: bad format {{{fmt}}}\n"),
            "format {fmt:?}"
        );
    }
    let check = |args: &[&str], input: &[u8], expected: (u32, &[u8], &[u8])| {
        let (rc, out, err) = run_bytes(args, input);
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            expected,
            "args {args:?}"
        );
    };
    // A second -e program after a valid one, with data to print.
    check(
        &["-e", r#"1/1 "%02x ""#, "-e", r#"*/ "%d""#],
        b"abc",
        (1, b"", b"hexdump: bad format {*/ \"%d\"}\n"),
    );
    // A byte count that a plain unit accepts, behind a star.
    check(
        &["-e", r#"*/16 "%s""#],
        b"0123456789abcdef",
        (1, b"", b"hexdump: bad format {*/16 \"%s\"}\n"),
    );
    // A -f line is echoed with its terminator, as in the other -f errors.
    let sc = ScratchCtx::new("hexdump-star-slash");
    let ctx = sc.ctx();
    std::fs::write(sc.path("fmt"), b"*/ \"%d\"\n").unwrap();
    let args = vec![OsString::from("-f"), sc.path("fmt").into_os_string()];
    let mut io = MemIo::new("abc");
    let rc = hexdump_cmd(&args, &mut io.split(), &ctx).unwrap();
    let expected: (u32, &[u8], &[u8]) = (1, b"", b"hexdump: bad format {*/ \"%d\"\n}\n");
    assert_eq!((rc, io.out().as_bytes(), io.err().as_bytes()), expected);
}

#[test]
fn star_byte_count_is_judged_before_the_c_int_truncation() {
    // A byte count that fits util-linux's `long` is stored in a C `int`
    // (truncated to 32 bits) on a plain unit, and the oracle accepts
    // those (`/16 "%s"`, `/4294967297 "%d"`). Behind a `*` the port keeps
    // only the byte count 1..8 that `main` accepted, and the bound is
    // checked on the value as written: 2^32+1, 2^32+8 and 2^33+1 would
    // wrap to 1, 8 and 1, truncate into that range and exit 0 (probed
    // 2.39.3: `bad format` on each, and `main` exited 1 on each too).
    for fmt in [
        r#"*/4294967297 "%d""#,
        r#"*/4294967298 "%d ""#,
        r#"*/8589934593 "%d ""#,
        r#"*/4294967304 "%d ""#,
        r#"*/4294967304 "%s""#,
        r#"*/ 4294967297 "%d ""#,
        r#"*/4294967297 "%c""#,
        r#"*/12884901889 "%d ""#,
        r#"*/8589934594 "%d ""#,
    ] {
        assert_eq!(
            fmt_err(fmt),
            format!("hexdump: bad format {{{fmt}}}\n"),
            "format {fmt:?}"
        );
    }
    let check = |args: &[&str], input: &[u8], expected: (u32, &[u8], &[u8])| {
        let (rc, out, err) = run_bytes(args, input);
        assert_eq!(
            (rc, out.as_slice(), err.as_slice()),
            expected,
            "args {args:?}"
        );
    };
    // A plain unit keeps the oracle's truncation: /16 is 16 bytes and
    // 4294967297 reads 1-byte ints.
    check(
        &["-e", r#"/16 "%s""#],
        b"0123456789abcdef",
        (0, b"0123456789abcdef", b""),
    );
    check(
        &["-e", r#"/4294967297 "%d""#],
        b"0123456789abcdef",
        (0, b"48495051525354555657979899100101102", b""),
    );
    // The retained count 1..8 and the leading-zero spelling 08 stay.
    check(&["-e", r#"*/1 "%d ""#], b"abc", (0, b"97 98 99 ", b""));
    check(&["-e", r#"*/08 "%d ""#], b"abc", (0, b"6513249 ", b""));
}

#[test]
fn counted_addresses_repeat_at_the_same_input_offset() {
    for (format, data, expected) in [
        (r#"2/1 "%_ad ""#, "ab", "0 0"),
        (r#"2/1 "%_ad ""#, "abcd", "0 02 2"),
        (r#"2/1 "x ""#, "ab", "x x"),
        (r#"2/1 "%_ad " 2/1 "%02x ""#, "abcd", "0 061 62"),
    ] {
        let (rc, out, err) = run_bytes(&["-e", format], data.as_bytes());
        assert_eq!(rc, 0, "{format}");
        assert!(err.is_empty(), "{format}");
        assert_eq!(out, expected.as_bytes(), "{format}");
    }
}

#[test]
fn auto_repeat_uses_positive_effective_byte_count_and_whole_reps() {
    // Zero-byte trailing unit (`%.0s`) must not auto-repeat forever.
    let (rc, out, err) = run_bytes(&["-e", r#"/1 "%02x" "%.0s""#, "-e", r#"2/1 "%02x""#], b"ab");
    assert_eq!(
        (rc, out.as_slice(), err.as_slice()),
        (0, b"616162".as_slice(), b"".as_slice())
    );
    // Partial gap (1 byte left for a 2-byte unit) adds zero repetitions.
    let (rc, out, err) = run_bytes(&["-e", r#"/2 "%x ""#, "-e", r#"3/1 "%x""#], b"abc");
    assert_eq!(
        (rc, out.as_slice(), err.as_slice()),
        (0, b"6261 616263".as_slice(), b"".as_slice())
    );
    // Full gap (2 bytes left for a 2-byte unit) adds one whole repetition
    // and trims the trailing space of the repeated unit.
    let (rc, out, err) = run_bytes(&["-e", r#"/2 "%x ""#, "-e", r#"4/1 "%x""#], b"abcd");
    assert_eq!(
        (rc, out.as_slice(), err.as_slice()),
        (0, b"6261 646361626364".as_slice(), b"".as_slice())
    );
}
