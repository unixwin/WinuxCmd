use super::{
    less_cmd, less_with_console, max_top_for, top_back, top_for_match, top_forward, wrap_rows,
    ConsoleSize, HELP, VERSION,
};
use std::ffi::OsString;
use std::fs;
use winux_core::test_support::{MemIo, ScratchCtx};
use winux_core::{Ctx, MapEnv, StdioMeta};

fn osv(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// MemIo's `out()` is lossy, so byte-exact assertions read the raw
/// buffer instead.
fn raw(io: &MemIo) -> &[u8] {
    &io.output
}

fn tty() -> StdioMeta {
    StdioMeta::with_tty([true, true, false])
}

#[test]
fn non_tty_stdin_and_file_passthrough() {
    let sc = ScratchCtx::new("less_pipe");
    let mut io = MemIo::new("alpha\nbeta\n");
    let rc = less_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");

    fs::write(sc.path("f.txt"), b"hello\n").unwrap();
    let mut io2 = MemIo::new("");
    let rc2 = less_cmd(&osv(&["f.txt"]), &mut io2.split(), &sc.ctx()).unwrap();
    assert_eq!(rc2, 0);
    assert_eq!(io2.out(), "hello\n");
}

#[test]
fn prompt_editing_keeps_scalars_and_command_keys_separate() {
    for (keys, expected) in [
        ("a😀b\0L\0L\0X\r", "ab"),
        ("ab\0H\0I界\0I!\0Ec\r", "界!bc"),
        ("one two\0l\0x\r", "one "),
        ("one two\0H\0r\0X\r", "onetwo"),
        ("one two\0B\r", "one "),
        ("abc\0H\0R\x08\r", "bc"),
        ("abc\0N\0P\r", "abc"),
    ] {
        let mut io = MemIo::new(keys);
        let result = super::read_prompt_bytes(&mut io.split(), b'/', &mut None).unwrap();
        assert_eq!(result, expected.as_bytes(), "{keys:?}");
        assert!(!io.out().contains('\u{fffd}'));
    }
    let mut io = MemIo::new("xn\0H\0X\r");
    assert!(matches!(
        super::read_colon_command(&mut io.split(), 2, &mut None),
        Some(super::PagerExit::NextFile(2))
    ));
    let mut io = MemIo::new("");
    io.input
        .get_mut()
        .extend([0, 0x82, 0, 0x98, 0, 0x81, b'q', b'j']);
    let mut stream = io.split();
    assert_eq!(
        super::read_pager_command_key(&mut stream, &mut None),
        Some(b'h')
    );
    super::show_help(&mut stream, 3, &mut None);
    assert_eq!(
        super::read_pager_command_key(&mut stream, &mut None),
        Some(b'j')
    );
    assert!(io.out().contains(HELP.lines().next().unwrap()));
}

#[test]
fn audit_startup_and_resize() {
    let sc = ScratchCtx::new("less_startup_resize");
    let mut io = MemIo::new("first\nsecond\nthird\nlast\n");
    for args in [&["-p", "foo"][..], &["+G"], &["+3"], &["+/third"]] {
        assert!(super::stdin_document(
            &osv(args),
            &mut io.split(),
            &sc.ctx()
        ));
    }
    for args in [&["--", "+G"][..], &["+G", "file"]] {
        assert!(!super::stdin_document(
            &osv(args),
            &mut io.split(),
            &sc.ctx()
        ));
    }
    let stdio = StdioMeta::with_tty([false, true, false]);
    less_with_console(
        &osv(&["+G"]),
        &mut io.split(),
        &sc.ctx(),
        &stdio,
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    assert!(
        io.out().contains("last") && !io.out().contains("first"),
        "{:?}",
        io.out()
    );

    fs::write(sc.path("rows"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
    let mut io = MemIo::new("\0S\x50\0\x05\0\x03 ");
    less_with_console(
        &osv(&["rows"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    assert!(
        io.out().contains("four") && !io.out().contains("five"),
        "{:?}",
        io.out()
    );
    let mut io = MemIo::new("a\0S\x50\0\x05\0\0Rb\r");
    let mut resize = None;
    assert_eq!(
        super::read_prompt_bytes(&mut io.split(), b'/', &mut resize).unwrap(),
        b"ab"
    );
    assert_eq!(resize.unwrap().height, 5);
    let mut io = MemIo::new("\0L\0R\0S\x50");
    for expected in [Some(b'['), Some(b']'), None] {
        assert_eq!(
            super::read_pager_command_key(&mut io.split(), &mut None),
            expected
        );
    }
}

#[test]
fn display_options_are_applied_only_to_the_pager() {
    let sc = ScratchCtx::new("less_display");
    fs::write(sc.path("a"), b"a\tb\tc\n\n\nlast\n").unwrap();
    let mut io = MemIo::new("");
    let args = osv(&["-FsX", "--tabs=3,7", "a"]);
    let rc = less_with_console(
        &args,
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "a  b   c\n\nlast\n");
    let mut io = MemIo::new("");
    less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(io.out(), "a\tb\tc\n\n\nlast\n");
    let mut io = MemIo::new("q");
    let args = osv(&["-p", "last", "-P", "reading %f", "a"]);
    less_with_console(
        &args,
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 2),
    )
    .unwrap();
    assert!(io.out().starts_with("last\nreading a"), "{}", io.out());
}

#[test]
fn shift_uses_cells_and_reflows_the_page() {
    let sc = ScratchCtx::new("less-shift");
    fs::write(sc.path("src"), "界abcde\nxxnext\nxxlast\n").unwrap();
    let mut io = MemIo::new("]q");
    less_with_console(
        &osv(&["-#2", "src"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(5, 3),
    )
    .unwrap();
    assert!(io.out().contains("abcde\nnext\n"), "{:?}", io.out());
}

#[test]
fn stdin_logging_and_tag_navigation() {
    let sc = ScratchCtx::new("less-log");
    let mut io = MemIo::new("hello\n");
    let stdio = StdioMeta::with_tty([false, true, false]);
    let size = ConsoleSize::new(80, 4);
    less_with_console(
        &osv(&["-F", "-o", "saved"]),
        &mut io.split(),
        &sc.ctx(),
        &stdio,
        size,
    )
    .unwrap();
    assert_eq!(fs::read(sc.path("saved")).unwrap(), b"hello\n");
    let mut io = MemIo::new("again\n");
    less_with_console(
        &osv(&["-F", "-O", "saved"]),
        &mut io.split(),
        &sc.ctx(),
        &stdio,
        size,
    )
    .unwrap();
    assert_eq!(fs::read(sc.path("saved")).unwrap(), b"again\n");
    fs::write(sc.path("tags"), "label\tsrc\t2;\"\n").unwrap();
    fs::write(sc.path("src"), "before\nhere\nafter\n").unwrap();
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["-tlabel"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 2),
    )
    .unwrap();
    assert!(io.out().starts_with("here\n"), "{}", io.out());
}

#[test]
fn header_survives_a_page_forward_and_wordwrap_preserves_text() {
    let sc = ScratchCtx::new("less-header");
    fs::write(sc.path("src"), "title\nfirst\nsecond\nlast\n").unwrap();
    let mut io = MemIo::new(" q");
    less_with_console(
        &osv(&["--header=1", "src"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    assert!(io.out().contains("title\nsecond\n"), "{}", io.out());
    fs::write(sc.path("src"), "abc defg\n").unwrap();
    let mut io = MemIo::new("");
    less_with_console(
        &osv(&["-F", "--wordwrap", "src"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(6, 6),
    )
    .unwrap();
    assert_eq!(io.out(), "abc   defg\n");
}

#[test]
fn tty_one_screen_with_line_numbers_and_chop() {
    let sc = ScratchCtx::new("less_tty");
    fs::write(sc.path("a.txt"), b"first\nsecond\n").unwrap();
    let mut io = MemIo::new("");
    let rc = less_with_console(
        &osv(&["-F", "-N", "--line-num-width=3", "a.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "  1 first\n  2 second\n");
}

/// #1999 item 1 (less 710 oracle): numbers are OFF by default, `-N`
/// turns them on, and `-n` SUPPRESSES them — it must not enable them
/// the way the predecessor's less.cpp did. Tty-only face: the nontty
/// gate rows (ls14/ls17) are a byte passthrough and cannot pin this.
#[test]
fn line_number_flag_polarity_is_gnu() {
    let sc = ScratchCtx::new("less_polarity");
    fs::write(sc.path("a.txt"), b"first\nsecond\n").unwrap();
    let rendered = |flags: &[&str]| {
        let mut args: Vec<OsString> = osv(flags);
        args.push(OsString::from("-F"));
        args.push(OsString::from("a.txt"));
        let mut io = MemIo::new("");
        let rc = less_with_console(
            &args,
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 0, "{flags:?}");
        io.out()
    };
    assert_eq!(rendered(&[]), "first\nsecond\n");
    assert_eq!(rendered(&["-n"]), "first\nsecond\n");
    assert_eq!(rendered(&["-N"]), "      1 first\n      2 second\n");
    // Both spellings at once: `-N` decides (numbers on), the same
    // deterministic reading as GNU's `-n -N` (last wins) in the order
    // the flags are documented.
    assert_eq!(rendered(&["-n", "-N"]), "      1 first\n      2 second\n");
}

#[test]
fn missing_file_and_bad_width_fail() {
    let sc = ScratchCtx::new("less_err");
    // Item 3: GNU wording, no "less:" prefix, rc 1.
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["missing.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.err(), "missing.txt: No such file or directory\n");
    assert_eq!(io.out(), "");

    // Item 7: a negative width warns in GNU's words and continues.
    fs::write(sc.path("a.txt"), b"alpha\nbeta\n").unwrap();
    let mut io2 = MemIo::new("");
    let rc2 = less_cmd(
        &osv(&["--line-num-width=-1", "a.txt"]),
        &mut io2.split(),
        &sc.ctx(),
    )
    .unwrap();
    assert_eq!(rc2, 0);
    assert_eq!(io2.out(), "alpha\nbeta\n");
    assert_eq!(
        io2.err(),
        "Negative number not allowed in line-num-width=-1\n"
    );

    // Item 8: a non-numeric width warns twice (the failed value is
    // rescanned by GNU's scanner and its `b` demands a number too).
    let mut io3 = MemIo::new("");
    let rc3 = less_cmd(
        &osv(&["--line-num-width=abc", "a.txt"]),
        &mut io3.split(),
        &sc.ctx(),
    )
    .unwrap();
    assert_eq!(rc3, 0);
    assert_eq!(io3.out(), "alpha\nbeta\n");
    assert_eq!(
        io3.err(),
        "Number is required after line-num-width=abc\n\
         Number is required after -b\n"
    );
}

/// R3(a): the product `less --version` must print the less block, not a
/// `(WinuxCmd)` banner. Bytes probed from the official 710 build.
#[test]
fn version_is_the_less_710_block() {
    let sc = ScratchCtx::new("less_ver");
    for args in [
        &["--version"][..],
        &["-V"][..],
        &["--v"][..],
        &["--vers"][..],
    ] {
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(args), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{args:?}");
        assert_eq!(io.out(), VERSION, "{args:?}");
    }
    assert_eq!(
        VERSION,
        "less 710 (POSIX regular expressions)\n\
         Copyright (C) 1984-2026  Mark Nudelman\n\
         \n\
         less comes with NO WARRANTY, to the extent permitted by law.\n\
         For information about the terms of redistribution,\n\
         see the file named README in the less distribution.\n\
         Home page: https://greenwoodsoftware.com/less\n"
    );
}

/// R3(b): `--help`/`--hel` print GNU's SUMMARY OF LESS COMMANDS text.
/// The length and the overstrike shape are the probe's signature.
#[test]
fn help_is_the_less_710_summary() {
    let sc = ScratchCtx::new("less_help");
    for args in [&["--help"][..], &["--hel"][..]] {
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(args), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{args:?}");
        assert_eq!(io.out().len(), 17499, "{args:?}");
        assert!(io.out().starts_with("\n                   S\u{8}SU\u{8}UM"));
        assert!(io.out().ends_with(
            "ctrl-L ................................... Complete filename, list all.\n"
        ));
    }
    // --header and --help now both match --he.
    let mut io = MemIo::new("");
    less_cmd(&osv(&["--he"]), &mut io.split(), &sc.ctx()).unwrap();
    assert!(io.err().contains("ambiguous abbreviation"));
    assert_eq!(HELP.len(), 17499);
}

/// R3(e): `-S` on a line whose byte column lands inside a multibyte
/// character must chop bytes, not panic on a UTF-8 boundary (the old
/// `String::truncate` did, rc 101). Width 3 with the 4-byte emoji at
/// column 1 lands inside the sequence.
#[test]
fn chop_never_panics_on_multibyte() {
    let sc = ScratchCtx::new("less_chop");
    fs::write(sc.path("mb.txt"), "a\u{1F600}bcdef\n").unwrap();
    let mut io = MemIo::new("q");
    let rc = less_with_console(
        &osv(&["-S", "-3", "mb.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(3, 24),
    )
    .unwrap();
    assert_eq!(rc, 0);
    // First 3 bytes of "a<emoji>bcdef" are 0x61 F0 9F; the last visible
    // column carries the rscroll marker '>' in place of the 0x9F byte.
    assert!(raw(&io).starts_with(&[b'a', 0xF0, b'>']), "{:?}", raw(&io));
}

/// R3(d): the tty path must pass non-UTF-8 bytes through unchanged; the
/// old `String::from_utf8_lossy` rewrote 0xFF to U+FFFD. Asserted on the
/// raw buffer (MemIo::out decodes lossily for display).
#[test]
fn tty_path_keeps_non_utf8_bytes() {
    let sc = ScratchCtx::new("less_highbyte");
    fs::write(sc.path("hi.bin"), b"a\xffb\n").unwrap();
    for extra in [&[][..], &["-F"][..]] {
        let mut args: Vec<OsString> = osv(extra);
        args.push(OsString::from("hi.bin"));
        let mut io = MemIo::new("q");
        let rc = less_with_console(
            &args,
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 0);
        let out = raw(&io);
        assert!(out.contains(&0xFF), "{extra:?} -> {out:?}");
        // U+FFFD is EF BF BD; the lossy rewrite would have emitted it.
        assert!(
            !out.windows(3).any(|w| w == [0xEF, 0xBF, 0xBD]),
            "{extra:?} -> {out:?}"
        );
    }
}

/// R3(h): `-F` compares against the real screen height, not the fixed
/// 23-line window. A 4-line file fits a 5-row screen exactly (GNU keeps
/// one shell line: page_size = 5 - 1 = 4), so it quits and prints the
/// file; a 3-row screen gives page_size 2 and pages instead.
#[test]
fn quit_if_one_screen_uses_console_height() {
    let sc = ScratchCtx::new("less_f_height");
    fs::write(sc.path("four.txt"), b"l1\nl2\nl3\nl4\n").unwrap();

    let mut io = MemIo::new("");
    less_with_console(
        &osv(&["-F", "four.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 5),
    )
    .unwrap();
    assert_eq!(io.out(), "l1\nl2\nl3\nl4\n");

    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["-F", "four.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    assert!(io.out().starts_with("l1\nl2\n"), "{:?}", io.out());
    assert!(io.out().contains("four.txt"));
}

/// LINES/COLUMNS are the documented fallback when no console size is
/// injected (GNU screen.c scrsize()), so the gate and unit tests can pin
/// the -F boundary without a real console.
#[test]
fn quit_if_one_screen_reads_lines_env() {
    let sc = ScratchCtx::new("less_f_env");
    fs::write(sc.path("four.txt"), b"l1\nl2\nl3\nl4\n").unwrap();

    let mut short = MapEnv::new();
    short.set("LINES", "3");
    let ctx = Ctx::new(sc.path(""), &short);
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["-F", "four.txt"]),
        &mut io.split(),
        &ctx,
        &tty(),
        ConsoleSize::unknown(),
    )
    .unwrap();
    assert!(
        io.out().contains("four.txt"),
        "LINES=3 must page: {:?}",
        io.out()
    );

    let mut tall = MapEnv::new();
    tall.set("LINES", "10");
    let ctx = Ctx::new(sc.path(""), &tall);
    let mut io = MemIo::new("");
    less_with_console(
        &osv(&["-F", "four.txt"]),
        &mut io.split(),
        &ctx,
        &tty(),
        ConsoleSize::unknown(),
    )
    .unwrap();
    assert_eq!(io.out(), "l1\nl2\nl3\nl4\n");
}

/// R3(g): the restored go-to commands. A counted `g` jumps to that line;
/// `%` to the percentage; both are the predecessor's read_number_command.
#[test]
fn pager_commands_goto_line_and_percent() {
    let sc = ScratchCtx::new("less_goto");
    let body: String = (1..=20).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();

    let mut io = MemIo::new("10gq");
    less_with_console(
        &osv(&["n.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 6),
    )
    .unwrap();
    assert!(io.out().contains("line10"), "{:?}", io.out());

    let mut io = MemIo::new("50%q");
    less_with_console(
        &osv(&["n.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 6),
    )
    .unwrap();
    assert!(io.out().contains("line11"), "{:?}", io.out());
}

/// R3(g): backward search `?` wraps from the top to the last match, and
/// `N` reverses the last direction. The old stub had neither.
#[test]
fn pager_commands_backward_search_and_reverse() {
    let sc = ScratchCtx::new("less_search");
    fs::write(sc.path("m.txt"), b"aaa\nbbb\nccc\nbbb\nddd\n").unwrap();
    // ?bbb from line 0 wraps to the LAST bbb (line index 3).
    let mut io = MemIo::new("?bbb\rq");
    less_with_console(
        &osv(&["m.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    assert!(io.out().contains("bbb"), "{:?}", io.out());
    // The first page shows aaa/bbb; ddd is only reachable once the
    // wrap lands on the last match, so its presence proves the jump.
    assert!(io.out().contains("ddd"), "{:?}", io.out());
}

#[test]
fn empty_search_repeats_the_pattern_in_the_requested_direction() {
    let sc = ScratchCtx::new("less_repeat_search");
    // Leave enough context above each hit that searching from the top
    // of the screen would find the same hit again.
    let mut body = String::new();
    for marker in ["first", "second", "third"] {
        body.push_str(&"filler\n".repeat(8));
        body.push_str(&format!("HIT {marker}\n"));
    }
    body.push_str(&"filler\n".repeat(8));
    fs::write(sc.path("hits.txt"), body).unwrap();

    // less 710: empty / and ? reuse the pattern (including -i), and
    // n follows the new direction after the empty backward search.
    let mut io = MemIo::new("/hit\r/\r/\r?\rnNq");
    less_with_console(
        &osv(&["-i", "hits.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 7),
    )
    .unwrap();
    let out = io.out();
    let hits: Vec<_> = out
        .lines()
        .filter_map(|line| line.strip_prefix("HIT "))
        .collect();
    assert_eq!(
        hits,
        ["first", "second", "third", "second", "first", "second"]
    );
}

/// #2150/#2151: the prompt echoes (`/` plus the typed pattern, as GNU
/// less shows while typing), and a search miss reports
/// `Pattern not found` on the next prompt instead of silence.
#[test]
fn search_prompt_echoes_and_miss_is_reported() {
    let sc = ScratchCtx::new("less_echo");
    fs::write(sc.path("m.txt"), b"aaa\nbbb\nccc\n").unwrap();

    // Hit: the echoed prompt line `/bbb` must appear in the output.
    let mut io = MemIo::new("/bbb\rq");
    less_with_console(
        &osv(&["m.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    assert!(io.out().contains("/bbb"), "{:?}", io.out());

    // Miss: `Pattern not found` is drawn with the following prompt.
    let mut io = MemIo::new("/zzz\rq");
    less_with_console(
        &osv(&["m.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    assert!(io.out().contains("/zzz"), "{:?}", io.out());
    assert!(io.out().contains("Pattern not found"), "{:?}", io.out());
}

/// R3(g): `:n` / `:p` walk the file list (the predecessor's NextFile /
/// PrevFile actions).
#[test]
fn colon_next_and_prev_file() {
    let sc = ScratchCtx::new("less_nextfile");
    fs::write(sc.path("a.txt"), b"AAA\n").unwrap();
    fs::write(sc.path("b.txt"), b"BBB\n").unwrap();

    let mut io = MemIo::new(":n\rq");
    less_with_console(
        &osv(&["a.txt", "b.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert!(io.out().contains("AAA"), "{:?}", io.out());
    assert!(io.out().contains("BBB"), "{:?}", io.out());

    let mut io = MemIo::new(":n\r:p\rq");
    less_with_console(
        &osv(&["a.txt", "b.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    // `:n` then `:p` returns to the first file; the last prompt drawn
    // names it again.
    let out = io.out();
    let b_at = out.find("BBB").expect("second file drawn");
    let a_again = out[b_at..].find("AAA").map(|i| i + b_at);
    assert!(a_again.is_some(), "back on the first file: {out:?}");
}

#[test]
fn tty_reads_only_visited_operands() {
    let sc = ScratchCtx::new("less_lazy");
    fs::write(sc.path("a"), b"AAA\n").unwrap();
    fs::write(sc.path("b"), b"BBB\n").unwrap();
    let run = |keys: &str| {
        let mut io = MemIo::new(keys);
        let rc = less_with_console(
            &osv(&["a", "missing", "b"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 0);
        io
    };
    let quit = run("q");
    assert!(quit.out().contains("a (file 1 of 3) (END) - Next: missing"));
    assert_eq!(quit.err(), "");
    let jump = run("2:n\rq");
    assert!(jump.out().contains("BBB"));
    assert_eq!(jump.err(), "");
    for keys in [":n\r:p\rq", "2:n\r:p\rq"] {
        let io = run(keys);
        assert!(io.out().split_once("BBB").unwrap().1.contains("AAA"));
        assert_eq!(io.err(), "");
        assert_eq!(
            io.out()
                .matches("missing: No such file or directory")
                .count(),
            1
        );
        assert!(io.out().ends_with("a (file 1 of 2) (END) - Next: b"));
    }
}

#[test]
fn tty_later_stdin_is_document_before_keys() {
    // A single zero-length read separates the bridge's two phases.
    struct Feed(Option<std::io::Cursor<Vec<u8>>>, std::io::Cursor<Vec<u8>>);
    impl std::io::Read for Feed {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if let Some(doc) = &mut self.0 {
                let n = doc.read(buf)?;
                if n == 0 {
                    self.0 = None;
                }
                return Ok(n);
            }
            self.1.read(buf)
        }
    }
    let sc = ScratchCtx::new("less_stdin_keys");
    fs::write(sc.path("a"), b"FIRST\n").unwrap();
    let mut feed = Feed(
        Some(std::io::Cursor::new(b"qDOCUMENT\n".to_vec())),
        std::io::Cursor::new(b":n\r:p\r:n\rq".to_vec()),
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let rc = less_with_console(
        &osv(&["a", "-", "-"]),
        &mut winux_core::Io::new(&mut feed, &mut out, &mut err),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert!(err.is_empty());
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.matches("qDOCUMENT").count(), 2);
    assert_eq!(text.matches("FIRST").count(), 2);
}

/// R3(g): marks — `m`/`M` set, `'`+letter returns, `''` returns to the
/// previous position.
#[test]
fn pager_marks_round_trip() {
    let sc = ScratchCtx::new("less_marks");
    let body: String = (1..=30).map(|i| format!("row{i}\n")).collect();
    fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();
    // Go to line 20, mark 'a', go to line 1, jump back to 'a'.
    let mut io = MemIo::new("20gma g1g'aq");
    less_with_console(
        &osv(&["n.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 4),
    )
    .unwrap();
    // The mark jump redraws with row20 at the top and the bare
    // filename prompt after it (item 14: no line counter any more).
    let out = io.out();
    assert!(out.ends_with("row20\nrow21\nrow22\nn.txt"), "{:?}", out);
}

/// R3(c): an invalid `-z` value warns with GNU's wording and keeps going
/// (rc 0, file still printed), instead of silently falling back to 23.
#[test]
fn invalid_window_value_warns_and_continues() {
    let sc = ScratchCtx::new("less_zwarn");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    // (args, the token GNU echoes)
    let bad: &[(&[&str], &str)] = &[
        (&["-z", "abc"], "-z (--window)"),
        (&["-z", "+5"], "-z (--window)"),
    ];
    for (argv, token) in bad {
        let mut args = osv(argv);
        args.push(OsString::from("f.txt"));
        let mut io = MemIo::new("");
        let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{argv:?}");
        assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
        assert_eq!(
            io.err(),
            format!("Number is required after {token}\n"),
            "{argv:?}"
        );
    }
    // Attached bad values: GNU's scanner rescans the tail of the
    // failed argument, so the `b` of "abc" demands a number as well.
    for (argv, token) in [
        (&["-zabc"][..], "-z"),
        (&["--window=abc"][..], "window=abc"),
    ] {
        let mut args = osv(argv);
        args.push(OsString::from("f.txt"));
        let mut io = MemIo::new("");
        let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{argv:?}");
        assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
        assert_eq!(
            io.err(),
            format!("Number is required after {token}\nNumber is required after -b\n"),
            "{argv:?}"
        );
    }
    // `--window=` ends the token with a pending option: GNU consumes
    // the NEXT token as its value, so f.txt is eaten and the (empty)
    // stdin is what gets shown.
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["--window=", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "");
    assert_eq!(io.err(), "Number is required after -z (--window)\n");

    // GNU accepts a negative window silently (option.c allows `-` for
    // `-z`) and ignores trailing junk after the digits (`-z 5x` is 5).
    for ok in [
        &["-z", "-5"][..],
        &["-z", "5x"][..],
        &["-z", "0"][..],
        &["-z", "5"][..],
    ] {
        let mut args = osv(ok);
        args.push(OsString::from("f.txt"));
        let mut io = MemIo::new("");
        let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{ok:?}");
        assert_eq!(io.out(), "alpha\nbeta\n", "{ok:?}");
        assert!(io.err().is_empty(), "{ok:?} -> {:?}", io.err());
    }
}

#[test]
fn prompt_utf8_backspace_echo_and_nav_key_isolation() {
    let sc = ScratchCtx::new("less_prompt_utf8_nav");
    fs::write(sc.path("u.txt"), "café\nnext\nend\n".as_bytes()).unwrap();

    // Search for `caf` + `é` + Backspace + `é`, plus an Up arrow (`\x00U`)
    // inside the prompt which must be ignored rather than appending `k`.
    let mut io = MemIo::new("/café\x08é\x00U\rq");
    less_with_console(
        &osv(&["u.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 3),
    )
    .unwrap();
    let out = io.out();
    // Should match "café" (not "Pattern not found" from leaked `k` or broken UTF-8).
    assert!(
        !out.contains("Pattern not found"),
        "search should succeed without leaked nav key or corrupt UTF-8: {out:?}"
    );
    assert!(out.contains("\x08 \x08"), "backspace should erase: {out:?}");
}

/// Item 6: an unknown option is a warning in GNU's words, never a
/// fatal error; the file still displays and rc stays 0.
#[test]
fn unknown_option_warns_and_continues() {
    let sc = ScratchCtx::new("less_unknown");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    for (argv, msg) in [
        (
            &["--bogus"][..],
            "There is no --bogus option (\"less --help\" for help)\n",
        ),
        (
            &["-Y"][..],
            "There is no -Y option (\"less --help\" for help)\n",
        ),
    ] {
        let mut args = osv(argv);
        args.push(OsString::from("f.txt"));
        let mut io = MemIo::new("");
        let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{argv:?}");
        assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
        assert_eq!(io.err(), msg, "{argv:?}");
    }
}

/// Item 9: a value option left dangling at end of argv is the one
/// fatal parse error (rc 1, GNU's "Value is required after ..."),
/// and it pre-empts files that were already scanned. A flag given
/// an inline `=value` it cannot take is a warning, not help.
#[test]
fn missing_option_value_is_fatal() {
    let sc = ScratchCtx::new("less_noval");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    for (argv, msg) in [
        (&["-z"][..], "Value is required after -z (--window)\n"),
        (&["--window"][..], "Value is required after -z (--window)\n"),
        (&["--rscroll"][..], "Value is required after --rscroll\n"),
        (
            &["--line-num-width"][..],
            "Value is required after --line-num-width\n",
        ),
        (
            &["f.txt", "-z"][..],
            "Value is required after -z (--window)\n",
        ),
    ] {
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(argv), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1, "{argv:?}");
        assert_eq!(io.out(), "", "{argv:?}");
        assert_eq!(io.err(), msg, "{argv:?}");
    }
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["--help=1"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "");
    assert_eq!(
        io.err(),
        "The --help=1 option should not be followed by =\n"
    );
}

/// Item 11: the LESS environment variable is scanned as option text
/// before argv (a dangling value option there consumes the first
/// argv token, exactly like GNU's continuous scanner).
#[test]
fn less_env_var_is_scanned_before_argv() {
    let sc = ScratchCtx::new("less_env");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    let run = |less: &str| {
        let mut env = MapEnv::new();
        env.set("LESS", less);
        let ctx = Ctx::new(sc.path(""), &env);
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["f.txt"]), &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    };
    let (rc, out, err) = run("--bogus");
    assert_eq!(rc, 0);
    assert_eq!(out, "alpha\nbeta\n");
    assert_eq!(
        err,
        "There is no --bogus option (\"less --help\" for help)\n"
    );

    let (rc, out, err) = run("-z abc");
    assert_eq!(rc, 0);
    assert_eq!(out, "alpha\nbeta\n");
    assert_eq!(
        err,
        "Number is required after -z\nNumber is required after -b\n"
    );

    // f.txt is eaten as the pending -z value; stdin (empty) is shown.
    let (rc, out, err) = run("-z");
    assert_eq!(rc, 0);
    assert_eq!(out, "");
    assert_eq!(err, "Number is required after -z (--window)\n");
}

/// Items 4+5: multi-operand processing never aborts. Diagnostics for
/// operands before the first successful file go to stderr; once one
/// file has been shown, later diagnostics join stdout behind the
/// content. rc is 0 iff at least one file was shown.
#[test]
fn multi_file_failures_route_like_gnu() {
    let sc = ScratchCtx::new("less_multi");
    fs::write(sc.path("good.txt"), b"alpha\nbeta\n").unwrap();
    fs::create_dir(sc.path("adir")).unwrap();

    let mut io = MemIo::new("");
    let rc = less_cmd(
        &osv(&["good.txt", "missing.txt"]),
        &mut io.split(),
        &sc.ctx(),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert_eq!(
        io.out(),
        "alpha\nbeta\nmissing.txt: No such file or directory\n"
    );
    assert_eq!(io.err(), "");

    let mut io = MemIo::new("");
    let rc = less_cmd(
        &osv(&["missing.txt", "good.txt"]),
        &mut io.split(),
        &sc.ctx(),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(io.err(), "missing.txt: No such file or directory\n");

    let mut io = MemIo::new("");
    let rc = less_cmd(
        &osv(&["missing.txt", "missing2.txt"]),
        &mut io.split(),
        &sc.ctx(),
    )
    .unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.out(), "");
    assert_eq!(
        io.err(),
        "missing.txt: No such file or directory\nmissing2.txt: No such file or directory\n"
    );

    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["good.txt", "adir"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\nadir is a directory\n");
    assert_eq!(io.err(), "");
}

/// Item 4: a lone directory operand gets GNU's sentence, rc 1.
#[test]
fn directory_operand_message_is_gnu() {
    let sc = ScratchCtx::new("less_dir");
    fs::create_dir(sc.path("adir")).unwrap();
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["adir"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.out(), "");
    assert_eq!(io.err(), "adir is a directory\n");
}

/// Item 10: a non-regular file is refused unless -f/--force is given.
#[test]
fn non_regular_file_needs_force() {
    let sc = ScratchCtx::new("less_nonreg");
    #[cfg(windows)]
    let (dev, msg) = ("NUL", "NUL is not a regular file (use -f to see it)\n");
    #[cfg(not(windows))]
    let (dev, msg) = (
        "/dev/null",
        "/dev/null is not a regular file (use -f to see it)\n",
    );
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&[dev]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.err(), msg);
    for flag in ["-f", "--force"] {
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&[flag, dev]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{flag}");
        assert_eq!(io.out(), "", "{flag}");
        assert_eq!(io.err(), "", "{flag}");
    }
}

/// Item 12: no operand on a tty is GNU's one-liner, rc 1, no usage.
#[test]
fn missing_filename_message_is_gnu() {
    let sc = ScratchCtx::new("less_noname");
    let mut io = MemIo::new("");
    let rc = less_with_console(
        &osv(&[]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.out(), "");
    assert_eq!(io.err(), "Missing filename (\"less --help\" for help)\n");
}

/// Item 14: the first-screen prompt is the bare filename (plus the
/// GNU suffixes only): no ':', no line counter, no key hints.
#[test]
fn prompt_is_gnu_short_form() {
    let sc = ScratchCtx::new("less_prompt");
    let body: String = (1..=30).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();
    fs::write(sc.path("a.txt"), b"one\ntwo\nthree\n").unwrap();
    fs::write(sc.path("b.txt"), b"four\nfive\n").unwrap();

    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["n.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 6),
    )
    .unwrap();
    let out = io.out();
    assert!(out.ends_with("n.txt"), "{out:?}");
    assert!(!out.contains("lines "), "{out:?}");
    assert!(!out.contains(":n.txt"), "{out:?}");

    // Whole file on screen: the prompt gains only " (END)".
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["a.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert!(io.out().ends_with("a.txt (END)"), "{:?}", io.out());

    // Multi-file at EOF of a non-final file: position and Next join.
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["a.txt", "b.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert!(
        io.out().contains("a.txt (file 1 of 2) (END) - Next: b.txt"),
        "{:?}",
        io.out()
    );
}

/// Item 2: a user-set width pads to that width plus one space.
#[test]
fn line_num_width_four_uses_space_separator() {
    let sc = ScratchCtx::new("less_width4");
    fs::write(sc.path("a.txt"), b"first\nsecond\n").unwrap();
    let mut io = MemIo::new("");
    let rc = less_with_console(
        &osv(&["-F", "-N", "--line-num-width=4", "a.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "   1 first\n   2 second\n");
}

#[test]
fn command_mode_special_navigation_keys_move() {
    let sc = ScratchCtx::new("less_nav_keys");
    let body: String = (1..=10).map(|i| format!("row{i}\n")).collect();
    fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();

    // Down (`\x00D`), End (`\x00E`), Home (`\x00H`), Quit (`q`)
    let mut io = MemIo::new("\x00D\x00E\x00Hq");
    less_with_console(
        &osv(&["n.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 4),
    )
    .unwrap();
    let out = io.out();
    assert!(out.contains("row10"), "End should reach last line: {out:?}");
    // Home redraws from row1; the draw ends with the bare prompt.
    assert!(
        out.ends_with("row1\nrow2\nrow3\nn.txt"),
        "Home should return to top: {out:?}"
    );
}

/// REWORK (CodeRabbit Major-adjacent Minor 2): GNU's main loop checks
/// for the exact `--` token BEFORE the pending-option check, so a
/// dangling value option is never fed `--` as its value; the option
/// stays pending and the run ends with "Value is required" (rc 1,
/// nothing shown). A second `--` is swallowed the same way (main.c
/// checks every argv token), never treated as an operand.
#[test]
fn dashdash_is_never_a_pending_value() {
    let sc = ScratchCtx::new("less_dd_pending");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();

    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-z", "--", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.out(), "");
    assert_eq!(io.err(), "Value is required after -z (--window)\n");

    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["--", "--", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(io.err(), "");

    // A satisfied pending option before `--` is unaffected.
    let mut io = MemIo::new("");
    let rc = less_cmd(
        &osv(&["-z", "5", "--", "f.txt"]),
        &mut io.split(),
        &sc.ctx(),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(io.err(), "");
}

/// REWORK (Minor 3): GNU decides the pending carry on the character
/// immediately after the option (`*s == '\0'` in option.c), BEFORE
/// getnumc skips blanks. A value option followed only by blanks
/// therefore fails inside its own string — warning, no carry — and
/// the next argv token stays an operand. Bare end-of-string still
/// carries (pinned by less_env_var_is_scanned_before_argv).
#[test]
fn trailing_blanks_do_not_carry_a_pending_value() {
    let sc = ScratchCtx::new("less_trailblank");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    let run = |less: &str| {
        let mut env = MapEnv::new();
        env.set("LESS", less);
        let ctx = Ctx::new(sc.path(""), &env);
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["f.txt"]), &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    };
    let (rc, out, err) = run("-z ");
    assert_eq!(rc, 0);
    assert_eq!(out, "alpha\nbeta\n");
    assert_eq!(err, "Number is required after -z\n");

    let (rc, out, err) = run("--window ");
    assert_eq!(rc, 0);
    assert_eq!(out, "alpha\nbeta\n");
    assert_eq!(err, "Number is required after window \n");

    let (rc, out, err) = run("--rscroll ");
    assert_eq!(rc, 0);
    assert_eq!(out, "alpha\nbeta\n");
    assert_eq!(err, "Value is required after rscroll \n");

    // Same shape as an argv token (a quoted "-z " is one token).
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-z ", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(io.err(), "Number is required after -z\n");
}

#[test]
fn non_first_h_is_max_back_scroll_not_help() {
    let sc = ScratchCtx::new("less_nh");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-Nh", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "");
    assert_eq!(
        io.err(),
        "Number is required after -h (--max-back-scroll)\n"
    );

    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-h"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), HELP);
    assert!(io.err().is_empty());

    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["--max-back-scroll"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.err(), "Value is required after -h (--max-back-scroll)\n");
    for args in [vec!["-h", "2"], vec!["--max-back-scroll=2"]] {
        let mut io = MemIo::new("first\nsecond\n");
        let rc = less_cmd(&osv(&args), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(
            (rc, io.out(), io.err()),
            (0, "first\nsecond\n".into(), String::new())
        );
    }
}

#[test]
fn cat_starts_after_modeline_scan() {
    let sc = ScratchCtx::new("less-modelines");
    for (n, expected) in [(0, "one\ntwo"), (1, "two"), (2, ""), (9, "")] {
        let mut io = MemIo::new("one\ntwo");
        let rc = less_cmd(
            &osv(&[&format!("--modelines={n}")]),
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), expected);
    }
}

/// REWORK (Minor 5): a freshly typed short option this port does not
/// implement warns per item 6 and abandons its string — it must not
/// silently swallow the following operand as its value (the way the
/// failed-value rescan does, whose behaviour is pinned separately by
/// invalid_window_value_warns_and_continues).
#[test]
fn fresh_unsupported_short_options_warn_and_keep_operands() {
    let sc = ScratchCtx::new("less_fresh_unsupported");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    for argv in [
        &["-X", "f.txt"][..],
        &["-Np", "alpha", "f.txt"],
        &["-palpha", "f.txt"],
    ] {
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(argv), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{argv:?}");
        assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
        assert_eq!(io.err(), "", "{argv:?}");
    }
    // `-b` warns too; its would-be value `5` then stands as an
    // operand in its own right (and is reported missing), while the
    // real file still displays.
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-b", "5", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(
        io.err(),
        "There is no -b option (\"less --help\" for help)\n5: No such file or directory\n"
    );
}

/// REWORK (Minor 1): -e/-E and -i/-I are single tri-state settings in
/// GNU (opttbl.c: one ovar per pair); a later spelling REPLACES the
/// earlier one across the LESS -> argv boundary, it does not add to
/// it. Pinned behaviourally: with a file that exactly fills one
/// screen, -E quits before reading any key, -e does not.
#[test]
fn triple_pairs_replace_across_less_and_argv() {
    let sc = ScratchCtx::new("less_triple");
    fs::write(sc.path("f.txt"), b"l1\nl2\nl3\nl4\nl5\n").unwrap();
    let run = |less: &str, argv: &[&str]| {
        let mut env = MapEnv::new();
        env.set("LESS", less);
        let ctx = Ctx::new(sc.path(""), &env);
        let mut io = MemIo::new("j");
        less_with_console(
            &osv(argv),
            &mut io.split(),
            &ctx,
            &tty(),
            ConsoleSize::new(80, 6),
        )
        .unwrap();
        io.input.position()
    };
    // LESS=-E replaced by argv -e: the pager reads the `j` key.
    assert_eq!(run("-E", &["-e", "f.txt"]), 1);
    // LESS=-e replaced by argv -E: quits at first EOF, key unread.
    assert_eq!(run("-e", &["-E", "f.txt"]), 0);
}

/// REWORK (Minor 1, search half): LESS=-I replaced by argv -i means
/// smart case: an uppercase pattern no longer matches lowercase text.
#[test]
fn triple_pair_search_case_replacement() {
    let sc = ScratchCtx::new("less_triple_search");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    let mut env = MapEnv::new();
    env.set("LESS", "-I");
    let ctx = Ctx::new(sc.path(""), &env);
    let mut io = MemIo::new("/ALPHA\rq");
    less_with_console(
        &osv(&["-i", "f.txt"]),
        &mut io.split(),
        &ctx,
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert!(
        io.out().contains("Pattern not found"),
        "smart-case -i must not match ALPHA against alpha: {:?}",
        io.out()
    );
}

/// REWORK (Minor 6): a metadata failure that is not "not found" and
/// does not identify a Windows device keeps its filesystem reason;
/// the not-a-regular-file refusal is only for confirmed non-regular
/// files and narrowly identified devices.
#[test]
fn metadata_errors_keep_reason_unless_device() {
    let sc = ScratchCtx::new("less_meta_reason");
    fs::create_dir(sc.path("adir")).unwrap();
    // An invalid filename character: metadata fails with
    // ERROR_INVALID_NAME on Windows — not a device, not a
    // non-regular file; GNU's face is the reason string.
    #[cfg(windows)]
    {
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["foo|bar"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "foo|bar: Invalid argument\n");
        // A device name in a non-final position still refuses.
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["adir/NUL"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(
            io.err(),
            "adir/NUL is not a regular file (use -f to see it)\n"
        );
    }
}

/// REWORK (Minor 7): `=` and Ctrl-G report the file position in GNU
/// 710's equals-message shape (prompt.c e_proto), separately from
/// the short prompt: name, file position in the list, line range,
/// byte range, then (END) at EOF or the percentage otherwise.
/// Oracle captures (pty, 80x30): first screen of a 200-line file
/// "big.txt lines 1-29/200 byte 194/1492 13%", at EOF
/// "big.txt lines 172-200/200 byte 1492/1492 (END)".
#[test]
fn eq_key_reports_file_position() {
    let sc = ScratchCtx::new("less_eq");
    let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();

    let mut io = MemIo::new("=q");
    less_with_console(
        &osv(&["many.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 30),
    )
    .unwrap();
    assert!(
        io.out().contains("many.txt lines 1-29/60 byte 194/411 47%"),
        "{:?}",
        io.out()
    );

    let mut io = MemIo::new("G=q");
    less_with_console(
        &osv(&["many.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 30),
    )
    .unwrap();
    assert!(
        io.out()
            .contains("many.txt lines 32-60/60 byte 411/411 (END)"),
        "{:?}",
        io.out()
    );
}

/// REWORK (Minor 7, constructor pins): the equals message's exact
/// composition, including the segments GNU omits — no name for
/// stdin, no lines segment for an empty file.
#[test]
fn eq_status_text_shapes() {
    assert_eq!(
        super::eq_status_text("a.txt", 0, 2, 0, 2, 3, 17, 17, true, true),
        "a.txt (file 1 of 2) lines 1-3/3 byte 17/17 (END)"
    );
    assert_eq!(
        super::eq_status_text("big.txt", 0, 1, 0, 28, 200, 194, 1492, false, true),
        "big.txt lines 1-29/200 byte 194/1492 13%"
    );
    assert_eq!(
        super::eq_status_text("empty.txt", 0, 1, 0, 0, 0, 0, 0, true, true),
        "empty.txt byte 0/0 (END)"
    );
    assert_eq!(
        super::eq_status_text("-", 0, 1, 0, 2, 3, 17, 17, true, true),
        "lines 1-3/3 byte 17/17 (END)"
    );
    // With the range suppressed (`-n`), only the byte segment
    // remains (oracle pty shape for -n).
    assert_eq!(
        super::eq_status_text("big.txt", 0, 1, 0, 28, 200, 194, 1492, false, false),
        "big.txt byte 194/1492 13%"
    );
    assert_eq!(
        super::eq_status_text("-", 0, 1, 0, 2, 3, 17, 17, true, false),
        "byte 17/17 (END)"
    );
    // Byte offsets run through each line's newline; a final
    // unterminated line ends at the content length.
    let content = b"a\nbb\nccc";
    assert_eq!(super::byte_offset_after_line(content, 0), 2);
    assert_eq!(super::byte_offset_after_line(content, 1), 5);
    assert_eq!(super::byte_offset_after_line(content, 2), 8);
    assert_eq!(super::byte_offset_after_line(b"", 0), 0);
}

/// REWORK (Minor 8): GNU's getnumc rejects a number past INT_MAX
/// ("Number too large in ...") and does not store it; the
/// --line-num-width handler additionally resets a stored width over
/// 16 to the default 7 with its own warning (optfunc.c). And
/// rendering must not reserve line-number padding capacity when
/// numbering is off.
#[test]
fn oversized_numbers_are_rejected_gnu_style() {
    let sc = ScratchCtx::new("less_bignum");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    for (argv, err) in [
        (
            &["--line-num-width=999999999999999999999", "f.txt"][..],
            "Number too large in line-num-width=999999999999999999999\n",
        ),
        (
            &["--line-num-width", "999999999999999999999", "f.txt"][..],
            "Number too large in --line-num-width\n",
        ),
        (
            &["-z", "999999999999999999999", "f.txt"][..],
            "Number too large in -z (--window)\n",
        ),
    ] {
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(argv), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0, "{argv:?}");
        assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
        assert_eq!(io.err(), err, "{argv:?}");
    }

    // Width 20 is stored by getnumc but reset to the default 7 by
    // the option handler, with GNU's warning; rendering uses 7.
    let body: String = (1..=30).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["-N", "--line-num-width=20", "n.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert_eq!(io.err(), "Line number width must not be larger than 16\n");
    assert_eq!(io.out().split('\n').next(), Some("      1 line1"));

    // render_line with numbering off must not reserve the width.
    let cfg = super::Config {
        quit_at_eof: false,
        quit_first_eof: false,
        quit_one_screen: false,
        ignore_case: false,
        ignore_case_all: false,
        show_line_numbers: false,
        suppress_line_numbers: false,
        chop_long_lines: false,
        window_size: 0,
        file_size: false,
        line_num_width: usize::MAX,
        rscroll: ">".to_string(),
        display: super::DisplayOptions::default(),
        force: false,
        default_stdin: false,
        files: vec![],
    };
    assert_eq!(super::render_line(&cfg, 0, b"raw", 80), b"raw".to_vec());
}

/// REWORK (Minor 9): `any_ok` (which routes later diagnostics to
/// stdout and makes rc 0) may only be set after stdout actually
/// accepted the file. With a broken stdout, the missing-file
/// diagnostic stays on stderr and rc stays 1 — the pre-#2213 face.
#[test]
fn stdout_failure_does_not_flip_diagnostic_routing() {
    struct FailWrite;
    impl std::io::Write for FailWrite {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "closed",
            ))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let sc = ScratchCtx::new("less_broken_stdout");
    fs::write(sc.path("good.txt"), b"alpha\nbeta\n").unwrap();
    let mut stdin = std::io::Cursor::new(Vec::new());
    let mut out = FailWrite;
    let mut err: Vec<u8> = Vec::new();
    let mut io = winux_core::Io::new(&mut stdin, &mut out, &mut err);
    let rc = less_cmd(&osv(&["good.txt", "missing.txt"]), &mut io, &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(
        String::from_utf8_lossy(&err),
        "missing.txt: No such file or directory\n"
    );
}

/// REWORK (Minor 10): the EOF prompt's Next segment names the next
/// operand as given — `-` for stdin stays `-` (GNU prompt.c uses
/// the operand's filename); only the CURRENT stdin document hides
/// its own name.
#[test]
fn next_operand_dash_is_shown_verbatim() {
    let sc = ScratchCtx::new("less_next_dash");
    fs::write(sc.path("a.txt"), b"one\ntwo\nthree\n").unwrap();
    let mut io = MemIo::new("stdin\n");
    less_with_console(
        &osv(&["a.txt", "-"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 24),
    )
    .unwrap();
    assert!(
        io.out().contains("a.txt (file 1 of 2) (END) - Next: -"),
        "{:?}",
        io.out()
    );
}

/// REWORK-2 (item 1): an in-string `--` word is not an
/// end-of-options marker. GNU's scan_option looks the empty long
/// name up and warns (`There is no -- option`, with the rest of
/// the string as the printopt); only an exact `--` argv token
/// ends option scanning (main.c). A `--` inside LESS must
/// therefore neither pass silently nor poison the argv scan.
#[test]
fn in_string_dashdash_is_an_unknown_option_not_a_marker() {
    let sc = ScratchCtx::new("less_dd_word");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    let run = |less: &str, argv: &[&str]| {
        let mut env = MapEnv::new();
        env.set("LESS", less);
        let ctx = Ctx::new(sc.path(""), &env);
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(argv), &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    };
    // LESS='--': GNU warns about the empty name; argv -N is
    // still scanned as an option (no "-N: No such file" line).
    let (rc, out, err) = run("--", &["-N", "f.txt"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "alpha\nbeta\n");
    assert_eq!(err, "There is no -- option (\"less --help\" for help)\n");
    // The printopt is the whole remainder of the string.
    let (rc, out, err) = run("-- --bogus", &["f.txt"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "alpha\nbeta\n");
    assert_eq!(
        err,
        "There is no -- --bogus option (\"less --help\" for help)\n"
    );
    // Same shape inside a single multi-word argv token.
    let mut io = MemIo::new("");
    let rc = less_cmd(
        &osv(&["-N -- --bogus", "f.txt"]),
        &mut io.split(),
        &sc.ctx(),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(
        io.err(),
        "There is no -- --bogus option (\"less --help\" for help)\n"
    );
}

/// REWORK-2 (item 3): GNU's `-+X` / `--+name` reset prefix
/// (option.c's set_default). Flags and triple pairs return to
/// their defaults; number/string options ignore set_default in
/// 710 (option.c consults it only for O_BOOL/O_TRIPLE, and the
/// -z scroll size was pty-verified), so `-+z5` must behave
/// exactly like `-z5`.
#[test]
fn dash_plus_resets_flags_and_triples() {
    let sc = ScratchCtx::new("less_plus_reset");
    let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
    let first_line = |env_less: Option<&str>, argv: &[&str]| {
        let mut env = MapEnv::new();
        if let Some(l) = env_less {
            env.set("LESS", l);
        }
        let ctx = Ctx::new(sc.path(""), &env);
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(argv),
            &mut io.split(),
            &ctx,
            &tty(),
            ConsoleSize::new(80, 30),
        )
        .unwrap();
        (
            io.out().split('\n').next().unwrap_or("").to_string(),
            io.err(),
        )
    };
    // LESS=-N, then -+N in argv: numbering is back off.
    let (first, err) = first_line(Some("-N"), &["-+N", "many.txt"]);
    assert_eq!(first, "line1");
    assert_eq!(err, "");
    // Same within argv alone, and the long spelling.
    let (first, err) = first_line(None, &["-N", "-+N", "many.txt"]);
    assert_eq!(first, "line1");
    assert_eq!(err, "");
    let (first, err) = first_line(Some("-N"), &["--+LINE-NUMBERS", "many.txt"]);
    assert_eq!(first, "line1");
    assert_eq!(err, "");
    // A set AFTER the reset wins.
    let (first, err) = first_line(None, &["-+N", "-N", "many.txt"]);
    assert_eq!(first, "      1 line1");
    assert_eq!(err, "");
}

/// REWORK-2 (item 3, shapes): a bare `-+` is silent (oracle);
/// a `+` in letter position is GNU's plus-option, which demands
/// a value string (`Value is required after -+`) and otherwise
/// swallows the rest of the string silently; `-+z5` is
/// indistinguishable from `-z5` on the scroll face.
#[test]
fn dash_plus_value_and_plus_option_shapes() {
    let sc = ScratchCtx::new("less_plus_shapes");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
    // Bare `-+` is silent.
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-+", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(io.err(), "");
    // `+` in letter position with nothing after it warns for a
    // value; with a value it swallows it silently.
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-N+", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(io.err(), "Value is required after -+\n");
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["-N+G", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "alpha\nbeta\n");
    assert_eq!(io.err(), "");
    // `-+z5` scrolls exactly like `-z5`, unlike the default.
    let scroll_out = |argv: &[&str]| {
        let mut io = MemIo::new(" q");
        less_with_console(
            &osv(argv),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 30),
        )
        .unwrap();
        io.out()
    };
    assert_eq!(
        scroll_out(&["-+z5", "many.txt"]),
        scroll_out(&["-z5", "many.txt"])
    );
    assert_ne!(scroll_out(&["-z5", "many.txt"]), scroll_out(&["many.txt"]));
}

/// REWORK-2 (item 4): a rescanned string option left dangling
/// is the scan's fatal missing-value outcome, reported under
/// its GNU opt_desc (oracle: `less f.txt -zp` -> "Number is
/// required after -z" + "Value is required after -p
/// (--pattern)", rc 1, nothing shown). A value actually
/// supplied through the carry still just clears it (oracle:
/// LESS='-zp' eats the next argv token as the pattern).
#[test]
fn rescanned_string_option_missing_value_is_fatal() {
    let sc = ScratchCtx::new("less_zp");
    fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["f.txt", "-zp"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(io.out(), "");
    assert_eq!(
        io.err(),
        "Number is required after -z\nValue is required after -p (--pattern)\n"
    );
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["f.txt", "-zP"]), &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    assert_eq!(
        io.err(),
        "Number is required after -z\nValue is required after -P (--prompt)\n"
    );
    // The carry satisfies it: LESS='-zp' consumes f.txt as the
    // pattern value; stdin (empty) is shown instead.
    let mut env = MapEnv::new();
    env.set("LESS", "-zp");
    let ctx = Ctx::new(sc.path(""), &env);
    let mut io = MemIo::new("");
    let rc = less_cmd(&osv(&["f.txt"]), &mut io.split(), &ctx).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "");
    assert_eq!(io.err(), "Number is required after -z\n");
}

/// REWORK-2 (item 5): a reserved name as the leaf under a
/// plain FILE is not a device path — Win32 device magic
/// reaches the leaf only when the parent resolves to a
/// directory. GNU's face for the same shape is the filesystem
/// reason (`regular/NUL: Not a directory` on the oracle); the
/// port keeps its reason instead of the "use -f" diagnostic.
/// A leaf under a real directory (adir/NUL, pinned above)
/// still refuses as a device.
#[test]
fn device_leaf_under_a_plain_file_keeps_reason() {
    let sc = ScratchCtx::new("less_dev_leaf");
    #[cfg(windows)]
    {
        fs::write(sc.path("regular"), b"x\n").unwrap();
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["regular/NUL"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        let err = io.err();
        assert!(err.starts_with("regular/NUL: "), "{err:?}");
        assert!(!err.contains("is not a regular file"), "{err:?}");
    }
}

/// REWORK-2 (item 6): `-n` suppresses the line range in the
/// equals message but keeps the byte position (GNU prompt.c:
/// the %lt-%lb segment is gated on `linenums`; oracle pty:
/// default "big.txt lines 1-29/200 byte 194/1492 13%", with
/// -n "big.txt byte 194/1492 13%"). -N and the default keep
/// the range (pinned by eq_key_reports_file_position).
#[test]
fn eq_prompt_omits_lines_segment_with_dash_n() {
    let sc = ScratchCtx::new("less_eq_nonum");
    let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
    let mut io = MemIo::new("=q");
    less_with_console(
        &osv(&["-n", "many.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 30),
    )
    .unwrap();
    assert!(
        io.out().contains("many.txt byte 194/411 47%"),
        "{:?}",
        io.out()
    );
    assert!(!io.out().contains("lines 1-29/60"), "{:?}", io.out());
}

/// REWORK-2 (item 7): the equals status is built from the
/// page actually drawn, not from the snapshot at key-press
/// time. In follow mode the file is reloaded at the top of
/// the next pass; if it shrank after `=` was pressed, the
/// status must describe the reloaded page. The key reader
/// truncates the file as it delivers the `=` byte — exactly
/// "between the key press and the next reload".
#[test]
fn eq_status_is_built_from_the_drawn_page() {
    struct TruncateOnEq {
        keys: std::io::Cursor<Vec<u8>>,
        path: std::path::PathBuf,
        done: bool,
    }
    impl std::io::Read for TruncateOnEq {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.done {
                let pos = self.keys.position() as usize;
                if self.keys.get_ref().get(pos) == Some(&b'=') {
                    let body: String = (1..=10).map(|i| format!("line{i}\n")).collect();
                    fs::write(&self.path, body.as_bytes()).unwrap();
                    self.done = true;
                }
            }
            self.keys.read(buf)
        }
    }
    let sc = ScratchCtx::new("less_eq_stale");
    let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
    fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
    let mut stdin = TruncateOnEq {
        keys: std::io::Cursor::new(b"F=q".to_vec()),
        path: sc.path("many.txt"),
        done: false,
    };
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let mut io = winux_core::Io::new(&mut stdin, &mut out, &mut err);
    less_with_console(
        &osv(&["many.txt"]),
        &mut io,
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 30),
    )
    .unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    assert!(
        out.contains("many.txt lines 1-10/10 byte 61/61 (END)"),
        "{out:?}"
    );
    assert!(!out.contains("lines 32-60/60"), "{out:?}");
}

/// REWORK-2 (item 8, oracle-checked rebuttal pin): GNU 710
/// does not re-judge a file by delivery. Probes on the 710
/// oracle: a small no-trailing-newline file under a zero
/// file-size limit (its bytes fail only at flush) and a
/// 40 KB file written to /dev/full (write syscalls fail
/// outright) both exit 0, with the next missing-file
/// diagnostic routed to stdout — a file counts as shown once
/// less has processed it, and the exit flush is as unchecked
/// there as the Io contract leaves it here. Routing therefore
/// follows write() results only (previous round's pin); a
/// writer whose write succeeds but whose flush fails keeps
/// GNU's routing and rc.
#[test]
fn flush_failure_after_accepted_write_keeps_gnu_routing() {
    struct FlushFailWrite {
        sink: Vec<u8>,
    }
    impl std::io::Write for FlushFailWrite {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.sink.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "flush failed",
            ))
        }
    }
    let sc = ScratchCtx::new("less_flush_fail");
    fs::write(sc.path("good.txt"), b"alpha\nbeta").unwrap();
    let mut stdin = std::io::Cursor::new(Vec::new());
    let mut out = FlushFailWrite { sink: Vec::new() };
    let mut err: Vec<u8> = Vec::new();
    let mut io = winux_core::Io::new(&mut stdin, &mut out, &mut err);
    let rc = less_cmd(&osv(&["good.txt", "missing.txt"]), &mut io, &sc.ctx()).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(String::from_utf8_lossy(&err), "");
    assert_eq!(
        String::from_utf8_lossy(&out.sink),
        "alpha\nbetamissing.txt: No such file or directory\n"
    );
}

#[test]
fn wrap_rows_follows_the_terminal() {
    // Exactly the width stays on one row (delayed wrap); one more wraps.
    assert_eq!(wrap_rows(b"abcd", 4, usize::MAX), (1, 4));
    assert_eq!(wrap_rows(b"abcde", 4, usize::MAX), (2, 5));
    assert_eq!(wrap_rows(b"", 4, usize::MAX), (1, 0));
    // The cut is the byte length of the first `limit` rows.
    assert_eq!(wrap_rows(b"abcdefghij", 4, 2), (3, 8));
    // A tab runs to the next stop of 8 and never wraps by itself.
    assert_eq!(wrap_rows(b"a\tb", 10, usize::MAX), (1, 3));
    assert_eq!(wrap_rows(b"a\tb", 8, usize::MAX), (2, 3));
    // A wide character that misses the last column moves down.
    assert_eq!(wrap_rows("abc\u{4E2D}".as_bytes(), 4, usize::MAX), (2, 6));
    // Undecodable bytes count one column each.
    assert_eq!(wrap_rows(b"\xff\xfe\xfd", 2, usize::MAX), (2, 3));
}

#[test]
fn row_navigation_helpers() {
    let rows = [1, 3, 1, 1, 2];
    assert_eq!(top_forward(&rows, 0, 4), 2);
    // A line taller than the budget still advances one line.
    assert_eq!(top_forward(&rows, 1, 2), 2);
    assert_eq!(top_back(&rows, 4, 2, true), 2);
    assert_eq!(top_back(&rows, 2, 2, true), 1);
    assert_eq!(top_back(&rows, 2, 2, false), 2);
    assert_eq!(top_back(&rows, 3, 0, true), 3);
    assert_eq!(max_top_for(&rows, 4), 2);
    assert_eq!(max_top_for(&[9], 4), 0);
    assert_eq!(max_top_for(&[], 4), 0);
}

/// Wrapped lines take several screen rows; a page counted in lines
/// overflowed the screen and scrolled its first lines away.
#[test]
fn wrapped_lines_keep_the_first_page_on_screen() {
    let sc = ScratchCtx::new("less_wrap");
    let body: String = (1..=30)
        .map(|i| format!("L{i:02} {}\n", "x".repeat(60)))
        .collect();
    fs::write(sc.path("long.txt"), body.as_bytes()).unwrap();
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["long.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(40, 10),
    )
    .unwrap();
    let out = io.out();
    // 9 rows: L01-L04 take two rows each, L05 is cut to its first row.
    let (page, prompt) = out.rsplit_once('\n').unwrap();
    assert_eq!(prompt, "long.txt");
    let screen_rows: usize = page
        .split('\n')
        .map(|l| wrap_rows(l.as_bytes(), 40, usize::MAX).0)
        .sum();
    assert_eq!(screen_rows, 9, "{out:?}");
    assert!(out.starts_with("L01 "), "{out:?}");
    assert!(out.contains("\nL05 "), "{out:?}");
    assert!(!out.contains("L06"), "{out:?}");

    // `-F` counts rows too: three lines that wrap into 6 rows do not
    // fit a 5-row screen, so the pager stays.
    fs::write(
        sc.path("three.txt"),
        "x".repeat(70) + "\n" + &"y".repeat(70) + "\nz\n",
    )
    .unwrap();
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["-F", "three.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(40, 5),
    )
    .unwrap();
    assert!(io.out().ends_with("three.txt"), "{:?}", io.out());
}

/// Paging forward resumes at the first line not fully shown, and
/// each redraw first erases the previous prompt.
#[test]
fn page_forward_over_wrapped_lines_clears_the_prompt() {
    let sc = ScratchCtx::new("less_wrap_page");
    let body: String = (1..=30)
        .map(|i| format!("L{i:02} {}\n", "x".repeat(60)))
        .collect();
    fs::write(sc.path("long.txt"), body.as_bytes()).unwrap();
    let mut io = MemIo::new(" q");
    less_with_console(
        &osv(&["long.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(40, 10),
    )
    .unwrap();
    let out = io.out();
    assert!(out.contains("long.txt\r\x1b[KL05 "), "{out:?}");
}

/// Piped input has no name; the prompt is GNU's bare ":" and
/// "(END)" without a separating space.
#[test]
fn stdin_prompt_is_a_colon() {
    let sc = ScratchCtx::new("less_stdin_prompt");
    let body: String = (1..=30).map(|i| format!("line{i}\n")).collect();
    let mut io = MemIo::new(&(body + "q"));
    less_with_console(
        &[],
        &mut io.split(),
        &sc.ctx(),
        &StdioMeta::with_tty([false, true, false]),
        ConsoleSize::new(80, 6),
    )
    .unwrap();
    assert!(io.out().ends_with("line5\n:"), "{:?}", io.out());

    let mut io = MemIo::new("one\ntwo\nq");
    less_with_console(
        &[],
        &mut io.split(),
        &sc.ctx(),
        &StdioMeta::with_tty([false, true, false]),
        ConsoleSize::new(80, 6),
    )
    .unwrap();
    assert!(io.out().ends_with("\n(END)"), "{:?}", io.out());
}

#[test]
fn wrap_rows_skips_escapes_and_follows_cursor_controls() {
    // Colors take no columns and a sequence is never cut apart.
    assert_eq!(wrap_rows(b"\x1b[31mabcd\x1b[0m", 4, usize::MAX), (1, 13));
    assert_eq!(wrap_rows(b"\x1b[31mabcde\x1b[0m", 4, 1), (2, 9));
    assert_eq!(wrap_rows(b"\x1b]0;title\x07ab", 4, usize::MAX), (1, 12));
    // CR returns to column 0, BS steps back (man-page overstrike).
    assert_eq!(wrap_rows(b"abcd\rX", 4, usize::MAX), (1, 6));
    assert_eq!(
        wrap_rows(b"a\x08ab\x08bc\x08cd\x08d", 4, usize::MAX),
        (1, 12)
    );
    // East Asian Wide symbols outside the CJK blocks count two.
    assert_eq!(wrap_rows("abc\u{2705}".as_bytes(), 4, usize::MAX), (2, 6));
}

/// Search context never takes the rows the matching line needs.
#[test]
fn search_context_leaves_room_for_a_tall_match() {
    // Lines: 3 rows, 8 rows (the match), then ten short lines.
    let mut rows = vec![3, 8];
    rows.extend([1; 10]);
    let max_top = max_top_for(&rows, 9);
    assert_eq!(top_for_match(&rows, 1, max_top, 9), 1);
    // A short match keeps its page/3 context.
    assert_eq!(top_for_match(&rows, 5, max_top, 9), 2);
}

/// A single line taller than the page still reaches EOF, so `-E`
/// quits and the prompt shows (END).
#[test]
fn oversized_final_line_reaches_eof() {
    let sc = ScratchCtx::new("less_tall_eof");
    fs::write(sc.path("one.txt"), "y".repeat(41) + "\n").unwrap();
    let mut io = MemIo::new("");
    let rc = less_with_console(
        &osv(&["-E", "one.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(10, 5),
    )
    .unwrap();
    assert_eq!(rc, 0);
    assert!(io.out().ends_with("one.txt (END)"), "{:?}", io.out());
}

/// A colored line cut at the page bottom resets the rendition
/// before the prompt.
#[test]
fn cut_colored_line_resets_rendition() {
    let sc = ScratchCtx::new("less_cut_color");
    let line = format!("\x1b[31m{}\x1b[0m\nnext\n", "x".repeat(50));
    fs::write(sc.path("c.txt"), line.as_bytes()).unwrap();
    let mut io = MemIo::new("q");
    less_with_console(
        &osv(&["c.txt"]),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(10, 5),
    )
    .unwrap();
    let out = io.out();
    assert!(out.contains("\x1b[0m\n"), "{out:?}");
    assert!(out.ends_with("c.txt"), "{out:?}");
}

/// Runs a session on a 30-line file (`rowNN keyNN`) in an 80x7
/// terminal and returns the output after the last key's redraw.
fn history_run(sc: &ScratchCtx, args: &[&str], keys: &str) -> String {
    let body: String = (1..=30).map(|i| format!("row{i:02} key{i:02}\n")).collect();
    fs::write(sc.path("s.txt"), body).unwrap();
    let mut argv: Vec<&str> = args.to_vec();
    argv.push("s.txt");
    let mut io = MemIo::new(keys);
    less_with_console(
        &osv(&argv),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 7),
    )
    .unwrap();
    io.out()
}

/// The text of the screen the last key drew.
fn last_screen(out: &str) -> &str {
    out.rsplit("\r\x1b[K").next().unwrap_or("")
}

/// A search is saved on quit, and `n` in the next session repeats it.
#[test]
fn search_is_remembered_across_sessions() {
    let mut sc = ScratchCtx::new("less_hist_roundtrip");
    let file = sc.path("hist");
    sc.env.set("LESSHISTFILE", file.to_str().unwrap());
    history_run(&sc, &[], "/key20\rq");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        ".less-history-file:\n.search\n\"key20\n"
    );
    let out = history_run(&sc, &[], "nq");
    assert!(last_screen(&out).contains("row20 key20\n"), "{out:?}");
}

/// Without a saved search `n` and an empty `/` say so, as GNU does.
#[test]
fn n_without_any_search_reports_it() {
    let mut sc = ScratchCtx::new("less_hist_none");
    sc.env.set("LESSHISTFILE", "-");
    for keys in ["nq", "/\rq"] {
        let out = history_run(&sc, &[], keys);
        assert!(
            out.contains("No previous regular expression"),
            "{keys}: {out:?}"
        );
    }
}

/// LESSHISTFILE=- and /dev/null disable the file; otherwise it lives in
/// `$HOME/.local/state/lesshst` when that directory exists, else in
/// `$HOME/_lesshst`, and USERPROFILE stands in for a missing HOME.
#[test]
fn history_file_location_follows_gnu() {
    for off in ["-", "/dev/null"] {
        let mut sc = ScratchCtx::new("less_hist_off");
        sc.env.set("HOME", sc.dir.to_str().unwrap());
        sc.env.set("LESSHISTFILE", off);
        history_run(&sc, &[], "/key20\rq");
        assert!(!sc.path("_lesshst").exists(), "{off}");
    }

    let mut sc = ScratchCtx::new("less_hist_home");
    sc.env.set("USERPROFILE", sc.dir.to_str().unwrap());
    history_run(&sc, &[], "/key20\rq");
    assert!(sc.path("_lesshst").is_file());

    let mut sc = ScratchCtx::new("less_hist_state");
    fs::create_dir_all(sc.path(".local/state")).unwrap();
    sc.env.set("HOME", sc.dir.to_str().unwrap());
    history_run(&sc, &[], "/key20\rq");
    assert!(sc.path(".local/state/lesshst").is_file());
    assert!(!sc.path("_lesshst").exists());

    // An existing $HOME file wins over a state directory made later.
    let mut sc = ScratchCtx::new("less_hist_existing");
    fs::write(sc.path("_lesshst"), ".less-history-file:\n").unwrap();
    fs::create_dir_all(sc.path(".local/state")).unwrap();
    sc.env.set("HOME", sc.dir.to_str().unwrap());
    history_run(&sc, &[], "/key20\rq");
    assert!(fs::read_to_string(sc.path("_lesshst"))
        .unwrap()
        .contains("\"key20"));
    assert!(!sc.path(".local/state/lesshst").exists());
}

/// Saving merges with the file as it is at quit: the oldest searches
/// go so that LESSHISTSIZE remain, and other sections are kept.
#[test]
fn saving_merges_and_trims_the_file() {
    let mut sc = ScratchCtx::new("less_hist_merge");
    let file = sc.path("hist");
    sc.env.set("LESSHISTFILE", file.to_str().unwrap());
    sc.env.set("LESSHISTSIZE", "3");
    fs::write(
        &file,
        ".less-history-file:\r\n.search\r\n\"one\r\n\"two\r\n\"three\r\n.shell\r\n\"ls\r\n.mark\r\nm a 1 5 /x/s.txt\r\n",
    )
    .unwrap();
    history_run(&sc, &[], "/key20\r/key21\rq");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        ".less-history-file:\n.search\n\"three\n\"key20\n\"key21\n.shell\n\"ls\n.mark\nm a 1 5 /x/s.txt\n"
    );
}

/// Repeating the newest entry changes nothing, so the file is left
/// alone; --no-histdups moves an earlier copy to the end instead.
#[test]
fn duplicate_searches_follow_cmd_addhist() {
    let mut sc = ScratchCtx::new("less_hist_dups");
    let file = sc.path("hist");
    sc.env.set("LESSHISTFILE", file.to_str().unwrap());
    let original = ".less-history-file:\r\n.search\r\n\"key20\r\n\"key21\r\n";
    fs::write(&file, original).unwrap();
    history_run(&sc, &[], "/key21\rq");
    assert_eq!(fs::read_to_string(&file).unwrap(), original);

    history_run(&sc, &["--no-histdups"], "/key20\rq");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        ".less-history-file:\n.search\n\"key21\n\"key20\n"
    );
}

/// Two files: a.txt is plain, b.txt has `mark` on rows 10 and 20.
fn two_file_run(args: &[&str], keys: &str) -> String {
    let mut sc = ScratchCtx::new("less_hist_files");
    sc.env.set("LESSHISTFILE", "-");
    let plain: String = (1..=30).map(|i| format!("row{i:02}\n")).collect();
    let marked: String = (1..=30)
        .map(|i| match i {
            10 | 20 => format!("row{i:02} mark\n"),
            _ => format!("row{i:02}\n"),
        })
        .collect();
    fs::write(sc.path("a.txt"), format!("{plain}mark\n")).unwrap();
    fs::write(sc.path("b.txt"), marked).unwrap();
    let mut argv: Vec<&str> = args.to_vec();
    argv.extend(["a.txt", "b.txt"]);
    let mut io = MemIo::new(keys);
    less_with_console(
        &osv(&argv),
        &mut io.split(),
        &sc.ctx(),
        &tty(),
        ConsoleSize::new(80, 7),
    )
    .unwrap();
    io.out()
}

/// The session's search, with its direction, carries into the next
/// file, and a typed search outranks -p there.
#[test]
fn the_session_search_carries_into_the_next_file() {
    // ?mark, :n, n searches b.txt backward: from the top it wraps to row20.
    let out = two_file_run(&[], "?mark\r:n\rnq");
    let screen = last_screen(&out);
    assert!(
        screen.contains("row20 mark") && !screen.contains("row10 mark"),
        "{out:?}"
    );
    // -p row05 positions b.txt, but n repeats the typed /mark.
    let out = two_file_run(&["-p", "row05"], "/mark\r:n\rnq");
    assert!(last_screen(&out).contains("row10 mark"), "{out:?}");
}

/// LESSHISTSIZE bounds the saved list even when this session alone
/// searched more often.
#[test]
fn history_size_bounds_the_session_too() {
    let mut sc = ScratchCtx::new("less_hist_size");
    let file = sc.path("hist");
    sc.env.set("LESSHISTFILE", file.to_str().unwrap());
    sc.env.set("LESSHISTSIZE", "2");
    fs::write(&file, ".less-history-file:\n.search\n\"old\n").unwrap();
    history_run(&sc, &[], "/key01\r/key02\r/key03\rq");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        ".less-history-file:\n.search\n\"key02\n\"key03\n"
    );
}

/// Secure mode keeps no history unless LESSSECURE_ALLOW lists it.
#[test]
fn secure_mode_keeps_no_history() {
    let mut sc = ScratchCtx::new("less_hist_secure");
    let file = sc.path("hist");
    sc.env.set("LESSHISTFILE", file.to_str().unwrap());
    sc.env.set("LESSSECURE", "1");
    history_run(&sc, &[], "/key20\rq");
    assert!(!file.exists());
    sc.env.set("LESSSECURE_ALLOW", "shell, history");
    history_run(&sc, &[], "/key20\rq");
    assert!(file.is_file());
}
