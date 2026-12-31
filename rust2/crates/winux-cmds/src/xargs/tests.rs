use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};
use winux_core::MapEnv;

/// Scripted /dev/tty: answers in order, `None` = EOF; `fail_open`
/// models a process with no console.
struct FakeTty {
    answers: Vec<Option<&'static str>>,
    fail_open: bool,
    opened: u32,
}

impl Tty for FakeTty {
    fn open_answer(&mut self) -> Result<(), &'static str> {
        self.opened += 1;
        if self.fail_open {
            Err("No such device or address")
        } else {
            Ok(())
        }
    }
    fn read_answer(&mut self) -> Option<Vec<u8>> {
        if self.answers.is_empty() {
            return None;
        }
        self.answers.remove(0).map(|s| s.as_bytes().to_vec())
    }
    fn child_stdin(&mut self) -> Result<Stdio, &'static str> {
        Err("No such device or address")
    }
}

fn real_env() -> MapEnv {
    let mut env = MapEnv::new();
    for (k, v) in std::env::vars_os() {
        env.set(&k.to_string_lossy(), &v.to_string_lossy());
    }
    env
}

fn run_tty(input: &[u8], args: &[&str], tty: &mut FakeTty) -> (u32, String, String) {
    let sc = ScratchCtx::new("xargs");
    let env = real_env();
    let ctx = Ctx::new(sc.dir.clone(), &env);
    let mut io = MemIo::new("");
    io.input = std::io::Cursor::new(input.to_vec());
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = run_with_tty(&owned, &mut io.split(), &ctx, tty, true).unwrap();
    (r, io.out(), io.err())
}

fn run(input: &str, args: &[&str]) -> (u32, String, String) {
    let mut tty = FakeTty {
        answers: vec![],
        fail_open: true,
        opened: 0,
    };
    run_tty(input.as_bytes(), args, &mut tty)
}

/// Byte-exact variant of run_tty for non-UTF-8 input/output probes.
fn run_bytes(input: &[u8], args: &[&str]) -> (u32, Vec<u8>, Vec<u8>) {
    let sc = ScratchCtx::new("xargs");
    run_in(&sc.dir, input, args)
}

/// run_bytes with an explicit cwd (child-side file probes).
fn run_in(dir: &std::path::Path, input: &[u8], args: &[&str]) -> (u32, Vec<u8>, Vec<u8>) {
    let env = real_env();
    let ctx = Ctx::new(dir.to_path_buf(), &env);
    let mut io = MemIo::new("");
    io.input = std::io::Cursor::new(input.to_vec());
    let mut tty = FakeTty {
        answers: vec![],
        fail_open: true,
        opened: 0,
    };
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = run_with_tty(&owned, &mut io.split(), &ctx, &mut tty, true).unwrap();
    (r, io.output.clone(), io.errout.clone())
}

fn out(input: &str, args: &[&str]) -> String {
    let (r, o, e) = run(input, args);
    assert_eq!(r, 0, "args={args:?} err={e}");
    o
}

#[test]
fn default_parsing_quotes_and_escapes() {
    assert_eq!(out("a b c\nd e\n", &[]), "a b c d e\n");
    assert_eq!(out("", &[]), "\n");
    assert_eq!(out("  \n\n", &[]), "\n");
    assert_eq!(out("a 'b c' d\n", &["-n1"]), "a\nb c\nd\n");
    assert_eq!(out("a \"b c\" d\n", &["-n1"]), "a\nb c\nd\n");
    assert_eq!(out("a\\ b c\\\\d\n", &["-n1"]), "a b\nc\\d\n");
    assert_eq!(out("a \"b\\c\" d\n", &["-n1"]), "a\nb\\c\nd\n");
    assert_eq!(out("a\\\nb\n", &[]), "a\nb\n");
    assert_eq!(out("a\\", &[]), "a\n");
    assert_eq!(out("'' \"\" x\n", &[]), "  x\n");
    assert_eq!(out("''\nb\n", &["-n1"]), "\nb\n");
    assert_eq!(out("a\"b c\"d e\n", &["-n1"]), "ab cd\ne\n");
    // CR/FF/VT are skipped before an item, literal inside one
    assert_eq!(out("a\r\nb\r\n", &[]), "a\r b\r\n");
    assert_eq!(out("\x0c\x0b\ra\n", &[]), "a\n");
    // EOF quirks: '' alone at EOF is no item; a lone quote at EOF drops
    assert_eq!(out("''", &["-n1"]), "\n");
    assert_eq!(out("a '", &[]), "a\n");
}

#[test]
fn unmatched_quotes_run_pending_then_fail() {
    let (r, o, e) = run("a 'b c\n", &[]);
    assert_eq!((r, o.as_str()), (1, "a\n"));
    assert_eq!(
        e,
        "xargs: unmatched single quote; by default quotes are special to xargs unless you use the -0 option\n"
    );
    let (r, o, e) = run("a \"b", &[]);
    assert_eq!((r, o.as_str()), (1, "a\n"));
    assert!(e.contains("unmatched double quote"));
}

#[test]
fn nul_warns_once_and_truncates() {
    let (r, o, e) = run("ab\0cd e\0f\n", &[]);
    assert_eq!((r, o.as_str()), (0, "ab e\n"));
    assert_eq!(e.matches("WARNING: a NUL character").count(), 1);
}

