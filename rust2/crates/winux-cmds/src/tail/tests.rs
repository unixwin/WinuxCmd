use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
    let sc = ScratchCtx::new("tail");
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = tail_with_meta(&owned, &mut io.split(), &ctx, &StdinMeta::pipe_stream()).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn gnu_help_version_surface() {
    let (r, out, err) = run(&["--help"], "");
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert!(out.starts_with("Usage: tail [OPTION]... [FILE]...\n"));
    assert!(out.contains("  -f, --follow[={name|descriptor}]"));
    assert!(out.ends_with("info '(coreutils) tail invocation'\n"));
    let (r, out, _) = run(&["--version"], "");
    assert_eq!(r, 0);
    assert!(out.starts_with("tail (GNU coreutils) 9.4\n"));
    assert!(out.ends_with("and Jim Meyering.\n"));
}

#[test]
fn count_option_last_wins() {
    // GNU 9.4 (WSL probes): the LAST -c/-n occurrence assigns
    // count_lines and n_units together — unit AND value.
    let five = "h1\nh2\nh3\nh4\nh5\n";
    // -n 2 -c 3: bytes win -> last 3 bytes "h5\n"
    assert_eq!(run(&["-n", "2", "-c", "3"], five).1, "h5\n");
    // -c 3 -n 2: lines win -> last 2 lines
    assert_eq!(run(&["-c", "3", "-n", "2"], five).1, "h4\nh5\n");
    // +N from_start is sticky: -n +3 -c 2 still starts at byte 2
    assert_eq!(run(&["-n", "+3", "-c", "2"], "abcdefg").1, "bcdefg");
    // -c +3 -n 2: lines from start at line 2
    assert_eq!(run(&["-c", "+3", "-n", "2"], five).1, "h2\nh3\nh4\nh5\n");
    // a later bare count does NOT clear sticky from_start:
    // -n +2 -n 1 -> FromStart(1) prints everything (probed GNU 9.4)
    assert_eq!(run(&["-n", "+2", "-n", "1"], five).1, five);
    assert_eq!(run(&["-n", "1", "-n", "+2"], five).1, "h2\nh3\nh4\nh5\n");
}

