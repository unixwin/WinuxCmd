use std::ffi::OsString;
use winux_core::test_support::{MemIo, ScratchCtx};

struct Run {
    rc: u32,
    out: String,
    err: String,
    dir: std::path::PathBuf,
    _sc: ScratchCtx,
}

fn run(setup: &[(&str, &str)], stdin: &str, args: &[&str]) -> Run {
    run_with(
        |sc| {
            for (name, content) in setup {
                std::fs::write(sc.path(name), content).unwrap();
            }
        },
        stdin,
        args,
    )
}

fn run_with<F: FnOnce(&ScratchCtx)>(prepare: F, stdin: &str, args: &[&str]) -> Run {
    let sc = ScratchCtx::new("shuf");
    prepare(&sc);
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let rc = super::shuf_cmd(&owned, &mut io.split(), &ctx).unwrap();
    Run {
        rc,
        out: io.out(),
        err: io.err(),
        dir: sc.dir.clone(),
        _sc: sc,
    }
}

const SEED: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const F5: &str = "a\nb\nc\nd\ne\n";

#[test]
fn adjacent_reversed_range_is_empty() {
    for args in [&["-i", "3-2"][..], &["-i", "3-2", "-n", "1"]] {
        let r = run(&[], "ignored", args);
        assert_eq!((r.rc, r.out, r.err), (0, String::new(), String::new()));
    }
    assert_eq!(run(&[], "", &["-i", "3-1"]).rc, 1);
    assert_eq!(
        run(&[], "", &["-r", "-i", "3-2"]).err,
        "shuf: no lines to repeat\n"
    );
}

#[test]
fn random_source_is_gnu_deterministic() {
    // Byte-for-byte GNU 9.4 probe (target/probe/s1.sh): with a fixed
    // seed file the emitted permutation is exactly this.
    let r = run(
        &[("f5.txt", F5), ("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "f5.txt"],
    );
    assert_eq!((r.rc, r.out.as_str()), (0, "d\nc\ne\na\nb\n"));

    let r = run(
        &[
            (
                "n20.txt",
                "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n17\n18\n19\n20\n",
            ),
            ("seed.bin", SEED),
        ],
        "",
        &["--random-source=seed.bin", "-n", "5", "n20.txt"],
    );
    assert_eq!((r.rc, r.out.as_str()), (0, "9\n12\n14\n4\n7\n"));

    let r = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "-i", "1-10"],
    );
    assert_eq!(
        (r.rc, r.out.as_str()),
        (0, "9\n6\n4\n10\n5\n2\n1\n3\n7\n8\n")
    );

    let r = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "-i", "0-9", "-n", "3"],
    );
    assert_eq!((r.rc, r.out.as_str()), (0, "8\n5\n3\n"));

    let r = run(
        &[("seed.bin", SEED)],
        "",
        &[
            "--random-source=seed.bin",
            "-r",
            "-n",
            "6",
            "-e",
            "a",
            "b",
            "c",
        ],
    );
    assert_eq!((r.rc, r.out.as_str()), (0, "a\nb\nc\nb\na\nb\n"));
}

#[test]
fn random_source_zero_terminated_and_output_file() {
    let r = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "-z", "-i", "1-5"],
    );
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "4\0 3\0 5\0 1\0 2\0".replace(' ', ""));
    assert!(r.out.as_bytes().ends_with(&[b'2', 0]));

    let r = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "-o", "out.txt", "-i", "1-5"],
    );
    assert_eq!((r.rc, r.out.as_str()), (0, ""));
    let written = std::fs::read_to_string(r.dir.join("out.txt")).unwrap();
    assert_eq!(written, "4\n3\n5\n1\n2\n");
}

#[test]
fn random_seed_matches_cpp_model_shapes() {
    // Deterministic across runs (SHA3/ChaCha12); the exact bytes are the
    // C++ product model, gate-checked win-side.
    let a = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-seed", "x", "-i", "1-8"],
    );
    let b = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-seed", "x", "-i", "1-8"],
    );
    assert_eq!((a.rc, b.rc), (0, 0));
    assert_eq!(a.out, b.out);
    let mut sorted: Vec<&str> = a.out.lines().collect();
    sorted.sort_unstable();
    assert_eq!(sorted, ["1", "2", "3", "4", "5", "6", "7", "8"]);
}

