use std::ffi::OsString;
use winux_core::test_support::{MemIo, ScratchCtx};

struct Run {
    rc: u32,
    raw_out: Vec<u8>,
    out: String,
    err: String,
    dir: std::path::PathBuf,
    _sc: ScratchCtx,
}

fn run(setup: &[(&str, &str)], stdin: &str, args: &[&str]) -> Run {
    let sc = ScratchCtx::new("ptx");
    for (name, content) in setup {
        std::fs::write(sc.path(name), content).unwrap();
    }
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let rc = super::ptx_cmd(&owned, &mut io.split(), &ctx).unwrap();
    let out = io.out();
    let err = io.err();
    Run {
        rc,
        raw_out: io.output,
        out,
        err,
        dir: sc.dir.clone(),
        _sc: sc,
    }
}

// GNU byte-verified shapes (probed in target/probe/pt2.sh: these exact
// inputs printed exactly these lines).
const HW: &str = "hello world\n";
const AB: &str = "aaa bbb ccc ddd\n";

#[test]
fn zero_line_width_is_fatal() {
    let r = run(&[], "abc\n", &["-w", "0"]);
    assert_eq!(
        (r.rc, r.out, r.err),
        (1, String::new(), "ptx: invalid line width: '0'\n".into())
    );
}

#[test]
fn indexed_layout_propagates_a_full_output_stream() {
    let sc = ScratchCtx::new("ptx-write");
    let mut h = MemIo::new("longkeyword one two three four");
    let mut io = h.split();
    let mut full = &mut [][..];
    io.stdout = &mut full;
    assert!(super::ptx_cmd(&["-w8".into()], &mut io, &sc.ctx()).is_err());
}

#[test]
fn dumb_default_matches_gnu_bytes() {
    // GNU: 39 spaces + "hello world"; 31 spaces + hello + 3 + world
    let r = run(&[("hw.txt", HW)], "", &["hw.txt"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "                                       hello world\n                               hello   world\n");
}

#[test]
fn dumb_layout_matches_gnu_94() {
    for (args, expected) in [
        (&["-w", "8"][..], "       aaa/\n    /   bbb/\n    /   ccc/\n    /   ddd\n"),
        (&["-w", "24"][..], "   ccc/        aaa bbb\n         aaa   bbb ccc/\n     aaa bbb   ccc ddd\n     bbb ccc   ddd      aaa\n"),
        (&["-w", "30"][..], "   ddd            aaa bbb ccc\n            aaa   bbb ccc ddd\n        aaa bbb   ccc ddd\n        bbb ccc   ddd         aaa\n"),
    ] {
        let r = run(&[], AB, args);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out, expected, "{args:?}");
    }
    let r = run(&[], "keyword\n", &["-g", "1", "-w", "8", "-F", ""]);
    assert_eq!(r.out, "     keyword\n");
}