#[test]
fn max_args_and_lines() {
    assert_eq!(out("a b c d e\n", &["-n2"]), "a b\nc d\ne\n");
    assert_eq!(out("a b c d\n", &["-n2"]), "a b\nc d\n");
    assert_eq!(out("a b\nc\nd e f\n", &["-L1"]), "a b\nc\nd e f\n");
    assert_eq!(out("a b\nc\nd e f\n", &["-L2"]), "a b c\nd e f\n");
    assert_eq!(out("a b \nc\nd\n", &["-L1"]), "a b c\nd\n");
    assert_eq!(out("a\t\nb\nc\n", &["-L1"]), "a b\nc\n");
    assert_eq!(out("a\n\nb\n", &["-L1"]), "a\nb\n");
    assert_eq!(out("a \nb ", &["-L1"]), "a b\n");
    assert_eq!(out("a\nb\n", &["-l"]), "a\nb\n");
    assert_eq!(out("a\nb\nc\n", &["--max-lines=2"]), "a b\nc\n");
    assert_eq!(out("a b c\n", &["--max-args", "1"]), "a\nb\nc\n");
    assert_eq!(out("a b\n", &["-n", "+1"]), "a\nb\n");
    assert_eq!(out("a b\n", &["-n", " 1"]), "a\nb\n");
    assert_eq!(out("a b\n", &["-n", "99999999999999999999"]), "a b\n");
}

#[test]
fn eof_string() {
    assert_eq!(out("a b\nEND\nc\n", &["-E", "END"]), "a b\n");
    assert_eq!(out("a END b\nc\n", &["-E", "END"]), "a\n");
    assert_eq!(out("END\nb\n", &["-E", "END"]), "\n");
    assert_eq!(out("a b\nEND\nc\n", &["-eEND"]), "a b\n");
    assert_eq!(out("a b\nEND\nc\n", &["-e"]), "a b END c\n");
    assert_eq!(out("a b\nEND\nc\n", &["--eof=END"]), "a b\n");
    assert_eq!(out("a 'END' b\n", &["-E", "END"]), "a\n");
    // probed quirk: the last item of an unterminated last line
    assert_eq!(out("a END", &["-E", "END"]), "a END\n");
    assert_eq!(out("  END\nb\n", &["-E", "END"]), "\n");
    let (r, o, e) = run("a\0b\0END\0", &["-0", "-E", "END"]);
    assert_eq!((r, o.as_str()), (0, "a b END\n"));
    assert_eq!(
        e,
        "xargs: warning: the -E option has no effect if -0 or -d is used.\n\n"
    );
}

#[test]
fn null_and_delimiter() {
    assert_eq!(out("a b\0c\0\0d", &["-0"]), "a b c  d\n");
    assert_eq!(out("a\0b\0", &["-0"]), "a b\n");
    assert_eq!(out("a,b,,c", &["-d,"]), "a b  c\n");
    assert_eq!(out("a b\nc\n", &["-d", "\\n"]), "a b c\n");
    assert_eq!(out("aAbAc", &["-d", "\\x41"]), "a b c\n");
    assert_eq!(out("a\nb", &["-d", "\\012"]), "a b\n");
    assert_eq!(out("a\0b", &["-d", "\\x"]), "a b\n");
    assert_eq!(out("aAb", &["-d", "\\x0x41"]), "a b\n");
    assert_eq!(out("anb", &["-d", "\\nx"]), "anb\n");
    assert_eq!(out("a,b:c", &["-d,", "-d:"]), "a,b c\n");
    assert_eq!(out("a,b\0c", &["-d,", "-0"]), "a,b c\n");
    assert_eq!(out("a,b,c", &["-L1", "-d,"]), "a\nb\nc\n");
    assert_eq!(out("a\0b\0c", &["-L2", "-0"]), "a b\nc\n");
    for (spec, msg) in [
        ("ab", "Invalid input delimiter specification ab: the delimiter must be either a single character or an escape sequence starting with \\."),
        ("\\q", "Invalid escape sequence \\q in input delimiter specification."),
        ("\\xZZ", "Invalid escape sequence \\xZZ in input delimiter specification; trailing characters ZZ not recognised."),
        ("\\777", "Invalid escape sequence \\777 in input delimiter specification; character values must not exceed 377."),
        ("\\x100", "Invalid escape sequence \\x100 in input delimiter specification; character values must not exceed ff."),
        ("\\8", "Invalid escape sequence \\8 in input delimiter specification; trailing characters 8 not recognised."),
        ("", "Invalid input delimiter specification : the delimiter must be either a single character or an escape sequence starting with \\."),
    ] {
        let (r, o, e) = run("a", &["-d", spec]);
        assert_eq!((r, o.as_str()), (1, ""), "spec {spec:?}");
        assert_eq!(e, format!("xargs: {msg}\n"), "spec {spec:?}");
    }
}

