use super::sed_cmd;
use winux_core::test_support::{os, MemIo, ScratchCtx};

fn run(args: &[&str], input: &str) -> (u32, String, String) {
    let sc = ScratchCtx::new("sed");
    run_in(&sc, args, input)
}

fn run_in(sc: &ScratchCtx, args: &[&str], input: &str) -> (u32, String, String) {
    let mut io = MemIo::new(input);
    let ctx = sc.ctx();
    let rc = sed_cmd(&os(args), &mut io.split(), &ctx).unwrap();
    (rc, io.out(), io.err())
}

#[test]
fn substitute_global_and_numbered() {
    assert_eq!(run(&["s/o/0/g"], "foo boo\n").1, "f00 b00\n");
    assert_eq!(run(&["s/a/X/2g"], "aaaa\n").1, "aXXX\n");
    assert_eq!(run(&["s/a*/x/g"], "baaac\n").1, "xbxcx\n");
}

#[test]
fn multiline_replacement_backslash_parity() {
    // #2275: match GNU sed 4.9 backslash-newline handling in s/// RHS.
    assert_eq!(run(&["s/ /\\\n/g"], "a b c\n").1, "a\nb\nc\n");
    assert_eq!(run(&["s/ /\\\\\\\n/g"], "a b c\n").1, "a\\\nb\\\nc\n");
    let (rc, _, err) = run(&["s/ /\\\\\n/g"], "a b c\n");
    assert_eq!(rc, 1);
    assert!(
        err.contains("unterminated `s' command"),
        "unexpected err: {err}"
    );
}

#[test]
fn case_conversion_follows_setup_replacement() {
    assert_eq!(
        run(&[r"s/\(hello\) \(world\)/\U\1\E \u\2/"], "hello world\n").1,
        "HELLO World\n"
    );
    assert_eq!(run(&[r"s/\(b\)\(a*\)/\u\L\2\1/"], "baaac\n").1, "aaabc\n");
    assert_eq!(run(&[r"s/\(\)\([a-z]\)/\u\1\2/"], "baaac\n").1, "Baaac\n");
}

#[test]
fn missing_final_newline_is_preserved() {
    assert_eq!(run(&["p"], "a\nb").1, "a\na\nb\nb");
    assert_eq!(run(&["$a end"], "a").1, "a\nend\n");
    // x brings the hold's chomped state (line_copy/line_append rules)
    assert_eq!(run(&["x"], "a\nb").1, "\na\n");
    assert_eq!(run(&["G;G;l"], "x").1, "x\\n\\n$\nx\n\n\n");
}

#[test]
fn gnu_n_at_eof_prints_unless_posixly_correct() {
    assert_eq!(run(&["N;s/\\n/-/"], "1\n2\n3\n").1, "1-2\n3\n");
    let mut sc = ScratchCtx::new("sed-pc");
    sc.env.set("POSIXLY_CORRECT", "1");
    assert_eq!(run_in(&sc, &["N;s/\\n/-/"], "1\n2\n3\n").1, "1-2\n");
}

#[test]
fn parse_errors_are_gnu_exact() {
    let cases: &[(&[&str], &str)] = &[
        (
            &["s/a"],
            "sed: -e expression #1, char 3: unterminated `s' command\n",
        ),
        (&["{p"], "sed: -e expression #1, char 0: unmatched `{'\n"),
        (&["p;}"], "sed: -e expression #1, char 3: unexpected `}'\n"),
        (
            &["p x"],
            "sed: -e expression #1, char 3: extra characters after command\n",
        ),
        (&["1"], "sed: -e expression #1, char 1: missing command\n"),
        (
            &["s/a/\\3/"],
            "sed: -e expression #1, char 7: invalid reference \\3 on `s' command's RHS\n",
        ),
        (
            &["s/a/b/k"],
            "sed: -e expression #1, char 7: unknown option to `s'\n",
        ),
        (
            &["-e", "p", "-e", "s/\\(/x/"],
            "sed: -e expression #2, char 7: Unmatched ( or \\(\n",
        ),
    ];
    for (args, want) in cases {
        let (rc, out, err) = run(args, "a\n");
        assert_eq!((rc, out.as_str(), err.as_str()), (1, "", *want), "{args:?}");
    }
    let (rc, _, err) = run(&["b nowhere"], "a\n");
    assert_eq!(
        (rc, err.as_str()),
        (4, "sed: can't find label for jump to `nowhere'\n")
    );
    let (rc, _, err) = run(&["s/[:alpha:]/x/"], "a\n");
    assert_eq!(rc, 4);
    assert_eq!(
        err,
        "sed: character class syntax is [[:space:]], not [:space:]\n"
    );
}