#[test]
fn default_rng_and_deferred_range() {
    // exit-mode rows: rc only, content arbitrary but a valid permutation
    let r = run(&[], "", &["-i", "1-5"]);
    assert_eq!(r.rc, 0);
    let mut sorted: Vec<&str> = r.out.lines().collect();
    sorted.sort_unstable();
    assert_eq!(sorted, ["1", "2", "3", "4", "5"]);

    let r = run(&[], "", &["-n", "2", "-i", "1-100"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out.lines().count(), 2);

    let r = run(&[("f.txt", F5)], "", &["-n", "2", "f.txt"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out.lines().count(), 2);
}

#[test]
fn echo_and_stdin_modes() {
    let r = run(&[], "", &["-e", "a", "b"]);
    assert_eq!(r.rc, 0);
    let mut sorted: Vec<&str> = r.out.lines().collect();
    sorted.sort_unstable();
    assert_eq!(sorted, ["a", "b"]);

    let r = run(&[], "p\nq\n", &["--random-source=/dev/null-x", "-e", "x"]);
    // missing source file -> rc 1 with GNU's open diagnostic
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("No such file or directory"));

    // stdin via "-" with a deterministic source: seed A's first byte
    // ('0' = 0x30) is even, so the 2-record shuffle keeps the order
    // (GNU probed "p q").
    let sc_setup = [("_seed", SEED)];
    let r = run(&sc_setup, "p\nq\n", &["--random-source=_seed", "-"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "p\nq\n");

    // odd first byte swaps ("abcde" -> 'a' 0x61): GNU probed "y x"
    let r = run(&[("sb", "abcde")], "x\ny\n", &["--random-source=sb", "-"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "y\nx\n");
}

#[test]
fn records_and_edges() {
    // no trailing newline keeps the final record; seeded order follows
    // the first byte's parity (GNU: even '0' -> no swap)
    let sc_setup = [("_seed", SEED)];
    let r = run(&sc_setup, "x\ny", &["--random-source=_seed", "-"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "x\ny\n");

    // a source exhausted mid-SHUFFLE dies with end-of-file and no
    // output; randint.c recycles a byte's entropy, so one byte is
    // enough for 4 lines but not for 6 (GNU probed 2026-11-17).
    let r = run(&[("one", "\x01")], "", &["--random-source=one", "4l.txt"]);
    assert_eq!(r.rc, 1); // missing operand file in this bare call
    let r = run(
        &[("one", "\x01"), ("4l.txt", "1\n2\n3\n4\n")],
        "",
        &["--random-source=one", "4l.txt"],
    );
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "2\n1\n3\n4\n");

    let r = run(
        &[("empty.bin", ""), ("3l.txt", "1\n2\n3\n")],
        "",
        &["--random-source=empty.bin", "3l.txt"],
    );
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "");
    assert!(r.err.contains("'empty.bin': end of file"));

    let r = run(
        &[("one.bin", "x"), ("5l.txt", "1\n2\n3\n4\n5\n")],
        "",
        &["--random-source=one.bin", "5l.txt"],
    );
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "1\n2\n3\n4\n5\n");

    let r = run(
        &[("one.bin", "x"), ("6l.txt", "1\n2\n3\n4\n5\n6\n")],
        "",
        &["--random-source=one.bin", "6l.txt"],
    );
    assert_eq!(r.rc, 1);
    assert_eq!(r.out, "");
    assert!(r.err.contains("'one.bin': end of file"));

    // empty file: silent success rc 0
    let r = run(&[("empty.txt", "")], "", &["empty.txt"]);
    assert_eq!(r.rc, 0);
    assert_eq!(r.out, "");

    // -r with no lines: "no lines to repeat" rc 1
    let r = run(&[("empty.txt", "")], "", &["-r", "-n", "2", "empty.txt"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("no lines to repeat"));

    // missing file operand
    let r = run(&[], "", &["nosuch.txt"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("nosuch.txt: No such file or directory"));

    // head count 0: empty output, -o file created empty
    let r = run(&[], "", &["-n", "0", "-o", "o.txt", "-i", "1-5"]);
    assert_eq!(r.rc, 0);
    assert_eq!(
        std::fs::read(r.dir.join("o.txt")).unwrap(),
        Vec::<u8>::new()
    );

    // -n bigger than population: whole population (GNU probed d c e a b)
    let r = run(
        &[("f5.txt", F5), ("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "-n", "10", "f5.txt"],
    );
    assert_eq!((r.rc, r.out.as_str()), (0, "d\nc\ne\na\nb\n"));

    // -n 100 over a range with a source (GNU probed 1 2 3)
    let r = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "-n", "100", "-i", "1-3"],
    );
    assert_eq!((r.rc, r.out.as_str()), (0, "1\n2\n3\n"));

    // overflowing -n is no limit (deterministic with source)
    let r = run(
        &[("seed.bin", SEED)],
        "",
        &[
            "--random-source=seed.bin",
            "-n",
            "99999999999999999999",
            "-i",
            "1-3",
        ],
    );
    assert_eq!(r.rc, 0);
    let mut sorted: Vec<&str> = r.out.lines().collect();
    sorted.sort_unstable();
    assert_eq!(sorted, ["1", "2", "3"]);
}

#[test]
fn input_output_source_diagnostics() {
    // GNU 9.4 probes (2026-11-17, WSL /tmp/shufprobe1.sh + probe3.sh);
    // input/output operands use quotef (bare unless the name needs
    // shell escaping), directories surface from the READ side.
    let r = run(&[], "", &["nosuch.txt"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "shuf: nosuch.txt: No such file or directory\n");

    let r = run(&[], "", &["no such"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "shuf: 'no such': No such file or directory\n");

    let r = run_with(
        |sc| std::fs::create_dir(sc.path("indir")).unwrap(),
        "",
        &["indir"],
    );
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "shuf: read error: Is a directory\n");

    // Output open failure: quotef + errno (shuf.c:578).
    let r = run(&[], "", &["-o", "nodir/out", "-i", "1-2"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "shuf: nodir/out: No such file or directory\n");

    // Output path is a directory: GNU opens it and fails on the write,
    // reporting "Is a directory" (quotef names the path).
    let r = run_with(
        |sc| std::fs::create_dir(sc.path("odir")).unwrap(),
        "",
        &["-o", "odir", "-i", "1-2"],
    );
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "shuf: odir: Is a directory\n");

    // --random-source: open failure quotef, directory = read failure.
    let r = run(&[], "", &["--random-source=no such", "-i", "1-2"]);
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "shuf: 'no such': No such file or directory\n");

    let r = run_with(
        |sc| std::fs::create_dir(sc.path("sdir")).unwrap(),
        "",
        &["--random-source=sdir", "-i", "1-2"],
    );
    assert_eq!(r.rc, 1);
    assert_eq!(r.err, "shuf: 'sdir': read error: Is a directory\n");
}

#[test]
fn usage_errors() {
    let cases: [(&[&str], &str); 9] = [
        (&["-i", "5-1"], "invalid input range: '5-1'"),
        (&["-i", "abc"], "invalid input range: 'abc'"),
        (
            &["-i", "1-99999999999999999999999"],
            "invalid input range: '1-99999999999999999999999': Value too large for defined data type",
        ),
        (&["-i", "5"], "invalid input range: '5'"),
        (&["-e", "-i", "1-3"], "cannot combine -e and -i options"),
        (&["-i", "1-3", "extra"], "extra operand 'extra'"),
        (&["f1", "f2"], "extra operand 'f2'"),
        (&["-n", "xyz", "-i", "1-5"], "invalid line count: 'xyz'"),
        (&["-i", "1-2", "-i", "3-4"], "multiple -i options specified"),
    ];
    for (args, expected) in cases {
        let r = run(&[("f1", "a\n"), ("f2", "b\n")], "", args);
        assert_eq!(r.rc, 1, "args={args:?}");
        assert!(r.err.contains(expected), "args={args:?} err={}", r.err);
    }
    // Try line accompanies the usage-class errors
    let r = run(&[], "", &["-e", "-i", "1-3"]);
    assert!(r.err.contains("Try 'shuf --help' for more information."));
    // repeated identical -o / --random-source values are fine
    let r = run(
        &[("s1", SEED)],
        "",
        &[
            "-o",
            "o1",
            "-o",
            "o1",
            "--random-source=s1",
            "--random-source=s1",
            "-i",
            "1-2",
        ],
    );
    assert_eq!(r.rc, 0);
    // differing -o values die
    let r = run(&[], "", &["-o", "a", "-o", "b", "-i", "1-2"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("multiple output files specified"));
    // seed vs source mutual exclusion (WinuxCmd extension rule)
    let r = run(
        &[("s1", SEED)],
        "",
        &["--random-seed", "x", "--random-source=s1", "-i", "1-2"],
    );
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("mutually exclusive"));
    // -o unwritable path
    let r = run(&[], "", &["-o", "/nosuchdir/out", "-i", "1-2"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("/nosuchdir/out"));
}

#[test]
fn gnu_help_version_surface() {
    let r = run(&[], "", &["--help"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.starts_with("Usage: shuf [OPTION]... [FILE]\n"));
    assert!(r.out.ends_with("info '(coreutils) shuf invocation'\n"));
    let r = run(&[], "", &["--version"]);
    assert_eq!(r.rc, 0);
    assert!(r.out.starts_with("shuf (GNU coreutils) 9.4\n"));
    assert!(r.out.ends_with("Written by Paul Eggert.\n"));
    // GNU has no -h short option
    let r = run(&[], "", &["-h"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid option -- 'h'"));
    let r = run(&[], "", &["-x"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid option -- 'x'"));
}

#[test]
fn range_edges() {
    // " 1-3": GNU xstrtoumax tolerates the space (rc 0, probed); the C++
    // value model rejects it -> win-classified row.
    let r = run(&[], "", &["-i", " 1-3"]);
    assert_eq!(r.rc, 1);
    assert!(r.err.contains("invalid input range: ' 1-3'"));
    // huge but in-range endpoints materialize without -n
    let r = run(
        &[("seed.bin", SEED)],
        "",
        &["--random-source=seed.bin", "-n", "3", "-i", "0-999"],
    );
    assert_eq!(r.rc, 0);
    assert_eq!(r.out.lines().count(), 3);
}