#[test]
fn replace_mode() {
    assert_eq!(
        out("a\n  b c \nd\n", &["-I{}", "echo", "[{}]"]),
        "[a]\n[b c ]\n[d]\n"
    );
    assert_eq!(out("x\n", &["-I", "XX", "echo", "XX-XX", "XX"]), "x-x x\n");
    assert_eq!(out("a\nb\n", &["-i", "echo", "[{}]"]), "[a]\n[b]\n");
    assert_eq!(out("a\nb\n", &["-i%", "echo", "[%]"]), "[a]\n[b]\n");
    assert_eq!(out("a\n", &["--replace=Q", "echo", "[Q]"]), "[a]\n");
    assert_eq!(out("", &["-I{}", "echo", "[{}]"]), "");
    assert_eq!(out("'a b'  c\n", &["-I{}", "echo", "[{}]"]), "[a b  c]\n");
    assert_eq!(out("\n\n  \n", &["-I{}", "echo", "[{}]"]), "");
    assert_eq!(out("a\\\nb\n", &["-I{}", "echo", "[{}]"]), "[a\nb]\n");
    assert_eq!(
        out("  END  \nb\n", &["-E", "END", "-I{}", "echo", "[{}]"]),
        "[END  ]\n[b]\n"
    );
    assert_eq!(
        out("a\nEND\nb\n", &["-E", "END", "-I{}", "echo", "{}"]),
        "a\n"
    );
    assert_eq!(
        out("a b\0c\0", &["-0", "-I{}", "echo", "[{}]"]),
        "[a b]\n[c]\n"
    );
    assert_eq!(
        out("  a,b", &["-d,", "-I{}", "echo", "[{}]"]),
        "[  a]\n[b]\n"
    );
    assert_eq!(out("a\nb\n", &["-I{}"]), "\n\n");
    assert_eq!(out("a\nb\n", &["-I{}", "echo", "hi"]), "hi\nhi\n");
    assert_eq!(out("aa\n", &["-s", "10", "-I{}", "echo", "{}{}"]), "aaaa\n");
    let (r, _, e) = run("a b\n", &["-I", "", "echo", "x"]);
    assert_eq!((r, e.as_str()), (1, "xargs: command too long\n"));
}

#[test]
fn size_limits() {
    assert_eq!(out("aa bb cc dd ee\n", &["-s10"]), "aa\nbb\ncc\ndd\nee\n");
    assert_eq!(out("aa bb\n", &["-s", "11"]), "aa bb\n");
    assert_eq!(out("aa bb\n", &["-s", "10"]), "aa\nbb\n");
    assert_eq!(
        out("aa bb cc dd ee\n", &["-s", "12", "-x", "-n", "2"]),
        "aa bb\ncc dd\nee\n"
    );
    assert_eq!(out("a\n", &["-s7"]), "a\n");
    let cases: &[(&str, &[&str], &str, &str)] = &[
        (
            "aa bb cc dd ee\n",
            &["-s10", "-x", "-n2"],
            "",
            "xargs: argument list too long\n",
        ),
        ("a\n", &["-s5"], "", "xargs: argument line too long\n"),
        (
            "a\n",
            &["-s1"],
            "",
            "xargs: cannot fit single argument within argument list size limit\n",
        ),
        (
            "a\n",
            &["-s", "6", "printf", "x"],
            "",
            "xargs: cannot fit single argument within argument list size limit\n",
        ),
        (
            "",
            &["-r", "-s", "3", "printf", "x"],
            "",
            "xargs: cannot fit single argument within argument list size limit\n",
        ),
        (
            "a bbbbbbbbbbbbbbbbbbb c\n",
            &["-s", "12"],
            "a\n",
            "xargs: argument line too long\n",
        ),
        (
            "aaa bbb ccc\n",
            &["-L1", "-s", "10"],
            "",
            "xargs: argument list too long\n",
        ),
        (
            "aaaaaaaaa\n",
            &["-s", "10", "-I{}", "echo", "{}"],
            "",
            "xargs: command too long\n",
        ),
        (
            "aaaaaaaa\n",
            &["-s", "10", "-I{}", "echo", "{}"],
            "",
            "xargs: argument list too long\n",
        ),
        (
            "a\n",
            &["-s", "3", "-I{}", "echo", "{}"],
            "",
            "xargs: cannot fit single argument within argument list size limit\n",
        ),
        (
            "aaaaaaaaaa\n",
            &["-s", "10", "-I{}", "echo", "{}"],
            "",
            "xargs: argument line too long\n",
        ),
        (
            "a\nbbbbbbbbbbbb\n",
            &["-s", "10", "-I{}", "echo", "{}"],
            "a\n",
            "xargs: argument line too long\n",
        ),
    ];
    for (input, args, o, e) in cases {
        let (r, got_o, got_e) = run(input, args);
        assert_eq!(
            (r, got_o.as_str(), got_e.as_str()),
            (1, *o, *e),
            "args {args:?}"
        );
    }
    let (r, o, e) = run("a\n", &["-s0"]);
    assert_eq!((r, o.as_str()), (1, ""));
    assert_eq!(e, "xargs: value 0 for -s option should be >= 1\nxargs: cannot fit single argument within argument list size limit\n");
    let (r, o, e) = run("a\n", &["-s", "99999999999"]);
    assert_eq!((r, o.as_str()), (0, "a\n"));
    assert_eq!(
        e,
        "xargs: value 99999999999 for -s option should be <= 30719\n"
    );
}