#[test]
fn script_file_errors_name_the_line() {
    let sc = ScratchCtx::new("sed-f");
    std::fs::write(sc.path("s.sed"), "p\n{\np\n").unwrap();
    let (rc, _, err) = run_in(&sc, &["-f", "s.sed"], "a\n");
    assert_eq!(
        (rc, err.as_str()),
        (1, "sed: file s.sed line 2: unmatched `{'\n")
    );
    let (rc, _, err) = run_in(&sc, &["-f", "nosuch"], "a\n");
    assert_eq!(rc, 4);
    assert_eq!(
        err,
        "sed: couldn't open file nosuch: No such file or directory\n"
    );
}

#[test]
fn unreadable_input_is_rc2_after_processing() {
    let sc = ScratchCtx::new("sed-rd");
    std::fs::write(sc.path("f"), "x\n").unwrap();
    let (rc, out, err) = run_in(&sc, &["p", "nosuch", "f"], "");
    assert_eq!(rc, 2);
    assert_eq!(out, "x\nx\n");
    assert_eq!(err, "sed: can't read nosuch: No such file or directory\n");
    // q's exit status loses to the bad-input status
    assert_eq!(run_in(&sc, &["1q3", "nosuch", "f"], "").0, 2);
    assert_eq!(run_in(&sc, &["1q3", "f"], "").0, 3);
}

#[test]
fn dollar_looks_ahead_across_files() {
    let sc = ScratchCtx::new("sed-last");
    std::fs::write(sc.path("f1"), "a\nb\n").unwrap();
    std::fs::write(sc.path("e"), "").unwrap();
    assert_eq!(run_in(&sc, &["-n", "$p", "f1", "e"], "").1, "b\n");
    assert_eq!(run_in(&sc, &["-s", "-n", "$=", "f1", "f1"], "").1, "2\n2\n");
}

#[test]
fn in_place_with_backup_and_attributes() {
    let sc = ScratchCtx::new("sed-i");
    let f = sc.path("f");
    std::fs::write(&f, "ab\ncd\n").unwrap();
    let (rc, _, err) = run_in(&sc, &["-i.bak", "s/a/A/", "f"], "");
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(std::fs::read(&f).unwrap(), b"Ab\ncd\n");
    assert_eq!(std::fs::read(sc.path("f.bak")).unwrap(), b"ab\ncd\n");
    // `*` expansion and no temp file left behind
    run_in(&sc, &["-iold_*", "s/c/C/", "f"], "");
    assert_eq!(std::fs::read(sc.path("old_f")).unwrap(), b"Ab\ncd\n");
    let leftovers: Vec<_> = std::fs::read_dir(&sc.dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("sed"))
        .collect();
    assert!(leftovers.is_empty());
    // read-only target: edited, and still read-only afterwards
    let mut perm = std::fs::metadata(&f).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&f, perm).unwrap();
    let (rc, _, _) = run_in(&sc, &["-i", "s/A/a/", "f"], "");
    assert_eq!(rc, 0);
    assert_eq!(std::fs::read(&f).unwrap(), b"ab\nCd\n");
    let perm = std::fs::metadata(&f).unwrap().permissions();
    assert!(perm.readonly());
    let mut perm = perm;
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    std::fs::set_permissions(&f, perm).unwrap();
}

#[test]
fn in_place_requires_files_and_regular_files() {
    let sc = ScratchCtx::new("sed-i2");
    let (rc, _, err) = run_in(&sc, &["-i", "p"], "");
    assert_eq!((rc, err.as_str()), (4, "sed: no input files\n"));
    std::fs::create_dir(sc.path("d")).unwrap();
    let (rc, _, err) = run_in(&sc, &["-i", "p", "d"], "");
    assert_eq!(
        (rc, err.as_str()),
        (4, "sed: couldn't edit d: not a regular file\n")
    );
}

