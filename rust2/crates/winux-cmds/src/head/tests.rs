use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
    let sc = ScratchCtx::new("head");
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn gnu_help_version_surface() {
    let (r, out, err) = run(&["--help"], "");
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert!(out.starts_with("Usage: head [OPTION]... [FILE]...\n"));
    assert!(out.contains("  -c, --bytes=[-]NUM"));
    assert!(out.ends_with("info '(coreutils) head invocation'\n"));
    let (r, out, _) = run(&["--version"], "");
    assert_eq!(r, 0);
    assert!(out.starts_with("head (GNU coreutils) 9.4\n"));
    assert!(out.ends_with("Written by David MacKenzie and Jim Meyering.\n"));
}

#[test]
fn xnum_gnu_grammar() {
    // xdectoumax(s, 0, UINTMAX_MAX, "bkKmMGTPEZYRQ0", err, 0):
    // blanks and '+' skip, '-' is invalid, suffixes scale by 1024
    // (1000 with B/D), a bare suffix char means 1x.
    assert_eq!(xdectoumax_count("3"), Ok(3));
    assert_eq!(xdectoumax_count("+3"), Ok(3));
    assert_eq!(xdectoumax_count(" 3"), Ok(3));
    assert_eq!(xdectoumax_count("3 "), Err(CountVal::Invalid));
    assert_eq!(xdectoumax_count("-2"), Err(CountVal::Invalid));
    assert_eq!(xdectoumax_count("x"), Err(CountVal::Invalid));
    assert_eq!(xdectoumax_count("1x"), Err(CountVal::Invalid));
    assert_eq!(xdectoumax_count(""), Err(CountVal::Invalid));
    assert_eq!(xdectoumax_count("1b"), Ok(512));
    assert_eq!(xdectoumax_count("2K"), Ok(2048));
    assert_eq!(xdectoumax_count("K"), Ok(1024));
    assert_eq!(xdectoumax_count("kB"), Ok(1000));
    assert_eq!(xdectoumax_count("kiB"), Ok(1024));
    assert_eq!(xdectoumax_count("1ki"), Err(CountVal::Invalid));
    assert_eq!(xdectoumax_count("5kB"), Ok(5000));
    assert_eq!(xdectoumax_count("5KiB"), Ok(5120));
    assert_eq!(xdectoumax_count("5kD"), Ok(5000));
    assert_eq!(xdectoumax_count("5kd"), Err(CountVal::Invalid));
    assert_eq!(xdectoumax_count("0x10"), Err(CountVal::Invalid));
    assert_eq!(
        xdectoumax_count("18446744073709551615"),
        Ok(u64::MAX as u128)
    );
    assert_eq!(
        xdectoumax_count("18446744073709551616"),
        Err(CountVal::Overflow)
    );
    assert_eq!(
        xdectoumax_count("99999999999999999999"),
        Err(CountVal::Overflow)
    );
    // mantissa fits but the 'b' scale overflows: still EOVERFLOW
    assert_eq!(
        xdectoumax_count("9999999999999999999b"),
        Err(CountVal::Overflow)
    );
}

#[test]
fn count_option_last_wins() {
    // GNU 9.4 (WSL probes): head has NO sticky state — the last
    // -c/-n occurrence assigns count_lines, elide_from_end and
    // n_units wholesale.
    let five = "h1\nh2\nh3\nh4\nh5\n";
    assert_eq!(run(&["-c", "5", "-n", "2"], five).1, "h1\nh2\n");
    assert_eq!(run(&["-n", "2", "-c", "5"], five).1, "h1\nh2");
    // the elide sign follows the LAST count option too
    assert_eq!(run(&["-n", "-2", "-c", "3"], five).1, "h1\n");
    assert_eq!(run(&["-c", "3", "-n", "-2"], five).1, "h1\nh2\nh3\n");
    // the first invalid count in argv order dies before --help
    let (r, _, err) = run(&["-n", "x", "--help"], "");
    assert_eq!(r, 1);
    assert!(err.contains("invalid number of lines"));
    let (r, out, _) = run(&["--help", "-n", "x"], "");
    assert_eq!(r, 0);
    assert!(out.starts_with("Usage: head"));
}