#[test]
fn exclusive_batching_options_warn() {
    let w = |a: &str, b: &str| {
        format!("xargs: warning: options {a} and {b} are mutually exclusive, ignoring previous {a} value\n")
    };
    let (_, o, e) = run("a b\nc\n", &["-n1", "-L1"]);
    assert_eq!((o.as_str(), e), ("a b\nc\n", w("--max-args", "-L")));
    let (_, o, e) = run("a b\nc\n", &["-L1", "-n1"]);
    assert_eq!(
        (o.as_str(), e),
        ("a\nb\nc\n", w("--max-lines", "--max-args/-n"))
    );
    let (_, o, e) = run("a b\nc\n", &["-I{}", "-n1", "echo", "{}"]);
    assert_eq!((o.as_str(), e.as_str()), ("a b\nc\n", ""));
    let (_, o, e) = run("a b\nc\n", &["-I{}", "-n2", "echo", "{}"]);
    assert_eq!(
        (o.as_str(), e),
        ("{} a b\n{} c\n", w("--replace", "--max-args/-n"))
    );
    let (_, o, e) = run("a b\nc\n", &["-n2", "-I{}", "echo", "{}"]);
    assert_eq!(
        (o.as_str(), e),
        ("a b\nc\n", w("--max-args", "--replace/-I/-i"))
    );
    let (_, o, e) = run("a b\nc\n", &["-I{}", "-L2", "echo", "{}"]);
    assert_eq!((o.as_str(), e), ("{} a b c\n", w("--replace", "-L")));
    let (_, _, e) = run("a\n", &["-n1", "--max-lines=1"]);
    assert_eq!(e, w("--max-args", "--max-lines/-l"));
    // -n after -I clears -I, and with it the implied -x
    let (r, o, _) = run("aaa bbb\n", &["-I{}", "-n2", "-s", "9", "echo"]);
    assert_eq!((r, o.as_str()), (0, "aaa\nbbb\n"));
}

#[test]
fn option_errors() {
    let t = "Try 'xargs --help' for more information.\n";
    let cases: &[(&[&str], &str)] = &[
        (&["-n0"], "xargs: value 0 for -n option should be >= 1\n"),
        (&["-n", "x"], "xargs: invalid number \"x\" for -n option\n"),
        (&["-n", ""], "xargs: invalid number \"\" for -n option\n"),
        (&["-n", "1 "], "xargs: invalid number \"1 \" for -n option\n"),
        (&["-L0"], "xargs: value 0 for -L option should be >= 1\n"),
        (&["-P", "-1"], "xargs: value -1 for -P option should be >= 0\n"),
        (&["-P", "99999999999"], "xargs: value 99999999999 for -P option should be <= 2147483647\n"),
        (&["-h"], "xargs: invalid option -- 'h'\n"),
        (&["-v"], "xargs: invalid option -- 'v'\n"),
        (&["--bogus"], "xargs: unrecognized option '--bogus'\n"),
        (&["-n"], "xargs: option requires an argument -- 'n'\n"),
        (&["--arg-file"], "xargs: option '--arg-file' requires an argument\n"),
        (&["--p"], "xargs: option '--process-slot-var' requires an argument\n"),
        (&["--null=x"], "xargs: option '--null' doesn't allow an argument\n"),
        (&["--max"], "xargs: option '--max' is ambiguous; possibilities: '--max-lines' '--max-args' '--max-chars' '--max-procs'\n"),
        (&["--e"], "xargs: option '--e' is ambiguous; possibilities: '--eof' '--exit'\n"),
        (&["--ver"], "xargs: option '--ver' is ambiguous; possibilities: '--verbose' '--version'\n"),
    ];
    for (args, msg) in cases {
        let (r, o, e) = run("a\n", args);
        assert_eq!((r, o.as_str()), (1, ""), "{args:?}");
        assert_eq!(e, format!("{msg}{t}"), "{args:?}");
    }
    let (r, _, e) = run("a\n", &["--process-slot-var=A=B"]);
    assert_eq!(r, 1);
    assert_eq!(
        e,
        "xargs: option --process-slot-var may not be set to a value which includes `='\n"
    );
    let (r, _, e) = run("a\n", &["--process-slot-var="]);
    assert_eq!(
        (r, e.as_str()),
        (
            1,
            "xargs: failed to unset environment variable : Invalid argument\n"
        )
    );
}

#[test]
fn help_version_and_abbreviations() {
    let (r, o, _) = run("", &["--help"]);
    assert_eq!(r, 0);
    assert!(o.starts_with("Usage: xargs [OPTION]... COMMAND [INITIAL-ARGS]...\n"));
    assert!(o.ends_with("<bug-findutils@gnu.org>.\n"));
    assert_eq!(o.lines().count(), 47);
    let (r, o, _) = run("", &["--version"]);
    assert_eq!((r, o.as_str()), (0, VERSION_TEXT));
    // sequential getopt: help wins before a later bad option
    assert_eq!(run("", &["--help", "--bogus"]).0, 0);
    assert_eq!(run("", &["--bogus", "--help"]).0, 1);
    assert_eq!(out("a b\n", &["--max-a=1"]), "a\nb\n");
    assert_eq!(out("a\n", &["--no-run"]), "a\n");
    assert_eq!(out("a\n", &["--", "echo", "x"]), "x a\n");
    assert_eq!(out("a\n", &["echo", "-n"]), "a");
    assert_eq!(out("a:b", &["--delimiter=:"]), "a b\n");
}

