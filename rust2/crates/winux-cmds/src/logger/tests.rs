use super::*;
use winux_core::test_support::{os, MemIo, ScratchCtx};

/// Scratch context with the TEST_LOGGER clock/host/pid hooks set:
/// 1700000000 is 2023-11-14T22:13:20Z.
fn fixture(tag: &str) -> ScratchCtx {
    let mut sb = ScratchCtx::new(tag);
    sb.env.set("LOGGER_TEST_TIMEOFDAY", "1700000000.012345");
    sb.env.set("LOGGER_TEST_HOSTNAME", "myhost.example.com");
    sb.env.set("LOGGER_TEST_GETPID", "4242");
    sb.env.set("USERNAME", "tester");
    sb
}

fn run(sb: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
    let ctx = sb.ctx();
    let mut h = MemIo::new(stdin);
    let rc = {
        let mut io = h.split();
        logger_cmd(&os(args), &mut io, &ctx).unwrap()
    };
    (rc, h.out(), h.err())
}

const TS: &str = "Nov 14 22:13:20";

#[test]
fn stderr_echo_is_the_local_syslog_line() {
    let sb = fixture("logger-local");
    let (rc, out, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "hello", "world"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, "");
    assert_eq!(err, format!("<13>{TS} tg: hello world\n"));

    // the default tag is the login name
    let (_, _, err) = run(&sb, &["--no-act", "-s", "msg"], "");
    assert_eq!(err, format!("<13>{TS} tester: msg\n"));
    // an explicitly empty tag stays empty (ctl.tag = optarg)
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "", "msg"], "");
    assert_eq!(err, format!("<13>{TS} : msg\n"));
}

#[test]
fn pid_forms() {
    let sb = fixture("logger-pid");
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-i", "hi"], "");
    assert_eq!(err, format!("<13>{TS} tg[4242]: hi\n"));
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "--id=777", "hi"], "");
    assert_eq!(err, format!("<13>{TS} tg[777]: hi\n"));
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "--id=0", "hi"], "");
    assert_eq!(err, format!("<13>{TS} tg: hi\n"));
    // optional_argument: a detached word is a message word
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "--id", "55", "hi"], "");
    assert_eq!(err, format!("<13>{TS} tg[4242]: 55 hi\n"));
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "--id=4294967295", "hi"],
        "",
    );
    assert_eq!(err, format!("<13>{TS} tg[-1]: hi\n"));
    let (rc, _, err) = run(&sb, &["--no-act", "-s", "--id=abc", "hi"], "");
    assert_eq!(rc, 1);
    assert_eq!(err, "logger: failed to parse id: 'abc'\n");
    let (rc, _, err) = run(&sb, &["--no-act", "-s", "--id=-5", "hi"], "");
    assert_eq!(rc, 1);
    assert_eq!(
        err,
        "logger: failed to parse id: '-5': Numerical result out of range\n"
    );
}

#[test]
fn pencode_matches_util_linux() {
    let sb = fixture("logger-pencode");
    let ctx = sb.ctx();
    let ok = |s: &str| pencode(&ctx, s).unwrap();
    assert_eq!(ok("3"), 11); // bare level: user facility
    assert_eq!(ok("7"), 15);
    assert_eq!(ok("0"), 8);
    assert_eq!(ok("16"), 8); // "none" (INTERNAL_NOPRI) masks to 0
    assert_eq!(ok("USER.ERR"), 11); // strcasecmp
    assert_eq!(ok("kern.err"), 11); // kern is remapped to user
    assert_eq!(ok("0.3"), 11);
    assert_eq!(ok("8.3"), 11); // numeric facilities are shifted codes
    assert_eq!(ok("none"), 8);
    assert_eq!(ok("mark.info"), 198);
    assert_eq!(ok("security.info"), 38);
    assert_eq!(ok("Local0.Debug"), 135);
    assert_eq!(ok("184.7"), 191);
    assert_eq!(ok("007"), 15);
    assert_eq!(ok("LOCAL7.panic"), 184);
    let bad = |s: &str| pencode(&ctx, s).unwrap_err();
    assert_eq!(bad("13"), "unknown priority name: 13");
    assert_eq!(bad("1.3"), "unknown facility name: 1");
    // strchr() splits at the FIRST dot
    assert_eq!(bad("user.err.foo"), "unknown priority name: err.foo");
    assert_eq!(bad("user."), "unknown priority name: ");
    assert_eq!(bad(".err"), "unknown facility name: ");
    assert_eq!(bad("3x"), "unknown priority name: 3x");
    assert_eq!(bad("+1"), "unknown priority name: +1");

    let (rc, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "-p", "local3.warn", "m"],
        "",
    );
    assert_eq!(rc, 0);
    assert_eq!(err, format!("<156>{TS} tg: m\n"));
    let (rc, _, err) = run(&sb, &["-p", "bogus.info", "m"], "");
    assert_eq!(rc, 1);
    assert_eq!(err, "logger: unknown facility name: bogus\n");
}