#[test]
fn obsolete_num_forms() {
    // head.c main's argv[1] `-NUM[clbkmqvz]*` form: letters assign,
    // b/k/m leave a multiplier char appended to the digits.
    let five = "h1\nh2\nh3\nh4\nh5\n";
    assert_eq!(run(&["-2"], five).1, "h1\nh2\n");
    assert_eq!(run(&["-2c"], five).1, "h1");
    assert_eq!(run(&["-2l"], five).1, "h1\nh2\n");
    // "-5bl" -> bytes then lines with mult 'b' still attached:
    // parses "5b" = 2560 LINES (the multiplier survives 'l')
    assert_eq!(run(&["-2bl"], five).1, five);
    // "-2bc" -> 'c' resets the multiplier: plain 2 bytes
    assert_eq!(run(&["-2bc"], five).1, "h1");
    // a getopt -c/-n after the obsolete form reassigns everything
    assert_eq!(run(&["-2", "-c", "3"], five).1, "h1\n");
    // invalid trailing letter
    let (r, _, err) = run(&["-2x"], five);
    assert_eq!(r, 1);
    assert!(err.contains("invalid trailing option -- x"));
    // digit overflow in the obsolete form
    let (r, _, err) = run(&["-99999999999999999999"], five);
    assert_eq!(r, 1);
    assert!(err.contains("invalid number of lines"));
    assert!(err.contains("Value too large"));
    // -NUM anywhere but argv[1] is getopt's "invalid trailing option"
    let (r, _, err) = run(&["f", "-2"], five);
    assert_eq!(r, 1);
    assert!(err.contains("invalid trailing option -- 2"));
}

#[test]
fn defaults_and_counts() {
    let twelve: String = (1..=12).map(|i| format!("{i}\n")).collect();
    let (r, out, _) = run(&[], &twelve);
    assert_eq!(r, 0);
    let first10: String = (1..=10).map(|i| format!("{i}\n")).collect();
    assert_eq!(out, first10);

    assert_eq!(run(&["-n", "2"], "a\nb\nc\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "+2"], "a\nb\nc\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "-2"], "a\nb\nc\nd\ne\n").1, "a\nb\nc\n");
    // GNU quirk probed: head -n -0 prints everything
    assert_eq!(run(&["-n", "-0"], "a\nb\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "99"], "a\nb\n").1, "a\nb\n");
    assert_eq!(run(&["-n", "0"], "a\nb\n").1, "");
    assert_eq!(run(&["-n", "x"], "a\n").0, 1);
    assert!(run(&["-n", "x"], "a\n")
        .2
        .contains("invalid number of lines"));
    // no trailing newline on the last kept record
    assert_eq!(run(&[], "abc").1, "abc");
}

#[test]
fn byte_counts() {
    assert_eq!(run(&["-c", "2"], "abcde").1, "ab");
    assert_eq!(run(&["-c", "-2"], "abcde").1, "abc");
    assert_eq!(run(&["-c", "+2"], "abcde").1, "ab");
    assert_eq!(run(&["-c", "0"], "abcde").1, "");
    assert_eq!(run(&["-c", "1b"], "abcde").1, "abcde");
    assert!(run(&["-c", "x"], "abc")
        .2
        .contains("invalid number of bytes"));
    assert_eq!(run(&["--bytes=1"], "ab\n").1, "a");
    assert_eq!(run(&["--lines=1"], "ab\n").1, "ab\n");
    assert_eq!(run(&["-3"], "a\nb\nc\nd\n").1, "a\nb\nc\n");
}

#[test]
fn zero_terminated() {
    assert_eq!(run(&["-z", "-n", "2"], "a\0b\0c\0").1, "a\0b\0");
    assert_eq!(run(&["-z", "-n", "-1"], "a\0b\0").1, "a\0");
}

#[test]
fn file_headers() {
    let sc = ScratchCtx::new("head-files");
    std::fs::write(sc.path("f1"), "1\n2\n3\n").unwrap();
    std::fs::write(sc.path("f2"), "4\n5\n").unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["f1", "f2"].iter().map(Into::into).collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "==> f1 <==\n1\n2\n3\n\n==> f2 <==\n4\n5\n");
    // -q suppresses; -v forces on even for one file; '-' says stdin
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["-q", "f1", "f2"].iter().map(Into::into).collect();
    head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(io.out(), "1\n2\n3\n4\n5\n");
    let mut io = MemIo::new("x\n");
    let owned: Vec<OsString> = ["-v"].iter().map(Into::into).collect();
    head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(io.out(), "==> standard input <==\nx\n");
    let mut io = MemIo::new("x\n");
    let owned: Vec<OsString> = ["-v", "-"].iter().map(Into::into).collect();
    head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(io.out(), "==> standard input <==\nx\n");
    // The /dev/stdin family reads fd 0 like '-', but GNU keeps the
    // operand spelling in the header (regressions/71-head-dev-stdin-pipe).
    for operand in ["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"] {
        let mut io = MemIo::new("y\n");
        let owned: Vec<OsString> = ["-v", operand].iter().map(Into::into).collect();
        head_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(io.out(), format!("==> {operand} <==\ny\n"));
        assert_eq!(io.err(), "");
    }
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["f1"].iter().map(Into::into).collect();
    head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(io.out(), "1\n2\n3\n");
}