#[test]
fn no_run_if_empty() {
    assert_eq!(out("", &["-r"]), "");
    assert_eq!(out("  \n", &["-r", "echo", "x"]), "");
    assert_eq!(out("''\n", &["-r", "echo", "x"]), "x \n");
    assert_eq!(out("", &["-r", "-L1", "echo", "x"]), "");
    assert_eq!(out("", &["-L1", "echo", "x"]), "x\n");
    assert_eq!(out("", &["-n1", "echo", "x"]), "x\n");
    // a missing command never reports when nothing runs
    assert_eq!(run("", &["-r", "nosuchcmd-xargs-123"]).0, 0);
}

#[test]
fn verbose_quoting_matches_gnu() {
    let q = |s: &[u8]| String::from_utf8(shell_quote(s)).unwrap();
    let cases: &[(&[u8], &str)] = &[
        (b"x y", "'x y'"),
        (b"it's", "\"it's\""),
        (b"a\"b", "'a\"b'"),
        (b"$v", "'$v'"),
        (b"tab\tx", "'tab'$'\\t''x'"),
        (b"", "''"),
        (b"q*", "'q*'"),
        ("é".as_bytes(), "é"),
        (b"~h", "'~h'"),
        (b"a=b", "'a=b'"),
        (b"#c", "'#c'"),
        (b"x,y", "x,y"),
        (b"{}", "{}"),
        (b"!", "'!'"),
        (b"^", "'^'"),
        (b"x\x01y", "'x'$'\\001''y'"),
        (b"a\nb", "'a'$'\\n''b'"),
        (b"it's $x", "'it'\\''s $x'"),
        (b"it's \"x\"", "'it'\\''s \"x\"'"),
        (b"it's\\x", "'it'\\''s\\x'"),
        (b"it's ok", "\"it's ok\""),
        (b"it's (x)", "'it'\\''s (x)'"),
        (b"it's ~", "'it'\\''s ~'"),
        (b"it's {}", "'it'\\''s {}'"),
        (b"it's @", "\"it's @\""),
        (b"it's ]", "\"it's ]\""),
        (b"it's ?", "'it'\\''s ?'"),
        (b"it's %", "\"it's %\""),
        (b"{", "'{'"),
        (b"}", "'}'"),
        (b"a{", "a{"),
        (b"#", "'#'"),
        (b"a#", "a#"),
        (b"a~", "a~"),
        (b"=a", "'=a'"),
        (b"?", "'?'"),
        (b"x}", "x}"),
        (b"x\x01", "'x'$'\\001'"),
        (b"\x01x", "''$'\\001''x'"),
        (b"\x01\x02", "''$'\\001\\002'"),
        (b"a\tb\tc", "'a'$'\\t''b'$'\\t''c'"),
        (b"it's\tx", "'it'\\''s'$'\\t''x'"),
        (b"\x7f", "''$'\\177'"),
        (b"\xff", "''$'\\377'"),
        (b"a\xc3", "'a'$'\\303'"),
    ];
    for (arg, want) in cases {
        assert_eq!(q(arg), *want, "arg {:?}", String::from_utf8_lossy(arg));
    }
    let (r, o, e) = run("a b\n", &["-t", "-n1"]);
    assert_eq!(
        (r, o.as_str(), e.as_str()),
        (0, "a\nb\n", "echo a\necho b\n")
    );
    let (_, _, e) = run("", &["-t"]);
    assert_eq!(e, "echo\n");
    let (_, _, e) = run("a b\n", &["-t", "-I{}", "echo", "{}"]);
    assert_eq!(e, "echo 'a b'\n");
}

#[test]
fn interactive_prompts_through_the_tty() {
    let mut tty = FakeTty {
        answers: vec![Some("y"), Some("n")],
        fail_open: false,
        opened: 0,
    };
    let (r, o, e) = run_tty(b"a b\nc\n", &["-p", "-n2"], &mut tty);
    assert_eq!(
        (r, o.as_str(), e.as_str()),
        (0, "a b\n", "echo a b?...echo c?...")
    );
    assert_eq!(tty.opened, 1);
    // a declined command does not count: the -r-less final run prompts
    let mut tty = FakeTty {
        answers: vec![Some("n"), Some("n")],
        fail_open: false,
        opened: 0,
    };
    let (r, o, e) = run_tty(b"a\n", &["-p", "-n1"], &mut tty);
    assert_eq!((r, o.as_str(), e.as_str()), (0, "", "echo a?...echo?..."));
    let mut tty = FakeTty {
        answers: vec![Some("Yx")],
        fail_open: false,
        opened: 0,
    };
    assert_eq!(run_tty(b"a\n", &["-p"], &mut tty).1, "a\n");
    // EOF on the tty and no tty at all are fatal (GNU rc 1)
    let mut tty = FakeTty {
        answers: vec![None],
        fail_open: false,
        opened: 0,
    };
    let (r, o, e) = run_tty(b"a b c\n", &["-p"], &mut tty);
    assert_eq!((r, o.as_str()), (1, ""));
    assert_eq!(e, "echo a b c?...xargs: Failed to read from stdin\n");
    let (r, _, e) = run("a b\n", &["-p", "echo"]);
    assert_eq!(r, 1);
    assert_eq!(
        e,
        "echo a bxargs: failed to open /dev/tty for reading: No such device or address\n"
    );
    // -t with -p prints once (the prompt)
    let mut tty = FakeTty {
        answers: vec![Some("y")],
        fail_open: false,
        opened: 0,
    };
    let (_, _, e) = run_tty(b"a\n", &["-t", "-p"], &mut tty);
    assert_eq!(e, "echo a?...");
}