fn with(extra: &[&'static str]) -> Vec<&'static str> {
    let mut v = vec!["--no-act", "-s", "-t", "tg"];
    v.extend_from_slice(extra);
    v
}

#[test]
fn windows_clock_quality() {
    let ok="Leap Indicator: 0 (ok)\nStratum: 3 (secondary)\nPrecision: -23\nRoot Delay: 0.0080000s\nRoot Dispersion: 0.0010000s";
    assert_eq!(
        time_quality(root_distance(ok)),
        [
            r#"tzKnown="1""#,
            r#"isSynced="1""#,
            r#"syncAccuracy="5000""#
        ]
    );
    assert_eq!(root_distance(&ok.replace(": 0 (", ": 3 (")), None);
    assert_eq!(root_distance(&ok.replace(": 3 (", ": 0 (")), None);
    assert_eq!(root_distance("service unavailable"), None);
}

#[test]
fn rfc5424_header_and_snips() {
    let sb = fixture("logger-5424");
    let tq = "[timeQuality tzKnown=\"1\" isSynced=\"0\"]";
    let (_, _, err) = run(&sb, &with(&["--rfc5424", "msg"]), "");
    assert_eq!(
        err,
        format!("<13>1 2023-11-14T22:13:20.012345+00:00 myhost.example.com tg - - {tq} msg\n")
    );
    let (_, _, err) = run(&sb, &with(&["--rfc5424=notime", "msg"]), "");
    assert_eq!(err, "<13>1 - myhost.example.com tg - - - msg\n");
    let (_, _, err) = run(&sb, &with(&["--rfc5424=notq", "msg"]), "");
    assert_eq!(
        err,
        "<13>1 2023-11-14T22:13:20.012345+00:00 myhost.example.com tg - - - msg\n"
    );
    let (_, _, err) = run(&sb, &with(&["--rfc5424=notq,nohost,bogus", "msg"]), "");
    assert_eq!(
        err,
        "logger: ignoring unknown option argument: bogus\n\
         <13>1 2023-11-14T22:13:20.012345+00:00 - tg - - - msg\n"
    );
    let (_, _, err) = run(
        &sb,
        &with(&[
            "--rfc5424=notime",
            "-i",
            "--msgid",
            "ID47",
            "--sd-id",
            "x@1",
            "--sd-id",
            "exampleSDID@32473",
            "--sd-param",
            "iut=\"3\"",
            "--sd-param",
            "eventSource=\"App\"",
            "msg",
        ]),
        "",
    );
    assert_eq!(
        err,
        "<13>1 - myhost.example.com tg 4242 ID47 [exampleSDID@32473 iut=\"3\" eventSource=\"App\"] msg\n"
    );
    // a user timeQuality element replaces the automatic one
    let (_, _, err) = run(
        &sb,
        &with(&[
            "--rfc5424=nohost",
            "--sd-id",
            "timeQuality",
            "--sd-param",
            "tzKnown=\"0\"",
            "msg",
        ]),
        "",
    );
    assert_eq!(
        err,
        "<13>1 2023-11-14T22:13:20.012345+00:00 - tg - - [timeQuality tzKnown=\"0\"] msg\n"
    );
    // the RFC 5424 field limits
    let long_tag = "a".repeat(49);
    let (rc, _, err) = run(
        &sb,
        &["--no-act", "-s", "--rfc5424", "-t", long_tag.as_str(), "m"],
        "",
    );
    assert_eq!(rc, 1);
    assert_eq!(err, format!("logger: tag '{long_tag}' is too long\n"));
    let ok_tag = "a".repeat(48);
    let (rc, _, _) = run(
        &sb,
        &["--no-act", "-s", "--rfc5424", "-t", ok_tag.as_str(), "m"],
        "",
    );
    assert_eq!(rc, 0);
}

#[test]
fn rfc3164_and_octet_count() {
    let sb = fixture("logger-3164");
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "--rfc3164", "-i", "msg"],
        "",
    );
    assert_eq!(err, format!("<13>{TS} myhost tg[4242]: msg\n"));
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "--octet-count", "msg"],
        "",
    );
    assert_eq!(err, format!("27 <13>{TS} tg: msg\n"));
    // abbreviation of the canonical name; the old invented spelling is gone
    let (rc, _, _) = run(&sb, &["--no-act", "-s", "-t", "tg", "--octet", "msg"], "");
    assert_eq!(rc, 0);
    let (rc, _, err) = run(&sb, &["--octet-counting", "msg"], "");
    assert_eq!(rc, 1);
    assert_eq!(
        err,
        "logger: unrecognized option '--octet-counting'\nTry 'logger --help' for more information.\n"
    );
}