#[test]
fn special_output_files_and_stdin_reads() {
    assert_eq!(run(&["-n", "2w /dev/stdout"], "a\nb\n").1, "b\n");
    let (_, out, err) = run(&["w /dev/stderr"], "a\n");
    assert_eq!((out.as_str(), err.as_str()), ("a\n", "a\n"));
}

#[test]
fn debug_dump_matches_gnu_shape() {
    let (_, out, _) = run(&["--debug", "s/b/X/;2d"], "abc\n");
    assert_eq!(
        out,
        "SED PROGRAM:\n  s/b/X/\n  2 d\nINPUT:   'STDIN' line 1\nPATTERN: abc\n\
         COMMAND: s/b/X/\nMATCHED REGEX REGISTERS\n  regex[0] = 1-2 'b'\n\
         PATTERN: aXc\nCOMMAND: 2 d\nEND-OF-CYCLE:\naXc\n"
    );
}

#[test]
fn options_are_compiled_in_order() {
    // -E after -e does not reach the earlier expression (sed.c order).
    assert_eq!(run(&["-e", "s/a+/X/", "-E"], "a+b\n").1, "Xb\n");
    assert_eq!(run(&["-E", "-e", "s/a+/X/"], "aab\n").1, "Xb\n");
    // -in is -i with suffix "n", not -i -n.
    let sc = ScratchCtx::new("sed-in");
    std::fs::write(sc.path("f"), "x\n").unwrap();
    run_in(&sc, &["-in", "p", "f"], "");
    assert_eq!(std::fs::read(sc.path("fn")).unwrap(), b"x\n");
    let (rc, _, err) = run(&["--s", "p"], "");
    assert_eq!(rc, 1);
    assert!(err.starts_with(
        "sed: option '--s' is ambiguous; possibilities: '--silent' '--sandbox' '--separate'\n"
    ));
}

#[test]
fn addresses_ranges_and_steps() {
    let seq: String = (1..=10).map(|i| format!("{i}\n")).collect();
    assert_eq!(run(&["-n", "0~3p"], &seq).1, "3\n6\n9\n");
    assert_eq!(run(&["-n", "2,~4p"], &seq).1, "2\n3\n4\n");
    assert_eq!(run(&["-n", "4,~4p"], &seq).1, "4\n5\n6\n7\n8\n");
    assert_eq!(run(&["-n", "/4/,+2p"], &seq).1, "4\n5\n6\n");
    assert_eq!(run(&["-n", "0,/1/p"], &seq).1, "1\n");
    assert_eq!(run(&["-n", "1,/1/p"], &seq).1, seq.as_str());
    assert_eq!(run(&["-n", "5,3p"], &seq).1, "5\n");
}

#[test]
fn address_regex_dfa_filter_agrees_with_interpreter() {
    // The address line filter (winux-regex dfa) must never change a
    // verdict: dot patterns (DFA, ValidUtf8 requirement), anchored /
    // word / class shapes, backreferences (DFA declines), `-i`, `-z`,
    // and the pattern spaces the line model cannot express (an `N`-
    // joined text contains the eol byte; `M` anchors match around it) —
    // all must still equal GNU sed 4.9.
    let t1 = "the quick\nno match\nlorem ipsum dolor sit amet\nfox and dog\nlorem x amet\n";
    assert_eq!(
        run(&["-n", "/lorem.*amet/p"], t1).1,
        "lorem ipsum dolor sit amet\nlorem x amet\n"
    );
    assert_eq!(run(&["-n", "/^the/p"], t1).1, "the quick\n");
    assert_eq!(run(&["-n", "/\\<fox\\>/p"], t1).1, "fox and dog\n");
    assert_eq!(run(&["-n", "/\\(a\\)\\1/p"], "aa\nab\n").1, "aa\n");
    assert_eq!(run(&["-n", "/ab/Ip"], "AB\nab\n").1, "AB\nab\n");
    assert_eq!(run(&["-n", "/中./p"], "x\n中a\n中\n").1, "中a\n");
    assert_eq!(run(&["-n", "/^é.*a$/p"], "é中a\nxx\n").1, "é中a\n");
    // `-z`: the record delimiter is NUL, so the DFA is built with eol=0.
    assert_eq!(run(&["-zn", "/b/p"], "a\0b\0c\0").1, "b\0");
    // `N`-joined pattern space: the text contains the eol byte and must
    // go to the interpreter.
    assert_eq!(run(&["-n", "N;/a[^x]b/p"], "a\nb\n").1, "a\nb\n");
    // `M` anchors are outside the line model (DFA declines).
    assert_eq!(run(&["-n", "N;/^b/Mp"], "a\nb\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "N;/b$/Mp"], "a\nb\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "N;/a.b/Mp"], "a\nb\n").1, "");
}