#[test]
fn errors_and_mixed_operands() {
    let sc = ScratchCtx::new("head-err");
    std::fs::write(sc.path("f2"), "b\n").unwrap();
    std::fs::create_dir(sc.path("adir")).unwrap();
    // missing file: rc 1, message, later files continue
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["missing", "f2"].iter().map(Into::into).collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert_eq!(io.out(), "==> f2 <==\nb\n");
    assert!(io
        .err()
        .starts_with("head: cannot open 'missing' for reading:"));
    // directory operand dies at the read like POSIX
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["adir"].iter().map(Into::into).collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(io
        .err()
        .contains("head: error reading 'adir': Is a directory"));
    // mixed stdin and files keep header order
    let mut io = MemIo::new("s\n");
    let owned: Vec<OsString> = ["-v", "f2", "-"].iter().map(Into::into).collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "==> f2 <==\nb\n\n==> standard input <==\ns\n");
    assert_eq!(run(&["--bogus"], "x\n").0, 1);
}

/// A reader that returns at most `max` bytes per call and counts the
/// calls, so a test can prove head stopped instead of draining to EOF.
struct Trickle {
    data: Vec<u8>,
    pos: usize,
    max: usize,
    reads: usize,
}

impl Read for Trickle {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reads += 1;
        let want = buf.len().min(self.max).min(self.data.len() - self.pos);
        buf[..want].copy_from_slice(&self.data[self.pos..self.pos + want]);
        self.pos += want;
        Ok(want)
    }
}

#[test]
fn stream_stops_at_the_requested_record_live_pipeline() {
    // head.c:head_lines: a live producer must see the reader stop after
    // the Nth delimiter, not wait for EOF (the `yes | head -n 3` shape).
    let data = b"pipeline\npipeline\npipeline\npipeline\n".to_vec();
    let mut r = Trickle {
        data,
        pos: 0,
        max: 9,
        reads: 0,
    };
    let mut out = Vec::new();
    stream_records(&mut r, Count::First(3), b'\n', false, &mut out).unwrap();
    assert_eq!(out, b"pipeline\npipeline\npipeline\n");
    // Three 9-byte chunks suffice; reading to EOF would need five.
    assert_eq!(r.reads, 3);
}

#[test]
fn stream_stops_at_the_requested_byte_count() {
    // copy_fd stops at N bytes; /dev/zero never reaches EOF.
    let data = vec![0u8; 64];
    let mut r = Trickle {
        data,
        pos: 0,
        max: 4,
        reads: 0,
    };
    let mut out = Vec::new();
    stream_records(&mut r, Count::First(8), b'\n', true, &mut out).unwrap();
    assert_eq!(out, vec![0u8; 8]);
    assert_eq!(r.reads, 2);
}