#[test]
fn option_values_are_validated_in_argv_order() {
    let sb = fixture("logger-validate");
    let cases: &[(&[&str], &str)] = &[
        (
            &["--msgid", "a b", "m"],
            "logger: --msgid cannot contain space\n",
        ),
        (
            &["--sd-id", "bad", "m"],
            "logger: invalid structured data ID: 'bad'\n",
        ),
        (
            &["--sd-id", "x@", "m"],
            "logger: invalid structured data ID: 'x@'\n",
        ),
        (
            &["--sd-id", "a@1.", "m"],
            "logger: invalid structured data ID: 'a@1.'\n",
        ),
        (
            &["--sd-id", "a@b", "m"],
            "logger: invalid structured data ID: 'a@b'\n",
        ),
        (
            &["--sd-id", "a b@1", "m"],
            "logger: invalid structured data ID: 'a b@1'\n",
        ),
        (
            &["--sd-id", "meta", "--sd-id", "meta", "m"],
            "logger: structured data ID 'meta' is not unique\n",
        ),
        (
            &["--sd-param", "a=\"b\"", "m"],
            "logger: --sd-id was not specified for --sd-param a=\"b\"\n",
        ),
        (
            &["--sd-id", "x@1", "--sd-param", "a=b", "m"],
            "logger: invalid structured data parameter: 'a=b'\n",
        ),
        (
            &["--sd-id", "x@1", "--sd-param", "a=\"b]\"", "m"],
            "logger: invalid structured data parameter: 'a=\"b]\"'\n",
        ),
        (
            &["--sd-id", "x@1", "--sd-param", "a=\"b\\x\"", "m"],
            "logger: invalid structured data parameter: 'a=\"b\\x\"'\n",
        ),
        (
            &["-S", "abc", "m"],
            "logger: failed to parse message size: 'abc': Invalid argument\n",
        ),
        (
            &["-S", "-1", "m"],
            "logger: failed to parse message size: '-1': Invalid argument\n",
        ),
        // first bad option in argv order wins
        (
            &["-p", "bogus", "--msgid", "a b"],
            "logger: unknown priority name: bogus\n",
        ),
    ];
    for (args, want) in cases {
        let (rc, _, err) = run(&sb, args, "");
        assert_eq!(rc, 1, "{args:?}");
        assert_eq!(&err, want, "{args:?}");
    }
    assert!(valid_sd_param("a=\"b\\]\""));
    assert!(valid_sd_param("a=\"b\\\"c\""));
    assert!(valid_sd_id("a@1.2"));
    assert!(valid_sd_id("origin"));
    assert_eq!(parse_size("1K"), Ok(1024));
    assert_eq!(parse_size("1KiB"), Ok(1024));
    assert_eq!(parse_size("1KB"), Ok(1000));
    assert_eq!(parse_size("0x10"), Ok(16));
    assert_eq!(parse_size("010"), Ok(8));
    assert_eq!(parse_size("1.5K"), Ok(1536));
    assert_eq!(parse_size("1.5"), Err(NumErr::Invalid));
    assert_eq!(parse_size("1X"), Err(NumErr::Invalid));
}