#[test]
fn defaults_and_counts() {
    let twelve: String = (1..=12).map(|i| format!("{i}\n")).collect();
    let last10: String = (3..=12).map(|i| format!("{i}\n")).collect();
    assert_eq!(run(&[], &twelve).1, last10);
    assert_eq!(run(&["-n", "2"], "a\nb\nc\n").1, "b\nc\n");
    assert_eq!(run(&["-n", "-2"], "a\nb\nc\n").1, "b\nc\n");
    assert_eq!(run(&["-n", "+2"], "a\nb\nc\n").1, "b\nc\n");
    // probed quirks: -n -0 prints nothing, -n +0 prints everything
    assert_eq!(run(&["-n", "-0"], "a\nb\n").1, "");
    assert_eq!(run(&["-n", "+0"], "a\nb\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "+5"], "a\nb\nc\n").1, "");
    assert_eq!(run(&["-n", "99"], "a\nb\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "0"], "a\nb\n").1, "");
    assert!(run(&["-n", "x"], "a\n")
        .2
        .contains("invalid number of lines"));
    assert_eq!(run(&["-3"], "a\nb\nc\nd\n").1, "b\nc\nd\n");
    assert_eq!(run(&[], "abc").1, "abc");
}

#[test]
fn byte_counts() {
    assert_eq!(run(&["-c", "2"], "abcde").1, "de");
    assert_eq!(run(&["-c", "-2"], "abcde").1, "de");
    assert_eq!(run(&["-c", "+2"], "abcde").1, "bcde");
    assert_eq!(run(&["-c", "+0"], "ab").1, "ab");
    assert_eq!(run(&["-c", "-0"], "ab").1, "");
    assert_eq!(run(&["-c", "+99"], "ab\n").1, "");
    assert!(run(&["-c", "x"], "abc")
        .2
        .contains("invalid number of bytes"));
}

#[test]
fn zero_terminated() {
    assert_eq!(run(&["-z", "-n", "2"], "a\0b\0c\0").1, "b\0c\0");
    assert_eq!(run(&["-z", "-n", "+2"], "a\0b\0c\0").1, "b\0c\0");
}

#[test]
fn file_headers() {
    let sc = ScratchCtx::new("tail-files");
    std::fs::write(sc.path("f1"), "1\n2\n3\n").unwrap();
    std::fs::write(sc.path("f2"), "4\n5\n").unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["f1", "f2"].iter().map(Into::into).collect();
    let r = tail_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "==> f1 <==\n1\n2\n3\n\n==> f2 <==\n4\n5\n");
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["-q", "f1", "f2"].iter().map(Into::into).collect();
    tail_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(io.out(), "1\n2\n3\n4\n5\n");
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["-v", "f1"].iter().map(Into::into).collect();
    tail_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(io.out(), "==> f1 <==\n1\n2\n3\n");
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["-v", "-"].iter().map(Into::into).collect();
    tail_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(io.out(), "==> standard input <==\n");
    // The /dev/stdin family drains fd 0 like '-', keeping the operand
    // spelling in the header (GNU 9.4: `tail -v -n 2 /dev/stdin < f`).
    for operand in ["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"] {
        let mut io = MemIo::new("a\nb\n");
        let owned: Vec<OsString> = ["-v", "-n", "1", operand].iter().map(Into::into).collect();
        let r = tail_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(io.out(), format!("==> {operand} <==\nb\n"));
    }
}

#[test]
fn errors_continue_and_follow_subset() {
    let sc = ScratchCtx::new("tail-err");
    std::fs::write(sc.path("f2"), "b\n").unwrap();
    std::fs::create_dir(sc.path("adir")).unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["missing", "f2"].iter().map(Into::into).collect();
    let r = tail_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert_eq!(io.out(), "==> f2 <==\nb\n");
    assert!(io
        .err()
        .starts_with("tail: cannot open 'missing' for reading:"));
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["adir"].iter().map(Into::into).collect();
    let r = tail_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(io
        .err()
        .contains("tail: error reading 'adir': Is a directory"));
    // -f on a pipe stdin: POSIX ignores -f, dump and exit 0
    let (r, out, err) = run(&["-f", "-n", "1"], "a\nb\n");
    assert_eq!(r, 0);
    assert_eq!(out, "b\n");
    assert!(err.is_empty());
    assert_eq!(run(&["--bogus"], "x\n").0, 1);
}

fn run_in(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = tail_with_meta(&owned, &mut io.split(), &ctx, &StdinMeta::pipe_stream()).unwrap();
    (r, io.out(), io.err())
}

/// Like `run_in`, but with explicit stdin metadata and stdin bytes
/// (the injected Disk-stdin shapes).
fn run_meta(
    sc: &ScratchCtx,
    stdin: &str,
    meta: &StdinMeta,
    args: &[&str],
) -> (u32, String, String) {
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = tail_with_meta(&owned, &mut io.split(), &ctx, meta).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn partial_last_record_counts() {
    // regression: the whole-buffer path indexed bounds[-1] (panic)
    assert_eq!(run(&["-n", "1"], "a\nb").1, "b");
    assert_eq!(run(&["-n", "2"], "a\nb\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "2"], "a\nb").1, "a\nb");
    assert_eq!(run(&["-n", "1"], "abc").1, "abc");
    assert_eq!(last_records_start(b"a\nb\nc\n", 2, b'\n'), 2);
    assert_eq!(last_records_start(b"a\nb\nc", 2, b'\n'), 2);
    assert_eq!(last_records_start(b"\n\n", 1, b'\n'), 1);
}

#[test]
fn regular_file_dump_seeks_from_the_end() {
    let sc = ScratchCtx::new("tail-seek");
    // > one 64 KiB chunk so the backward scan crosses a boundary
    let body: String = (0..20000).map(|i| format!("line{i}\n")).collect();
    std::fs::write(sc.path("big"), &body).unwrap();
    std::fs::write(sc.path("p"), "x\ny\nzz").unwrap();
    assert_eq!(run_in(&sc, &["-n", "2", "big"]).1, "line19998\nline19999\n");
    let tail3: String = body
        .lines()
        .skip(20000 - 9000)
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(run_in(&sc, &["-n", "9000", "big"]).1, tail3);
    assert_eq!(run_in(&sc, &["-c", "4", "big"]).1, "999\n");
    assert_eq!(
        run_in(&sc, &["-n", "+19999", "big"]).1,
        "line19998\nline19999\n"
    );
    assert_eq!(run_in(&sc, &["-n", "1", "p"]).1, "zz");
    assert_eq!(run_in(&sc, &["-n", "+2", "p"]).1, "y\nzz");
    assert_eq!(run_in(&sc, &["-c", "+3", "p"]).1, "y\nzz");
    assert_eq!(run_in(&sc, &["-c", "+99", "p"]).1, "");
    assert_eq!(run_in(&sc, &["-c", "99", "p"]).1, "x\ny\nzz");
}

#[test]
fn follow_scan_order_and_rewrite() {
    let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
    let (s, out) = scan_follow(&os(&["--follow=name", "f"])).unwrap();
    assert_eq!(
        s,
        FollowScan {
            forever: true,
            by_name: true,
            retry_from_f: false
        }
    );
    assert_eq!(out, os(&["--follow", "f"]));
    // a later -f re-assigns descriptor mode, -F's retry sticks
    let (s, _) = scan_follow(&os(&["-F", "-f"])).unwrap();
    assert!(s.forever && !s.by_name && s.retry_from_f);
    let (s, out) = scan_follow(&os(&["--fo=n", "-qF"])).unwrap();
    assert!(s.by_name);
    assert_eq!(out, os(&["--follow", "-qF"]));
    // option values are not options; `--` ends the scan
    let (s, _) = scan_follow(&os(&["-n", "-f", "-s", "-F"])).unwrap();
    assert!(!s.forever);
    let (s, _) = scan_follow(&os(&["--", "-f"])).unwrap();
    assert!(!s.forever);
    let (s, _) = scan_follow(&os(&["--follow", "name"])).unwrap();
    assert!(s.forever && !s.by_name);
    assert!(scan_follow(&os(&["--follow=x"]))
        .unwrap_err()
        .starts_with("tail: invalid argument 'x' for '--follow'\n"));
    assert!(scan_follow(&os(&["--follow="]))
        .unwrap_err()
        .starts_with("tail: ambiguous argument"));
}

#[test]
fn value_parsers() {
    assert_eq!(parse_seconds("0.1"), Some(0.1));
    assert_eq!(parse_seconds(" 0.5"), Some(0.5));
    assert_eq!(parse_seconds("1e-1"), Some(0.1));
    assert_eq!(parse_seconds("0x10"), Some(16.0));
    assert_eq!(parse_seconds("0x1.8p1"), Some(3.0));
    assert_eq!(parse_seconds("inf"), Some(f64::INFINITY));
    assert_eq!(parse_seconds(".5"), Some(0.5));
    assert!(parse_seconds("nan").unwrap().is_nan());
    assert_eq!(parse_seconds("-1"), Some(-1.0));
    for bad in ["", "x", "0.1x", "1 ", "e5", "1e"] {
        assert_eq!(parse_seconds(bad), None, "{bad:?}");
    }
    assert_eq!(parse_dec_max("5", 10), Ok(5));
    assert_eq!(parse_dec_max(" +5", 10), Ok(5));
    assert_eq!(parse_dec_max("-1", 10), Err(false));
    assert_eq!(parse_dec_max("x", 10), Err(false));
    assert_eq!(parse_dec_max("11", 10), Err(true));
    assert_eq!(
        parse_dec_max("99999999999999999999999", u64::MAX as u128),
        Err(true)
    );
}

#[test]
fn follow_option_diagnostics() {
    let sc = ScratchCtx::new("tail-fopt");
    std::fs::write(sc.path("f"), "a\n").unwrap();
    let (r, _, e) = run_in(&sc, &["-f", "-s", "x", "f"]);
    assert_eq!(
        (r, e.as_str()),
        (1, "tail: invalid number of seconds: 'x'\n")
    );
    let (r, _, e) = run_in(&sc, &["-f", "--pid=99999999999", "f"]);
    assert_eq!(r, 1);
    assert!(e.ends_with(": Value too large for defined data type\n"));
    let (r, _, e) = run_in(&sc, &["-F", "-"]);
    assert_eq!((r, e.as_str()), (1, "tail: cannot follow '-' by name\n"));
    let (r, o, e) = run_in(&sc, &["--retry", "f"]);
    assert_eq!((r, o.as_str()), (0, "a\n"));
    assert!(e.contains("--retry ignored"));
    let (r, _, e) = run_in(&sc, &["--pid=5", "f"]);
    assert_eq!(r, 0);
    assert!(e.contains("PID ignored"));
    // zero count, no follow: nothing is opened
    assert_eq!(
        run_in(&sc, &["-n", "0", "missing"]),
        (0, String::new(), String::new())
    );
}

const DEAD: &str = "--pid=2147483647";

/// Inbox sleeper: %SystemRoot%\System32\ping.exe by absolute path.
/// `cmd /c ping` leans on cmd's own PATH search, which a sufficiently
/// polluted PATH can break; spawning ping.exe directly keeps the pid
/// alive for the full ~2 s (`-n 3`) regardless of PATH contents.
#[cfg(windows)]
fn ping_exe() -> String {
    let root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    root.join("System32")
        .join("ping.exe")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn follow_mode_last_occurrence_wins() {
    // tail.c:2185-2193: every -f/--follow/-F ASSIGNS follow_mode.
    // -F also sets reopen_inaccessible_files; the warning shape is
    // the GNU-observable proof of the final mode (probed WSL 9.4).
    let sc = ScratchCtx::new("tail-lastwins");
    std::fs::write(sc.path("f"), "a\n").unwrap();
    let (r, o, e) = run_in(&sc, &["-F", "--follow=descriptor", DEAD, "f"]);
    assert_eq!((r, o.as_str()), (0, "a\n"));
    assert_eq!(
        e,
        "tail: warning: --retry only effective for the initial open\n"
    );
    let (r, o, e) = run_in(&sc, &["--follow=descriptor", "-F", DEAD, "f"]);
    assert_eq!((r, o.as_str(), e.as_str()), (0, "a\n", ""));
}

#[test]
fn desc_retry_missing_only_keeps_initial_open_status() {
    // GNU: -f --retry (descriptor mode) on an initially missing name
    // keeps trying, but the run's status is the initial-open failure
    // (tail.c's polling fallback returns tail_file's `ok`). Probed
    // WSL 9.4: rc 1, warning + cannot-open on stderr.
    let sc = ScratchCtx::new("tail-retry-missing");
    let (r, o, e) = run_in(&sc, &["-f", "--retry", DEAD, "missing"]);
    assert_eq!((r, o.as_str()), (1, ""));
    assert_eq!(
        e,
        "tail: warning: --retry only effective for the initial open\n\
         tail: cannot open 'missing' for reading: No such file or directory\n"
    );
}

#[test]
fn retired_1x_follow_extensions_are_unrecognized() {
    // coreutils 9.4 tail.c:237 long_options[] has neither --debug
    // nor --use-polling; the 1.x follow-diagnostic switches are
    // retired. Probed WSL 9.4 (LC_ALL=C.UTF-8): rc 1, stderr only,
    // ASCII quotes in the getopt diagnostic.
    for opt in ["--debug", "--use-polling"] {
        let (r, out, err) = run(&[opt, "-n", "1"], "x\n");
        assert_eq!(r, 1, "{opt}");
        assert!(out.is_empty(), "{opt}");
        assert_eq!(
            err,
            format!("tail: unrecognized option '{opt}'\nTry 'tail --help' for more information.\n"),
            "{opt}"
        );
    }
}

#[test]
fn follow_with_dead_writer_terminates_like_gnu() {
    let sc = ScratchCtx::new("tail-dead");
    std::fs::write(sc.path("f"), "a\nb\n").unwrap();
    std::fs::write(sc.path("g"), "x\n").unwrap();
    std::fs::create_dir(sc.path("dd")).unwrap();
    assert_eq!(
        run_in(&sc, &["-f", DEAD, "f"]),
        (0, "a\nb\n".into(), String::new())
    );
    let (r, o, _) = run_in(&sc, &["-f", DEAD, "f", "g"]);
    assert_eq!((r, o.as_str()), (0, "==> f <==\na\nb\n\n==> g <==\nx\n"));
    let (r, _, e) = run_in(&sc, &["-f", "missing"]);
    assert_eq!(r, 1);
    assert!(e.ends_with("tail: no files remaining\n"));
    // the exit status follows GNU's inotify/polling choice (p1.sh)
    assert_eq!(run_in(&sc, &["-f", DEAD, "missing", "f"]).0, 1);
    assert_eq!(run_in(&sc, &["-F", DEAD, "missing", "f"]).0, 0);
    assert_eq!(run_in(&sc, &["-F", DEAD, "missing"]).0, 1);
    let (r, o, e) = run_in(&sc, &["-F", DEAD, "dd", "f"]);
    assert_eq!((r, o.as_str()), (0, "==> dd <==\n\n==> f <==\na\nb\n"));
    assert!(e.ends_with("tail: dd: cannot follow end of this type of file\n"));
    let (r, _, e) = run_in(&sc, &["-f", DEAD, "dd"]);
    assert_eq!(r, 1);
    assert!(e.contains("; giving up on this name\ntail: no files remaining\n"));
    // -c +N past EOF leaves the offset past the size: GNU reports a
    // truncation at the first follow check
    let (r, o, e) = run_in(&sc, &["-f", "-c", "+99", DEAD, "f"]);
    assert_eq!((r, o.as_str()), (0, "a\nb\n"));
    assert_eq!(e, "tail: f: file truncated\n");
}

#[cfg(windows)]
#[test]
fn follow_live_append_truncate_and_pid_exit() {
    let sc = ScratchCtx::new("tail-live");
    let f = sc.path("f");
    std::fs::write(&f, "a\n").unwrap();
    // the writer stand-in: a child that lives ~2 s
    let mut child = std::process::Command::new(ping_exe())
        .args(["-n", "3", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = format!("--pid={}", child.id());
    let path = f.clone();
    let writer = std::thread::spawn(move || {
        use std::io::Write as _;
        std::thread::sleep(std::time::Duration::from_millis(400));
        let mut h = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        h.write_all(b"b\n").unwrap();
        drop(h);
        std::thread::sleep(std::time::Duration::from_millis(400));
        std::fs::write(&path, "").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(400));
        std::fs::write(&path, "new\n").unwrap();
    });
    let (r, o, e) = run_in(&sc, &["-f", "-s", "0.1", &pid, "f"]);
    writer.join().unwrap();
    let _ = child.wait();
    assert_eq!(r, 0);
    assert_eq!(o, "a\nb\nnew\n");
    assert_eq!(e, "tail: f: file truncated\n");
}

#[test]
fn stdin_follow_target_is_injected() {
    // The Disk-stdin follow runs entirely on injected IO: MemIo stdin
    // plus an injected follow path (no process handle anywhere — the
    // command reopens the host-named file with its own handle).
    let sc = ScratchCtx::new("tail-stdinmeta");
    let f = sc.path("in");
    std::fs::write(&f, "a\nb\n").unwrap();
    let meta = StdinMeta {
        kind: StdinKind::Disk,
        follow_path: Some(f.clone()),
    };
    // GNU follows fd 0 by descriptor: dump, idle until the writer
    // (dead pid) ends the run.
    let (r, o, e) = run_meta(&sc, "a\nb\n", &meta, &["-f", DEAD, "-"]);
    assert_eq!(r, 0);
    assert_eq!(o, "a\nb\n");
    assert_eq!(e, "");
    // Disk class but no follow path: consumed input cannot grow, dump
    // only — same terminating shape.
    let meta = StdinMeta {
        kind: StdinKind::Disk,
        follow_path: None,
    };
    let (r, o, e) = run_meta(&sc, "a\nb\n", &meta, &["-f", DEAD, "-"]);
    assert_eq!(r, 0);
    assert_eq!(o, "a\nb\n");
    assert_eq!(e, "");
    // The registry default (pipe class) ignores -f like GNU's
    // `printf x | tail -f` (POSIX ignore_fifo_and_pipe).
    let (r, o, e) = run_meta(&sc, "a\nb\n", &StdinMeta::pipe_stream(), &["-f", "-"]);
    assert_eq!(r, 0);
    assert_eq!(o, "a\nb\n");
    assert_eq!(e, "");
}

#[test]
fn stdin_follow_from_start_bytes_reports_truncation_like_gnu() {
    // Probed (p3, WSL 9.4): `-f -c +99` lseeks fd 0 to 98, past the
    // 3-byte file; the first follow check sees size < consumed and
    // prints `'standard input': file truncated`, re-dumping from 0.
    // GNU quotes "standard input" because quotef quotes names with
    // shell-special characters — the space here (tail.c tail_forever).
    let sc = ScratchCtx::new("tail-stdin-c99");
    let f = sc.path("in");
    std::fs::write(&f, "ab\n").unwrap();
    let meta = StdinMeta {
        kind: StdinKind::Disk,
        follow_path: Some(f),
    };
    let (r, o, e) = run_meta(&sc, "ab\n", &meta, &["-f", "-c", "+99", DEAD, "-"]);
    assert_eq!(r, 0);
    assert_eq!(o, "ab\n");
    assert_eq!(e, "tail: 'standard input': file truncated\n");
}

#[test]
fn stdin_follow_truncate_wording_matches_gnu() {
    // Probed (p2, WSL 9.4): truncating a followed regular-file stdin
    // prints `tail: 'standard input': file truncated` (quoted by
    // quotef, the space) and re-dumps from 0.
    let sc = ScratchCtx::new("tail-stdin-trunc");
    let f = sc.path("in");
    std::fs::write(&f, "1\n2\n3\n").unwrap();
    let meta = StdinMeta {
        kind: StdinKind::Disk,
        follow_path: Some(f.clone()),
    };
    std::fs::write(&f, "").unwrap();
    let (r, o, e) = run_meta(&sc, "1\n2\n3\n", &meta, &["-f", DEAD, "-"]);
    assert_eq!(r, 0);
    assert_eq!(o, "1\n2\n3\n");
    assert_eq!(e, "tail: 'standard input': file truncated\n");
}

#[cfg(windows)]
#[test]
fn follow_stdin_disk_injected_live_append() {
    // The follow runtime proof under injection: MemIo stdin + an
    // injected follow path, a real writer thread appending to that
    // file while the loop polls (GNU p1: appended lines appear).
    let sc = ScratchCtx::new("tail-stdin-live");
    let f = sc.path("in");
    std::fs::write(&f, "a\nb\n").unwrap();
    let mut child = std::process::Command::new(ping_exe())
        .args(["-n", "3", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = format!("--pid={}", child.id());
    let path = f.clone();
    let writer = std::thread::spawn(move || {
        use std::io::Write as _;
        std::thread::sleep(std::time::Duration::from_millis(400));
        let mut h = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        h.write_all(b"c\n").unwrap();
    });
    let meta = StdinMeta {
        kind: StdinKind::Disk,
        follow_path: Some(f),
    };
    let mut io = MemIo::new("a\nb\n");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["-f", "-s", "0.1", &pid, "-"]
        .iter()
        .map(Into::into)
        .collect();
    let r = tail_with_meta(&owned, &mut io.split(), &ctx, &meta).unwrap();
    writer.join().unwrap();
    let _ = child.wait();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "a\nb\nc\n");
    assert_eq!(io.err(), "");
}

#[test]
fn posix_absolute_glob_operand_expands() {
    // #1973: under the WINUX_SHELL_GLOB=native opt-in a "/c/..."
    // pattern must expand over the named directory (it used to fold
    // to "//c/...", miss, and fall back to the literal pattern).
    let mut sc = ScratchCtx::new("tail-posix-glob");
    std::fs::write(sc.path("t1.txt"), "one\n").unwrap();
    std::fs::write(sc.path("t2.txt"), "two\n").unwrap();
    sc.env.set("WINUX_SHELL_GLOB", "native");
    let pattern = format!("{}/t*.txt", sc.posix());
    let (r, out, err) = run_in(&sc, &[pattern.as_str()]);
    assert_eq!(r, 0, "{err}");
    assert_eq!(out.matches("txt <==").count(), 2, "{out}");
    assert!(out.contains("one\n") && out.contains("two\n"), "{out}");
}

#[test]
fn literal_posix_operand_stays_literal() {
    // No metacharacter: the operand is never globbed, and the native
    // fold still resolves the file.
    let mut sc = ScratchCtx::new("tail-posix-literal");
    std::fs::write(sc.path("one.txt"), "payload\n").unwrap();
    sc.env.set("WINUX_SHELL_GLOB", "native");
    let operand = format!("{}/one.txt", sc.posix());
    let (r, out, err) = run_in(&sc, &[operand.as_str()]);
    assert_eq!((r, out.as_str(), err.as_str()), (0, "payload\n", ""));
}