#[test]
fn arg_file_sources() {
    let sc = ScratchCtx::new("xargs-a");
    std::fs::write(sc.path("args.txt"), "f1 f2\nf3\n").unwrap();
    std::fs::create_dir_all(sc.path("d1")).unwrap();
    let env = MapEnv::new();
    let ctx = Ctx::new(sc.dir.clone(), &env);
    let go = |args: &[&str], input: &str| {
        let mut io = MemIo::new(input);
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = xargs_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    };
    assert_eq!(go(&["-a", "args.txt"], "ignored\n").1, "f1 f2 f3\n");
    assert_eq!(go(&["-a", "args.txt", "-L1"], "").1, "f1 f2\nf3\n");
    assert_eq!(
        go(&["-a", "nosuch.txt", "-a", "args.txt"], "").1,
        "f1 f2 f3\n"
    );
    assert_eq!(go(&["-a", "-"], "q r\n").1, "q r\n");
    assert_eq!(go(&["-a", "d1"], "").1, "\n");
    let (r, o, e) = go(&["-a", "nosuch.txt"], "");
    assert_eq!((r, o.as_str()), (1, ""));
    assert_eq!(
        e,
        "xargs: Cannot open input file 'nosuch.txt': No such file or directory\n"
    );
}

#[test]
fn show_limits_reports_the_windows_budget() {
    let (r, o, e) = run("", &["--show-limits", "-r", "-s", "100"]);
    assert_eq!((r, o.as_str()), (0, ""));
    let lines: Vec<&str> = e.lines().collect();
    assert_eq!(lines.len(), 6);
    assert!(lines[0].starts_with("Your environment variables take up "));
    assert_eq!(
        lines[1],
        "POSIX upper limit on argument length (this system): 30719"
    );
    assert_eq!(
        lines[4],
        "Size of command buffer we are actually using: 100"
    );
    assert_eq!(
        lines[5],
        "Maximum parallelism (--max-procs must be no greater): 2147483647"
    );
    // execution continues after the report
    assert_eq!(run("a\n", &["--show-limits"]).1, "a\n");
}

/// An endless input with a stdout that breaks after a few writes: the
/// run must stop (streaming, not slurping) with GNU's SIGPIPE face.
#[test]
fn streams_lazily_and_stops_on_broken_pipe() {
    struct Yes(u64);
    impl Read for Yes {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0 += buf.len() as u64;
            assert!(self.0 < 1 << 24, "xargs slurped its input");
            for pair in buf.chunks_mut(2) {
                pair[0] = b'y';
                if pair.len() > 1 {
                    pair[1] = b'\n';
                }
            }
            Ok(buf.len())
        }
    }
    struct Head(usize);
    impl Write for Head {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            self.0 -= 1;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let sc = ScratchCtx::new("xargs-yes");
    let ctx = sc.ctx();
    let mut input = Yes(0);
    let mut stdout = Head(5);
    let mut stderr = Vec::new();
    let mut io = Io {
        stdin: &mut input,
        stdout: &mut stdout,
        stderr: &mut stderr,
    };
    let owned: Vec<OsString> = vec!["-n1".into()];
    let r = xargs_cmd(&owned, &mut io, &ctx).unwrap();
    assert_eq!(r, 125);
    assert_eq!(
        String::from_utf8_lossy(&stderr),
        "xargs: echo: terminated by signal 13\n"
    );
}

#[cfg(windows)]
#[test]
fn child_exit_statuses() {
    let (r, _, _) = run("a b\n", &["-n1", "cmd", "/c", "exit", "3"]);
    assert_eq!(r, 123);
    let (r, _, e) = run("a b c\n", &["-n1", "cmd", "/c", "exit", "255"]);
    assert_eq!(r, 124);
    assert_eq!(e, "xargs: cmd: exited with status 255; aborting\n");
    let (r, _, e) = run("a b\n", &["-n1", "nosuchcmd-xargs-123"]);
    assert_eq!(r, 127);
    assert_eq!(e, "xargs: nosuchcmd-xargs-123: No such file or directory\n");
    let (r, _, e) = run("a\n", &[""]);
    assert_eq!(
        (r, e.as_str()),
        (127, "xargs: : No such file or directory\n")
    );
    let (r, _, e) = run("a\n", &["."]);
    assert_eq!((r, e.as_str()), (126, "xargs: .: Permission denied\n"));
    let (r, _, _) = run("a b c d e f\n", &["-n1", "-P3", "cmd", "/c", "exit", "0"]);
    assert_eq!(r, 0);
    let (r, _, _) = run("a b c d\n", &["-n1", "-P0", "cmd", "/c", "exit", "2"]);
    assert_eq!(r, 123);
    // NTSTATUS-shaped death (0xC0000005 access violation) -> signal 11
    let (r, _, e) = run("a\n", &["cmd", "/c", "exit", "-1073741819"]);
    assert_eq!(r, 125);
    assert_eq!(e, "xargs: cmd: terminated by signal 11\n");
}