#[test]
fn command_line_words_split_at_the_size_limit() {
    let sb = fixture("logger-split");
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "-S", "5", "ab", "cd", "ef"],
        "",
    );
    assert_eq!(err, format!("<13>{TS} tg: ab cd\n<13>{TS} tg: ef\n"));
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "-S", "6", "abcdefghij", "k"],
        "",
    );
    assert_eq!(err, format!("<13>{TS} tg: abcdef\n<13>{TS} tg: k\n"));
    // -S 0 truncates every word to an empty message
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "-S", "0", "hello", "world"],
        "",
    );
    assert_eq!(err, format!("<13>{TS} tg: \n<13>{TS} tg: \n"));
    // an empty first word contributes nothing
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", ""], "");
    assert_eq!(err, "");
}

#[test]
fn stdin_is_logged_line_by_line() {
    let sb = fixture("logger-stdin");
    let args = ["--no-act", "-s", "-t", "tg"];
    let (_, _, err) = run(&sb, &args, "a\n\nb");
    assert_eq!(
        err,
        format!("<13>{TS} tg: a\n<13>{TS} tg: \n<13>{TS} tg: b\n")
    );
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-e"], "a\n\nb\n");
    assert_eq!(err, format!("<13>{TS} tg: a\n<13>{TS} tg: b\n"));
    let (_, _, err) = run(&sb, &args, "a\r\nb\r\n");
    assert_eq!(err, format!("<13>{TS} tg: a\n<13>{TS} tg: b\n"));
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "-S", "4"],
        "abcdefghij\nxy\n",
    );
    assert_eq!(
        err,
        format!("<13>{TS} tg: abcd\n<13>{TS} tg: efgh\n<13>{TS} tg: ij\n<13>{TS} tg: xy\n")
    );
    let (_, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-S", "0"], "abc\nd\n");
    assert_eq!(err, format!("<13>{TS} tg: \n<13>{TS} tg: \n"));
}

#[test]
fn flushes_each_frame_before_reading_the_next_line() {
    use std::cell::Cell;

    struct Lines<'a>(&'a Cell<usize>, usize);
    impl std::io::Read for Lines<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            assert_eq!(self.0.get(), self.1, "previous frame still buffered");
            if self.1 == 2 {
                return Ok(0);
            }
            self.1 += 1;
            buf[..2].copy_from_slice(b"x\n");
            Ok(2)
        }
    }
    struct Frames<'a>(&'a Cell<usize>, Vec<u8>);
    impl Write for Frames<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.1.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            assert!(self.1.ends_with(b" tg: x\n"));
            self.1.clear();
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }
    let sb = fixture("logger-flush");
    let count = Cell::new(0);
    let mut input = Lines(&count, 0);
    let mut frames = Frames(&count, Vec::new());
    let mut out = std::io::sink();
    let mut io = Io::new(&mut input, &mut out, &mut frames);
    let args = os(&["--no-act", "-s", "-t", "tg"]);
    assert_eq!(logger_cmd(&args, &mut io, &sb.ctx()).unwrap(), 0);
    assert_eq!(count.get(), 2);
}

#[test]
fn invalid_prefix_is_split_without_losing_bytes() {
    let sb = fixture("logger-short-prefix");
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "--prio-prefix", "-S", "2"],
        "<192>abc\n",
    );
    assert_eq!(
        err,
        format!("<13>{TS} tg: <1\n<13>{TS} tg: 92\n<13>{TS} tg: >a\n<13>{TS} tg: bc\n")
    );
}

#[test]
fn invalid_prefix_respects_zero_limit() {
    let sb = fixture("logger-zero-prefix");
    let (_, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "--prio-prefix", "-S", "0"],
        "<bad>test\n<3>next\n",
    );
    assert_eq!(err, format!("<13>{TS} tg: \n<11>{TS} tg: \n"));
}

#[test]
fn prio_prefix_rules() {
    let sb = fixture("logger-prio");
    let input = "<3>kern-err-default\n<11>user-err\n<192>too-big\n<abc>x\n<5\n<>empty\nplain\n\n<1234>long\n<0>zero\n<191>max\n<00013>lead\n";
    let (_, _, err) = run(
        &sb,
        &[
            "--no-act",
            "-s",
            "-t",
            "tg",
            "-p",
            "local3.info",
            "--prio-prefix",
        ],
        input,
    );
    let want: Vec<String> = [
        (155, "kern-err-default"),
        (11, "user-err"),
        (158, "<192>too-big"),
        (158, "<abc>x"),
        (158, "<5"),
        (152, "empty"),
        (152, "plain"),
        (152, ""),
        (158, "<1234>long"),
        (152, "zero"),
        (191, "max"),
        (13, "lead"),
    ]
    .iter()
    .map(|(p, m)| format!("<{p}>{TS} tg: {m}\n"))
    .collect();
    assert_eq!(err, want.concat());
}