#[test]
fn byte_ranges_follow_the_locale() {
    let run_locale = |locale: &str, args: &[&str], input: &str| {
        let mut sc = ScratchCtx::new("sed-locale");
        sc.env.set("LC_ALL", locale);
        run_in(&sc, args, input).1
    };
    let strip = r"s/[\x80-\xff]//g";
    for locale in ["C", "POSIX", "en_US.ISO-8859-1"] {
        assert_eq!(run_locale(locale, &[strip], "a中é-b\n"), "a-b\n");
        // `.`, quantifiers and addresses count bytes
        assert_eq!(run_locale(locale, &["s/./x/g"], "é中\n"), "xxxxx\n");
        assert_eq!(run_locale(locale, &["-n", "/^..$/p"], "é\n中\n"), "é\n");
        assert_eq!(
            run_locale(locale, &["-E", r"s/[\x80-\xff]{2}/X/"], "é\n"),
            "X\n"
        );
        assert_eq!(run_locale(locale, &["s/é/X/I"], "É é\n"), "É X\n");
    }
    // UTF-8 locales keep character semantics: the range is raw bytes
    // only, which well-formed text does not contain.
    assert_eq!(run_locale("C.UTF-8", &[strip], "a中é-b\n"), "a中é-b\n");
    assert_eq!(run_locale("C.UTF-8", &["s/./x/g"], "é中\n"), "xx\n");
    assert_eq!(run_locale("C.UTF-8", &["s/é/X/I"], "É é\n"), "X é\n");
}

#[test]
fn y_and_multibyte() {
    assert_eq!(run(&["y/abc/xyz/"], "aabbcc\n").1, "xxyyzz\n");
    assert_eq!(run(&["y/é/e/"], "héé\n").1, "hee\n");
    assert_eq!(run(&["s/.*/\\U&/"], "éa\n").1, "ÉA\n");
    let (rc, _, err) = run(&["y/abc/xy/"], "a\n");
    assert_eq!(rc, 1);
    assert_eq!(
        err,
        "sed: -e expression #1, char 9: strings for `y' command are different lengths\n"
    );
}

#[test]
fn multibyte_cluster_repros_1907_1909_1910() {
    let run_utf8 = |args: &[&str], input: &str| {
        let mut sc = ScratchCtx::new("sed-mb");
        sc.env.set("LC_ALL", "C.UTF-8");
        run_in(&sc, args, input)
    };
    // #1907: bracket classes and global/numbered zero-width advance on UTF-8.
    assert_eq!(run_utf8(&["s/[^：]*/X/"], "开：x\n").1, "X：x\n");
    assert_eq!(run_utf8(&["s/[^：]*/X/g"], "开：x\n").1, "X：X\n");
    assert_eq!(run_utf8(&["s/[^：]*/X/2"], "开：x\n").1, "开：X\n");
    assert_eq!(run_utf8(&["s/[^：]*/X/g"], "：：\n").1, "X：X：X\n");
    assert_eq!(run_utf8(&["s/[：]*/X/g"], "开：x\n").1, "X开XxX\n");
    assert_eq!(run_utf8(&["s/[一-龥]/X/g"], "a中b\n").1, "aXb\n");
    // #1909: I flag on substitutions, addresses, and cross-width backrefs.
    assert_eq!(run_utf8(&["s/é/X/I"], "aÉb\n").1, "aXb\n");
    assert_eq!(run_utf8(&["-n", "/é/Ip"], "É\nx\n").1, "É\n");
    assert_eq!(run_utf8(&[r"s/\(s\)\1/X/I"], "sſ\n").1, "X\n");
    // #1910: quantifier after a multi-byte char.
    assert_eq!(run_utf8(&["-E", "s/é+/X/"], "ééx\n").1, "Xx\n");
}