#[test]
fn dev_zero_streams_the_requested_prefix() {
    // niubash#993 §5: the synthesized device is an infinite reader; the
    // byte count must end the read (ctest head_c_dev_zero_yields_nul_bytes).
    let (r, out, err) = run(&["-c", "4", "/dev/zero"], "");
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert_eq!(out.as_bytes(), &[0u8; 4]);
    let (r, out, _) = run(&["-c", "0", "/dev/urandom"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
}

#[test]
fn elide_counts_an_unterminated_trailing_fragment_as_a_record() {
    // head.c:elide_tail_lines_pipe: the incomplete last line counts, so
    // `head -n -1` drops it and keeps the rest (probed WSL 9.4).
    assert_eq!(run(&["-n", "-1"], "a\nb").1, "a\n");
    assert_eq!(run(&["-n", "-2"], "l1\nl2\nl3\nl4").1, "l1\nl2\n");
    assert_eq!(run(&["-n", "-1"], "a").1, "");
    assert_eq!(run(&["-n", "-1"], "a\nb\nc\n").1, "a\nb\n");
    assert_eq!(run(&["-z", "-n", "-1"], "a\0b").1, "a\0");
    // UINTMAX_MAX elides everything without reading (head.c:843).
    let (r, out, err) = run(&["-n", "-18446744073709551615"], "a\nb\n");
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert!(out.is_empty());
}

#[test]
fn elide_bytes_window_and_short_input() {
    // head.c:elide_tail_bytes_pipe: keep only the last K bytes.
    assert_eq!(run(&["-c", "-1"], "abcdef").1, "abcde");
    assert_eq!(run(&["-c", "-3"], "abcdefgh").1, "abcde");
    assert_eq!(run(&["-c", "-4"], "abc").1, "");
    assert_eq!(run(&["-c", "-0"], "a\nb").1, "a\nb");
    // head.c:1077-1081 (v9.4): -c -K is bounded by OFF_T_MAX.
    let (r, out, err) = run(&["-c", "-18446744073709551615"], "a\n");
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert!(err.contains("invalid number of bytes"));
    assert!(err.contains("Value too large for defined data type"));
}

#[test]
fn wildcard_operands_expand_over_the_directory() {
    // The 1.x glob contract (crate::glob): Windows shells do not expand
    // before the applet, so head does it; unmatched patterns stay
    // literal and reach the open diagnostic.
    let sc = ScratchCtx::new("head-glob");
    std::fs::write(sc.path("file2.txt"), "line4\nline5\n").unwrap();
    std::fs::write(sc.path("file1.txt"), "line1\nline2\n").unwrap();
    std::fs::write(sc.path("other.log"), "log1\n").unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["-n", "1", "*.txt"].iter().map(Into::into).collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    // Sorted like the POSIX shell's expansion, and *.log is excluded.
    assert_eq!(
        io.out(),
        "==> file1.txt <==\nline1\n\n==> file2.txt <==\nline4\n"
    );
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["*.nomatch"].iter().map(Into::into).collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(io
        .err()
        .contains("head: cannot open '*.nomatch' for reading:"));
}

#[test]
fn posix_absolute_glob_operand_expands() {
    // #1973: the drive dialect folds in the glob entry point, so a
    // "/c/..." pattern expands over the named directory.
    let sc = ScratchCtx::new("head-posix-glob");
    std::fs::write(sc.path("p1.txt"), "one\n").unwrap();
    std::fs::write(sc.path("p2.txt"), "two\n").unwrap();
    let ctx = sc.ctx();
    let pattern = format!("{}/p*.txt", sc.posix());
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["-n", "1", pattern.as_str()]
        .iter()
        .map(Into::into)
        .collect();
    let r = head_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    // Two files, one line each, headers in sorted expansion order.
    assert_eq!(
        io.out()
            .lines()
            .filter(|l| *l == "one" || *l == "two")
            .count(),
        2
    );
    assert_eq!(io.out().matches("txt <==").count(), 2);
}

#[test]
fn head_write_error_reports_and_exits_one() {
    struct FullWriter;
    impl std::io::Write for FullWriter {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "No space left on device",
            ))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let sc = ScratchCtx::new("head-full");
    std::fs::write(sc.path("src.txt"), b"hello\n").unwrap();
    let mut stdin = std::io::empty();
    let mut stdout = FullWriter;
    let mut stderr = Vec::new();
    let mut io = Io {
        stdin: &mut stdin,
        stdout: &mut stdout,
        stderr: &mut stderr,
    };
    let args = vec![OsString::from("src.txt")];
    let rc = head_cmd(&args, &mut io, &sc.ctx()).unwrap();
    assert_eq!(rc, 1);
    let err = String::from_utf8_lossy(&stderr);
    assert!(err.contains("No space left on device"), "err={err}");
}