#[test]
fn file_input_and_message_exclusivity() {
    let sb = fixture("logger-file");
    std::fs::write(sb.path("m.txt"), "alpha\nbeta\n").unwrap();
    let (rc, _, err) = run(&sb, &["--no-act", "-s", "-t", "tg", "-f", "m.txt"], "");
    assert_eq!(rc, 0);
    assert_eq!(err, format!("<13>{TS} tg: alpha\n<13>{TS} tg: beta\n"));
    let (rc, _, err) = run(
        &sb,
        &["--no-act", "-s", "-t", "tg", "-f", "m.txt", "extra"],
        "",
    );
    assert_eq!(rc, 0);
    assert_eq!(
        err,
        format!(
            "logger: --file <file> and <message> are mutually exclusive, message is ignored\n<13>{TS} tg: extra\n"
        )
    );
    let (rc, _, err) = run(&sb, &["-f", "nope.txt", "-p", "bogus"], "");
    assert_eq!(rc, 1);
    assert_eq!(err, "logger: file nope.txt: No such file or directory\n");
}

#[test]
fn help_and_version_including_clusters() {
    let sb = fixture("logger-help");
    for args in [&["-h"][..], &["-sh"], &["--help"], &["--hel"]] {
        let (rc, out, err) = run(&sb, args, "");
        assert_eq!(rc, 0, "{args:?}");
        assert_eq!(out, LOGGER_HELP, "{args:?}");
        assert_eq!(err, "");
    }
    let (rc, out, _) = run(&sb, &["-V"], "");
    assert_eq!(rc, 0);
    assert_eq!(out, "logger from util-linux 2.39.3\n");
    // getopt order: an earlier bad option wins over a later -h
    let (rc, out, err) = run(&sb, &["-x", "-h"], "");
    assert_eq!(rc, 1);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "logger: invalid option -- 'x'\nTry 'logger --help' for more information.\n"
    );
    let (rc, _, err) = run(&sb, &["--rfc", "m"], "");
    assert_eq!(rc, 1);
    assert!(
        err.starts_with(
            "logger: option '--rfc' is ambiguous; possibilities: '--rfc3164' '--rfc5424'\n"
        ),
        "{err}"
    );
    let (rc, _, _) = run(&sb, &["--journald"], "");
    assert_eq!(rc, 1);
    let (rc, _, err) = run(&sb, &["-u", "/dev/log", "m"], "");
    assert_eq!(rc, 1);
    assert_eq!(err, "logger: unix sockets are not supported on Windows\n");
}

#[test]
fn remote_udp_and_tcp_framing() {
    let sb = fixture("logger-remote");
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    udp.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let port = udp.local_addr().unwrap().port().to_string();
    let (rc, _, err) = run(
        &sb,
        &[
            "-n",
            "127.0.0.1",
            "-P",
            port.as_str(),
            "-t",
            "tg",
            "--rfc5424=notime",
            "--octet-count",
            "msg",
        ],
        "",
    );
    assert_eq!(rc, 0, "{err}");
    let mut buf = [0u8; 512];
    let n = udp.recv(&mut buf).unwrap();
    let body = "<13>1 - myhost.example.com tg - - - msg";
    assert_eq!(
        String::from_utf8_lossy(&buf[..n]),
        format!("{} {body}", body.len())
    );

    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp.local_addr().unwrap().port().to_string();
    let (rc, _, err) = run(
        &sb,
        &[
            "-T",
            "-n",
            "127.0.0.1",
            "-P",
            port.as_str(),
            "-t",
            "tg",
            "--rfc5424=notime",
            "-s",
            "msg",
        ],
        "",
    );
    assert_eq!(rc, 0);
    assert_eq!(err, "<13>1 - myhost.example.com tg - - - msg\n");
    let (mut conn, _) = tcp.accept().unwrap();
    let mut got = Vec::new();
    conn.read_to_end(&mut got).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&got),
        "<13>1 - myhost.example.com tg - - - msg\n"
    );

    let (rc, _, err) = run(&sb, &["-n", "127.0.0.1", "-P", "bogusport", "m"], "");
    assert_eq!(rc, 1);
    assert_eq!(
        err,
        "logger: failed to resolve name 127.0.0.1 port bogusport: Servname not supported for ai_socktype\n"
    );
}