// #2141: the `s///g` empty-match advance steps one CHARACTER (one
// decoder unit), not one byte. The replacement must never land inside
// a multibyte character, and ill-formed byte runs must advance exactly
// where the regex engine's decoder does — GNU sed 4.9 tears both cases
// byte-wise for non-empty replacements; the character-form output for
// well-formed text is the pinned deviation (dossier F3 AC).
#[test]
fn multibyte_empty_match_advance_2141() {
    let run_utf8 = |args: &[&str], input: &str| {
        let mut sc = ScratchCtx::new("sed-2141");
        sc.env.set("LC_ALL", "C.UTF-8");
        run_in(&sc, args, input)
    };
    // Pure empty matches: é / CJK / combining sequences stay whole.
    assert_eq!(run_utf8(&["s/x*/-/g"], "é\n").1, "-é-\n");
    assert_eq!(run_utf8(&["s/x*/-/g"], "中\n").1, "-中-\n");
    assert_eq!(run_utf8(&["s/x*/-/g"], "é中\n").1, "-é-中-\n");
    assert_eq!(run_utf8(&["s/x*/-/g"], "e\u{301}\n").1, "-e-\u{301}-\n");
    // Empty replacement keeps the character intact (GNU parity).
    assert_eq!(run_utf8(&["s/x*//g"], "é\n").1, "é\n");
    // With following non-empty matches: the non-empty match consumes
    // normally, the surrounding empty matches still advance by
    // characters.
    assert_eq!(run_utf8(&["s/x*/-/g"], "éx\n").1, "-é-\n");
    assert_eq!(run_utf8(&["s/x*/-/g"], "中x\n").1, "-中-\n");
    assert_eq!(run_utf8(&["s/中*/-/g"], "中x\n").1, "-x-\n");
    // Anchored empty matches (GNU parity).
    assert_eq!(run_utf8(&["s/x*$/-/g"], "é\n").1, "é-\n");
    assert_eq!(run_utf8(&["s/^x*/-/g"], "é\n").1, "-é\n");

    // Ill-formed byte runs: the advance mirrors the engine's decoder,
    // so surrogates, overlongs and out-of-range leads are single-byte
    // units and the replacement interleaves between the bytes exactly
    // like GNU sed (byte parity where both engines decode the same
    // units). Asserted on raw bytes: the outputs are intentionally not
    // valid UTF-8 text.
    let run_bytes = |args: &[&str], input: &[u8]| {
        let mut sc = ScratchCtx::new("sed-2141-bytes");
        sc.env.set("LC_ALL", "C.UTF-8");
        let mut io = MemIo {
            input: std::io::Cursor::new(input.to_vec()),
            output: Vec::new(),
            errout: Vec::new(),
        };
        let ctx = sc.ctx();
        let rc = sed_cmd(&os(args), &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        io.output
    };
    assert_eq!(
        run_bytes(&["s/x*/-/g"], b"\xed\xa0\x80\n"),
        b"-\xed-\xa0-\x80-\n".to_vec()
    );
    assert_eq!(
        run_bytes(&["s/x*/-/g"], b"\xed\xa0\x80x\n"),
        b"-\xed-\xa0-\x80-\n".to_vec()
    );
    assert_eq!(
        run_bytes(&["s/x*/-/g"], b"\xf4\x90\x80\x80\n"),
        b"-\xf4-\x90-\x80-\x80-\n".to_vec()
    );
    assert_eq!(
        run_bytes(&["s/x*/-/g"], b"\xc0\x80\n"),
        b"-\xc0-\x80-\n".to_vec()
    );
    assert_eq!(
        run_bytes(&["s/x*/-/g"], b"\xe0\x80\x80\n"),
        b"-\xe0-\x80-\x80-\n".to_vec()
    );
    // A well-formed character next to an ill-formed run: the é steps
    // whole (the pinned character-form deviation — GNU 4.9 tears it),
    // the ill-formed run steps byte-wise (GNU parity there).
    assert_eq!(
        run_bytes(&["s/x*/-/g"], b"\xc3\xa9\xed\xa0\x80\n"),
        b"-\xc3\xa9-\xed-\xa0-\x80-\n".to_vec()
    );
}