#[cfg(unix)]
#[test]
fn unix_wait_any_keeps_the_finished_status() {
    use std::process::Command;
    let start = |script: &str| Running {
        child: Command::new("/bin/sh")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap(),
        name: b"sh".to_vec(),
        slot: None,
    };
    // Keep the first child blocked on its pipe until wait() closes stdin.
    let mut running = [start("read line; exit 0"), start("exit 7")];
    let idx = wait_any(&mut running);
    let first = running[0].child.wait().unwrap();
    let second = running[1].child.wait().unwrap();
    assert_eq!(idx, 1);
    assert!(first.success());
    assert_eq!(second.code(), Some(7));
}

#[cfg(unix)]
#[test]
fn unix_parallel_statuses_distinguish_signal_from_exit() {
    let args = ["-n1", "-P2", "/bin/sh", "-c", "kill -TERM $$"];
    let (rc, _, err) = run("x y\n", &args);
    assert_eq!(rc, 125);
    assert!(err.contains("terminated by signal 15"), "{err}");
    let (rc, _, err) = run("x y\n", &["-n1", "-P2", "/bin/sh", "-c", "exit 143"]);
    assert_eq!(rc, 123);
    assert!(err.is_empty());
}

/// 128+N is a shell re-encoding, not an observation Windows can make: the
/// child's exit value is identical whether it was killed by signal 9 or ran
/// `exit 137`, and GNU returns a silent 123 for the latter (findutils 4.9.0
/// xargs.c:1587-1588). The C++ leg pins the same ruling for 130/143 (#1319,
/// tests/unit/xargs/xargs_unit_test.cpp:1338-1356), so xa137 - scored
/// Rust-vs-C++ on this exact shape - must see 123 on both sides, never a
/// fabricated "terminated by signal N" plus 125.
#[cfg(windows)]
#[test]
fn shell_128_plus_n_stays_an_exit_status() {
    // 128 itself, the whole 129..=192 range a shell uses for 128+N, and the
    // 193..=254 tail are all ordinary statuses: 123, no diagnostic.
    for status in ["128", "129", "130", "137", "143", "192", "193", "254"] {
        let (r, _, e) = run("a\n", &["cmd", "/c", "exit", status]);
        assert_eq!((r, e.as_str()), (123, ""), "exit {status}");
    }
    // The other two paths stay pinned here so one test names all three.
    let (r, _, e) = run("a\n", &["cmd", "/c", "exit", "255"]);
    assert_eq!(
        (r, e.as_str()),
        (124, "xargs: cmd: exited with status 255; aborting\n")
    );
    // 0xC0000005, the NTSTATUS shape the OS itself reports.
    let (r, _, e) = run("a\n", &["cmd", "/c", "exit", "-1073741819"]);
    assert_eq!(
        (r, e.as_str()),
        (125, "xargs: cmd: terminated by signal 11\n")
    );
}

#[cfg(windows)]
#[test]
fn process_slot_var_and_batch_children() {
    let sc = ScratchCtx::new("xargs-slot");
    let bat = sc.path("slot.cmd");
    // exit with the slot number: slots are 0 and 1 under -P2
    std::fs::write(&bat, "@echo off\r\nexit /b %XSLOT%\r\n").unwrap();
    let script = bat.to_string_lossy().into_owned();
    let (r, _, e) = run(
        "a b c d\n",
        &["-n1", "-P1", "--process-slot-var=XSLOT", &script],
    );
    assert_eq!((r, e.as_str()), (0, ""));
    let (r, _, _) = run(
        "a b c d\n",
        &["-n1", "-P2", "--process-slot-var=XSLOT", &script],
    );
    assert_eq!(r, 123, "slot 1 must reach some child");
}

#[test]
fn windows_command_line_budget_splits_batches() {
    assert_eq!(win_quoted_len("abc"), 3);
    assert_eq!(win_quoted_len(""), 2);
    assert_eq!(win_quoted_len("a b"), 5);
    assert_eq!(win_quoted_len("a\"b"), 6);
    assert_eq!(win_quoted_len("a b\\"), 7);
    // GNU accounting would keep 3000 x 10-byte items in one 30719
    // batch; quoting each (they hold a space) still fits under 32766
    // UTF-16 units only because the budget splits independently.
    let item = "\"a b c d e\" ";
    let input: String = item.repeat(4000);
    let (r, _, e) = run(&input, &["cmd", "/c", "exit", "0"]);
    assert_eq!((r, e.as_str()), (0, ""));
}

#[test]
fn number_and_escape_parsers() {
    assert_eq!(strtol10(" 12"), Some(12));
    assert_eq!(strtol10("+3"), Some(3));
    assert_eq!(strtol10("-4"), Some(-4));
    assert_eq!(strtol10("4x"), None);
    assert_eq!(strtol10(""), None);
    assert_eq!(strtol10("99999999999999999999"), Some(i64::MAX));
    assert_eq!(strtoul(b"41", 16), (0x41, 2, false));
    assert_eq!(strtoul(b"0x41", 16), (0x41, 4, false));
    assert_eq!(strtoul(b"", 16), (0, 0, false));
    assert_eq!(strtoul(b"012", 8), (0o12, 3, false));
    assert_eq!(ntstatus_signal(0xC000_0005), 11);
    assert_eq!(ntstatus_signal(0xC000_013A), 2);
    assert_eq!(ntstatus_signal(0xC000_0409), 6);
    assert_eq!(ntstatus_signal(0xDEAD_BEEF), 9);
    // The one classifier child_done uses: only the NTSTATUS shape is a
    // signal death. An exit status never decodes, 128+N included.
    assert_eq!(child_death_signal(0xC000_0005), Some(11));
    assert_eq!(child_death_signal(0xC000_013A), Some(2));
    assert_eq!(child_death_signal(0xDEAD_BEEF), Some(9));
    for code in [0u32, 1, 3, 128, 129, 130, 137, 143, 192, 193, 254, 255] {
        assert_eq!(child_death_signal(code), None, "code {code}");
    }
}