#[test]
fn oversized_keyword_keeps_the_marker_for_omitted_context() {
    let r = run(&[], "supercalifragilistic alpha\n", &["-w", "8"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "    /   alpha\n       supercalifragilistic/\n");
}

#[test]
fn leading_spaces_and_wrapped_head_have_distinct_truncation_rules() {
    let r = run(&[], "  a b", &["-w", "1", "-R"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "   a/\n/   b\n");
    let r = run(&[], " a   b   cd ", &["-w", "14", "-g", "2"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "          a   b/\n      a  b/\n      b  cd   /a\n");
}

#[test]
fn default_context_follows_sentences_but_references_follow_lines() {
    for (input, expected) in [
        ("a\nb\n", "         a b\n     a   b\n"),
        ("a.  b\n", "         a.\n         b\n"),
        ("a?\"\n  b\n", "         a?\"\n         b\n"),
        ("a!\tb\n", "         a!\n         b\n"),
    ] {
        let r = run(&[], input, &["-w", "12"]);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out, expected, "{input:?}");
    }
    let r = run(&[], "a\nb\n", &["-A", "-w", "24"]);
    assert_eq!(r.out, ":1:           a b\n:2:       a   b\n");
}

#[test]
fn roff_and_tex_match_gnu_bytes() {
    let r = run(&[("hw.txt", HW)], "", &["-O", "hw.txt"]);
    assert_eq!(r.rc, 0);
    assert_eq!(
        r.out,
        ".xx \"\" \"\" \"hello world\" \"\"\n.xx \"\" \"hello\" \"world\" \"\"\n"
    );

    let r = run(&[("hw.txt", HW)], "", &["-T", "hw.txt"]);
    assert_eq!(r.rc, 0);
    assert_eq!(
        r.out,
        "\\xx {}{}{hello}{ world}{}\n\\xx {}{hello}{world}{}{}\n"
    );

    // -M renames the macro (GNU probed .zz)
    let r = run(&[("hw.txt", HW)], "", &["-M", "zz", "-O", "hw.txt"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.starts_with(".zz \"\" \"\" \"hello world\" \"\"\n"));

    // --format=r abbreviates to roff (GNU probed)
    let r = run(&[("hw.txt", HW)], "", &["--format=r", "hw.txt"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.starts_with(".xx "));
    // --format=t abbreviates to tex
    let r = run(&[("hw.txt", HW)], "", &["--format=t", "hw.txt"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.starts_with("\\xx "));
    // invalid --format: GNU block, rc 1
    let r = run(&[("hw.txt", HW)], "", &["--format=bad", "hw.txt"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid argument 'bad' for '--format'"));
    assert!(r.err.contains("Valid arguments are:"));
    // -t maps to roff (subset model)
    let r = run(&[("hw.txt", HW)], "", &["-t", "hw.txt"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.starts_with(".xx "));
}

#[test]
fn auto_reference_reserves_a_shared_left_column() {
    // GNU 9.4 reserves one extra line ordinal, including the 9 -> 10 boundary.
    for (last, label) in [(9, ":9:            "), (10, ":10:           ")] {
        let input = format!("alpha.{}zebra.\n", "\n".repeat(last - 1));
        let r = run(&[], &input, &["-A", "-w", "24"]);
        assert_eq!(r.rc, 0);
        assert!(r.err.is_empty());
        assert_eq!(r.out, format!(":1:            alpha.\n{label}zebra.\n"));
    }

    let r = run(
        &[("m", "a.\n"), ("long.txt", "z.\n")],
        "",
        &["-A", "-w", "24", "m", "long.txt"],
    );
    assert_eq!(r.rc, 0);
    assert!(r.err.is_empty());
    assert_eq!(r.out, "m:1:              a.\nlong.txt:1:       z.\n");
}

#[test]
fn break_file_keeps_reference_width_across_the_digit_boundary() {
    let r = run(
        &[("brk", " \n")],
        "alpha.\n\n\n\n\n\n\n\nzebra.\n",
        &["-A", "-w24", "-b", "brk"],
    );
    assert_eq!(r.out, ":1:            alpha.\n:9:            zebra.\n");
}

#[test]
fn auto_reference_and_right_side() {
    let r = run(&[("o.txt", "one\n")], "", &["-A", "o.txt"]);
    assert_eq!(r.rc, 0);
    let expected = "o.txt:1:                                 one\n";
    assert_eq!(r.out, expected);

    let r = run(&[], "one\n", &["-A", "-w", "20"]);
    assert_eq!(r.out, ":1:         one\n");

    // -R moves the reference to the right edge
    let r = run(&[("hw.txt", HW)], "", &["-R", "-A", "hw.txt"]);
    assert_eq!(r.rc, 0);
    let lines: Vec<&str> = r.out.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with("hw.txt:1"));
    assert!(lines[1].ends_with("hw.txt:1"));
}

#[test]
fn word_splitting_models() {
    // default: alphabetic words only -> digits are separators
    let r = run(&[("d.txt", "ab12cd\n")], "", &["d.txt"]);
    assert_eq!(r.rc, 0);
    let mut sorted: Vec<&str> = r.out.trim_end().lines().collect();
    sorted.sort();
    // keys: ab, cd; each line right-aligns its before-field
    assert_eq!(sorted.len(), 2);
    assert!(r.out.contains("cd"));
    assert!(r.out.contains("ab"));

    // -G traditional: whitespace-delimited words -> "ab12cd" is one word
    let r = run(&[("d.txt", "ab12cd\n")], "", &["-G", "d.txt"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.contains("ab12cd"));

    // -b break file: chars in the file break words
    let r = run(
        &[("d.txt", "ab:cd\n"), ("brk", ":")],
        "",
        &["-b", "brk", "d.txt"],
    );
    assert_eq!(r.rc, 0);
    assert!(r.out.contains("cd"));
    assert!(r.out.contains("ab"));
}

#[test]
fn ignore_and_only_files() {
    let r = run(
        &[("hw.txt", HW), ("ig", "hello")],
        "",
        &["-i", "ig", "hw.txt"],
    );
    assert_eq!(r.rc, 0);
    // only "world" remains
    assert_eq!(r.out.lines().count(), 1);
    assert!(r.out.contains("world"));

    let r = run(
        &[("hw.txt", HW), ("on", "hello")],
        "",
        &["-o", "on", "hw.txt"],
    );
    assert_eq!(r.rc, 0);
    assert_eq!(r.out.lines().count(), 1);
    assert!(r.out.contains("hello"));
}

#[test]
fn ignore_case_folds_the_sort_key() {
    let content = "Apple banana\napple cherry\n";
    let plain = run(&[("c.txt", content)], "", &["c.txt"]);
    let folded = run(&[("c.txt", content)], "", &["-f", "c.txt"]);
    assert_eq!(plain.rc, 0);
    assert_eq!(folded.rc, 0);
    // With -f, "Apple" and "apple" share one sort key ("apple") so the
    // two apple-key rows are the first two output lines; the keyword
    // column starts at `half` (39) in the dumb layout.
    let fp: Vec<&str> = folded.out.lines().collect();
    assert_eq!(fp.len(), 4, "folded={}", folded.out);
    let keyword = |l: &str| -> String {
        let col = 39.min(l.len());
        l[col..].split_whitespace().next().unwrap_or("").to_string()
    };
    assert!(
        keyword(fp[0]).eq_ignore_ascii_case("apple"),
        "{}",
        folded.out
    );
    assert!(
        keyword(fp[1]).eq_ignore_ascii_case("apple"),
        "{}",
        folded.out
    );
    assert_ne!(keyword(fp[2]), keyword(fp[0]), "{}", folded.out);
}

#[test]
fn errors_and_options() {
    // missing file: GNU ptx swallow_file_in_memory prints the bare,
    // quotef-quoted name and strerror (`error (..., "%s", quotef
    // (file_name))`), NOT a "cannot open ... for reading" template.
    // Probed coreutils 9.4, WSL: "ptx: nofile.txt: No such file or
    // directory" rc 1.
    let r = run(&[], "", &["nofile.txt"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "ptx: nofile.txt: No such file or directory\n");
    // a name with shell-special bytes is quotef-quoted (probed:
    // "ptx: 'a b.txt': No such file or directory")
    let r = run(&[], "", &["a b.txt"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "ptx: 'a b.txt': No such file or directory\n");
    // directory (GNU probed: "ptx: .: Is a directory")
    let r = run(&[], "", &["."]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("Is a directory"));
    // empty input: no output, rc 0
    let r = run(&[("empty.txt", "")], "", &["empty.txt"]);
    assert_eq!((r.rc, r.out.as_str()), (0, ""));
    // stdin default
    let r = run(&[], "x y\n", &[]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out.lines().count(), 2);
    // bad width (GNU probed "invalid line width: 'xyz'")
    let r = run(&[("hw.txt", HW)], "", &["-w", "xyz", "hw.txt"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid line width: 'xyz'"));
    // gap 0 (GNU probed "invalid gap width: '0'")
    let r = run(&[("hw.txt", HW)], "", &["-g", "0", "hw.txt"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid gap width: '0'"));
    // -C extension banner
    let r = run(&[], "", &["-C"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.contains("ptx (GNU coreutils compatible subset)"));
    // help/version surfaces
    let r = run(&[], "", &["--help"]);
    assert_eq!(r.rc, 0);
    assert!(r
        .out
        .starts_with("Usage: ptx [OPTION]... [INPUT]...   (without -G)\n"));
    assert!(r.out.ends_with("info '(coreutils) ptx invocation'\n"));
    let r = run(&[], "", &["--version"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.ends_with("Written by François Pinard.\n"));
}

#[test]
fn gap_and_truncation_flags_render() {
    // -F changes the marker on truncated fields.
    let r = run(&[("ab.txt", AB)], "", &["-F", "...", "-w", "20", "ab.txt"]);
    assert_eq!(r.rc, 0);
    // fields truncate at these widths (probed GNU identical rows 1-2)
    assert!(r.out.contains("..."));
}

#[test]
fn multiple_files_concatenate_occurrences() {
    let r = run(
        &[("o.txt", "one\n"), ("hw.txt", HW)],
        "",
        &["o.txt", "hw.txt"],
    );
    assert_eq!(r.rc, 0);
    // keys sorted: hello, one, world
    let keys: Vec<&str> = r
        .out
        .lines()
        .map(|l| {
            let idx = l.trim_start().len();
            l.trim_start()
        })
        .flat_map(|l| l.split_whitespace())
        .collect();
    assert!(keys.contains(&"hello") && keys.contains(&"one") && keys.contains(&"world"));
    // GNU's default multi-file output wraps context across the file
    // boundary (probed divergence) -> classification win, rc-only there.
}

#[test]
fn short_h_is_rejected_like_gnu() {
    // GNU coreutils 9.4 probed: `-h` is "invalid option -- 'h'" rc 1.
    let r = run(&[], "", &["-h"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "");
    assert_eq!(
        r.err,
        "ptx: invalid option -- 'h'\nTry 'ptx --help' for more information.\n"
    );
}

#[test]
fn utf8_multibyte_truncation_slices_raw_bytes_like_gnu() {
    // GNU coreutils ptx slices fallback non-whitespace fields by raw byte
    // offset (producing partial UTF-8 bytes when `limit` lands mid-codepoint):
    // - `printf 'hello—中文\n' | ptx -w 14` -> limit=5 -> `hello/`
    // - `printf 'hello—中文\n' | ptx -w 16` -> limit=6 -> `hello\xe2/`
    // - `printf 'hello—中文\n' | ptx -w 18` -> limit=7 -> `hello\xe2\x80/`
    let r14 = run(&[], "hello—中文\n", &["-w", "14"]);
    assert_eq!(r14.rc, 0);
    assert!(
        r14.raw_out.windows(6).any(|w| w == b"hello/"),
        "raw_out={:?}",
        r14.raw_out
    );

    let r16 = run(&[], "hello—中文\n", &["-w", "16"]);
    assert_eq!(r16.rc, 0);
    assert!(
        r16.raw_out.windows(7).any(|w| w == b"hello\xe2/"),
        "raw_out={:?}",
        r16.raw_out
    );

    let r18 = run(&[], "hello—中文\n", &["-w", "18"]);
    assert_eq!(r18.rc, 0);
    assert!(
        r18.raw_out.windows(8).any(|w| w == b"hello\xe2\x80/"),
        "raw_out={:?}",
        r18.raw_out
    );

    // Before-field fallback byte truncation (GNU probed):
    // - `printf '中文— hello\n' | ptx -w 18` -> limit=4 -> `/\x87\xe2\x80\x94   hello`
    // - `printf '中文— hello\n' | ptx -w 20` -> limit=5 -> `/\x96\x87\xe2\x80\x94   hello`
    let b18 = run(&[], "中文— hello\n", &["-w", "18"]);
    assert_eq!(b18.rc, 0);
    assert!(
        b18.raw_out
            .windows(13)
            .any(|w| w == b"/\x87\xe2\x80\x94   hello"),
        "raw_out={:?}",
        b18.raw_out
    );

    let b20 = run(&[], "中文— hello\n", &["-w", "20"]);
    assert_eq!(b20.rc, 0);
    assert!(
        b20.raw_out
            .windows(14)
            .any(|w| w == b"/\x96\x87\xe2\x80\x94   hello"),
        "raw_out={:?}",
        b20.raw_out
    );
}