#[test]
fn default_echo_preserves_non_utf8_bytes() {
    // Review regression: lossy_arg turned 0xff into U+FFFD before
    // the in-process echo saw it.
    let (r, out, _) = run_bytes(&[0xff, 0x00], &["-0"]);
    assert_eq!((r, out.as_slice()), (0, &[0xff, 0x0a][..]));
    // a "-n" item is an echo flag: operand printed without newline
    let mut input = b"-n\0".to_vec();
    input.extend_from_slice(&[0xff, 0x00]);
    let (r, out, _) = run_bytes(&input, &["-0"]);
    assert_eq!((r, out.as_slice()), (0, &[0xff][..]));
    // "-e" decodes the \x41 escape inside the second item; the 0xff
    // byte trailing it in the SAME item still passes raw
    let mut input = b"-e\0\\x41".to_vec();
    input.extend_from_slice(&[0xff, 0x00]);
    let (r, out, _) = run_bytes(&input, &["-0"]);
    assert_eq!((r, out.as_slice()), (0, &[0x41, 0xff, 0x0a][..]));
}

#[test]
fn cmd_c_tail_caret_escapes_metacharacters() {
    // Review regression: `&`/`>` reached cmd as command syntax. The
    // payload holds no space, so Win32 quoting leaves it bare; only
    // the caret tail keeps `ver>INJ_MARK` literal. Child stdout is
    // not captured (children inherit process stdio), so the marker
    // file is the observable.
    let sc = ScratchCtx::new("xargs-cmdc");
    let payload = b"a&ver>INJ_MARK\0".to_vec();
    for cmd in ["cmd", "CMD", "cmd.exe"] {
        let (r, _, e) = run_in(&sc.dir, &payload, &["-0", cmd, "/c", "echo"]);
        assert_eq!(r, 0, "cmd={cmd} err={:?}", String::from_utf8_lossy(&e));
        assert!(
            !sc.path("INJ_MARK").exists(),
            "cmd={cmd} let cmd syntax through"
        );
    }
    // /C uppercase + a full-path cmd (COMSPEC) spelling
    let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
    let argv: Vec<String> = ["-0", comspec.as_str(), "/C", "echo"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let argrefs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let (r, _, _) = run_in(&sc.dir, &payload, &argrefs);
    assert_eq!(r, 0);
    assert!(!sc.path("INJ_MARK").exists(), "fullpath cmd injected");
    // plain operands through the same tail stay literal too
    let (r, _, _) = run_in(&sc.dir, b"hello\0", &["-0", "cmd", "/c", "echo"]);
    assert_eq!(r, 0);
}

#[test]
fn cmd_c_budget_counts_caret_escapes() {
    // 3000 '&' per item: caret-escaped cost is ~6001 UTF-16 units
    // each, so the 8191 cmd budget fits ONE item per batch -> six
    // execs under -t; naive quoting (~3001) would fit two.
    let item = "&".repeat(3000);
    let mut input = Vec::new();
    for _ in 0..6 {
        input.extend_from_slice(item.as_bytes());
        input.push(0);
    }
    let (r, _, e) = run_bytes(&input, &["-t", "-0", "cmd", "/c", "rem"]);
    assert_eq!(r, 0);
    let execs = String::from_utf8_lossy(&e).lines().count();
    assert_eq!(execs, 6, "stderr={}", String::from_utf8_lossy(&e));
    // a single item whose escaped form exceeds the cap is the
    // existing "Argument list too long" 126, not a silent overflow
    let mut input = "&".repeat(9000).into_bytes();
    input.push(0);
    let (r, _, e) = run_bytes(&input, &["-0", "cmd", "/c", "echo"]);
    assert_eq!(r, 126);
    let e = String::from_utf8_lossy(&e);
    assert!(e.contains("Argument list too long"), "err={e}");
}

#[test]
fn cmd_escape_helpers() {
    assert!(is_cmd_image("cmd"));
    assert!(is_cmd_image("CMD.EXE"));
    assert!(is_cmd_image(r"C:\Windows\System32\cmd.exe"));
    assert!(is_cmd_image("/usr/bin/cmd"));
    assert!(!is_cmd_image("cmd.bat"));
    assert!(!is_cmd_image("mycmd.exe"));
    assert!(!is_cmd_image("echo"));
    assert_eq!(cmd_escape_arg("a&b c"), "a^&b^ c");
    assert_eq!(cmd_escape_arg("a^b\"c"), "a^^b^\"c");
    assert_eq!(cmd_escape_arg("plain"), "plain");
    assert_eq!(caret_escaped_len("a&b"), 4);
    assert_eq!(caret_escaped_len("ab"), 2);
}
