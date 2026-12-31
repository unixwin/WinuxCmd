use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    let mut io = MemIo::new("");
    let rc = file_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
    (rc, io.out(), io.err())
}

#[test]
fn special_stdin_aliases_read_the_command_stream() {
    let sc = ScratchCtx::new("file-special-stdin");
    for name in ["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"] {
        let args = ["-bsL", "--mime-type", name].map(OsString::from);
        let mut io = MemIo::new("%PDF-1.4\n");
        assert_eq!(file_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(io.out(), "application/pdf\n", "{name}");
        assert_eq!(io.err(), "");
    }
}

#[cfg(windows)]
#[test]
fn special_null_device_is_read_as_an_empty_stream() {
    let sc = ScratchCtx::new("file-null");
    assert_eq!(run(&sc, &["-bs", "NUL"]).1, "empty\n");
}

#[test]
fn inspection_controls_and_limits() {
    let sc = ScratchCtx::new("file-limits");
    fs::write(sc.path("pdf"), b"%PDF-1.4\n").unwrap();
    assert_eq!(
        run(&sc, &["-bpSr", "-P", "bytes=3", "pdf"]).1,
        "ASCII text, with no line terminators\n"
    );
    assert_eq!(run(&sc, &["-P", "unknown=1", "pdf"]).0, 1);
    assert!(run(&sc, &["-v"])
        .1
        .starts_with("file-5.45\nmagic file from "));
}

#[cfg(feature = "host-zlib")]
#[test]
fn host_database_reports_webassembly_and_multiple_matches() {
    let sc = ScratchCtx::new("file-embedded");
    fs::write(sc.path("module"), b"\0asm\x01\0\0\0").unwrap();
    // Upstream libmagic 5.48 regression: Magdir/webassembly 1.5
    // (2025-06-08) moved three continuation lines ahead of the
    // `!:mime application/wasm` annotation, so the MIME type no
    // longer attaches to the top-level match and upstream file
    // 5.48 itself reports application/octet-stream here (5.45
    // reports application/wasm). Flip back when upstream fixes
    // the entry ordering.
    assert_eq!(
        run(&sc, &["--mime-type", "-b", "-P", "regex=4096", "module"]).1,
        "application/octet-stream\n"
    );
    fs::write(sc.path("doc"), b"%PDF-1.4\n").unwrap();
    assert!(run(&sc, &["-bkr", "doc"]).1.contains("\n- PDF document"));
}

/// The JSON test recognizes the buffer, as one document or as
/// newline-delimited JSON.
fn says_json(data: &[u8]) -> bool {
    json_documents(data) != Json::None
}

#[test]
fn stdin_uses_the_selected_separator_and_terminator() {
    let sc = ScratchCtx::new("file-stdin");
    fs::write(sc.path("a"), b"plain\n").unwrap();
    let args = ["--mime-type", "-F", "|", "a", "-"].map(OsString::from);
    let mut io = MemIo::new("%PDF-1.4\n");
    assert_eq!(file_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
    assert_eq!(
        io.out(),
        "a|          text/plain\n/dev/stdin| application/pdf\n"
    );
    let args = ["-0", "-0", "--mime-type", "-"].map(OsString::from);
    let mut io = MemIo::new("hello\n");
    assert_eq!(file_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
    assert_eq!(io.out(), "/dev/stdin\0text/plain\0");
}

#[test]
fn classifies_magic_text_json_and_missing() {
    let sc = ScratchCtx::new("file-basic");
    fs::write(sc.path("doc.txt"), b"%PDF-1.7\n").unwrap();
    fs::write(sc.path("hello.jpg"), b"hello world\n").unwrap();
    fs::write(sc.path("data.json"), br#"{"a": 1}"#).unwrap();

    let (rc, out, err) = run(&sc, &["-b", "doc.txt", "hello.jpg", "data.json"]);
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(
        out,
        "PDF document, version 1.7\nASCII text\nJSON text data\n"
    );

    let (rc_m, out_m, _) = run(&sc, &["-b", "-i", "doc.txt"]);
    assert_eq!(rc_m, 0);
    assert_eq!(
        out_m,
        if cfg!(feature = "host-zlib") {
            "application/pdf; charset=us-ascii\n"
        } else {
            "application/pdf; charset=binary\n"
        }
    );

    let (rc_miss, out_miss, _) = run(&sc, &["missing_file_xyz"]);
    assert_eq!(rc_miss, 0);
    assert!(out_miss.contains("cannot open `missing_file_xyz'"));
}

#[test]
fn excludes_and_unknown_test_error() {
    let sc = ScratchCtx::new("file-excl");
    fs::write(sc.path("script.sh"), b"#!/bin/sh\necho hi\n").unwrap();

    let (rc, out, _) = run(&sc, &["-b", "-e", "ascmagic", "script.sh"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "ASCII text\n");

    let (rc_enc, out_enc, _) = run(&sc, &["-b", "-e", "encoding", "script.sh"]);
    assert_eq!(rc_enc, 0);
    assert_eq!(out_enc, "POSIX shell script executable (binary data)\n");

    let (rc_bad, _, err_bad) = run(&sc, &["-e", "bogus_test", "script.sh"]);
    assert_eq!(rc_bad, 1);
    assert!(err_bad.contains("'bogus_test' is not a valid test"));
}

/// Bytes that the file 5.45 oracle (WSL Ubuntu, Debian 1:5.45-3build1)
/// reports as `JSON text data`.
const ORACLE_JSON: &[&[u8]] = &[
    b"{\"a\": 1}\n",
    b"{\"a\":1}",
    b"[1, 2]\n",
    b"[1]",
    b"[01]\n",
    b"[1,]\n",
    b"{\"a\":1,}\n",
    b"[1.]\n",
    b"[.5]\n",
    b"{}\n",
    b"[]\n",
    b"{\"a\": [1, {\"b\": null}], \"c\": true}\n",
    b"[\"a\\\"b\", \"\\u0041\", \"\\n\"]\n",
    b"[-0]\n",
    b"[1e5, 1E+5, 1e-5]\n",
    b"[1e999]\n",
    b"  {\"a\":1}  \n",
    b"\t[1]\n",
    b"{\"a\":1,\"a\":2}\n",
    b"[\"a\x01b\"]\n",
    b"[\"a\nb\"]\n",
    b"{\t\"a\": 1}\n",
    b"{\"a\":1}\n\n\n",
    b"{\"a\":1}\r\n",
    b"[   ]\n",
    b"[1,[2,]]\n",
    b"{\"a\" :1}\n",
    b"{\"\": 1}\n",
    b"{\n  \"a\": [1,\n    2]\n}\n",
];

/// Bytes starting with `{` or `[` that the same oracle reports as text.
const ORACLE_NOT_JSON: &[&[u8]] = &[
    // the two shapes of the captain rework on #2102
    b"[section]\n",
    b"[section]",
    b"[1\n",
    b"[-]\n",
    b"[1e]\n",
    b"{\"a\" 1}\n",
    b"['a']\n",
    b"[\"\\q\"]\n",
    b"{\"a\":1} x\n",
    b"\"abc\"\n",
    b"123\n",
    b"true\n",
    b"null\n",
    b"[12abc]\n",
    b"{\"a\":}\n",
    b"{\"a\":1 \"b\":2}\n",
    b"[1 2]\n",
    b"{a:1}\n",
    b"[,1]\n",
    b"[1,,2]\n",
    b"[\"]\n",
    b"{\n",
    b"[\n",
    b"}\n",
    b"{\"a\": 1\n",
    b"[1, 2\n",
    b"[\"\\u00\"]\n",
    b"[\"\\uZZZZ\"]\n",
    b"[truex]\n",
    b"[nulll]\n",
    b"[True]\n",
    b"[NaN]\n",
    b"[Infinity]\n",
    b"[0x10]\n",
    b"[+1]\n",
    b"[1..2]\n",
    b"[1e+]\n",
    b"{1: 2}\n",
    b"{,}\n",
    b"[:1]\n",
    b"{\"a\":1,,}\n",
    b"[\"\\u{41}\"]\n",
    b"[.]\n",
    b"[-.]\n",
    b"[--1]\n",
    b"[1]\nx\n",
    b"[\x0b1\x0b]\n",
];

#[test]
fn json_verdict_matches_file_5_45() {
    let shown = |data: &[u8]| String::from_utf8_lossy(data).into_owned();
    let mut wrong = Vec::new();
    for data in ORACLE_JSON {
        if !says_json(data) {
            wrong.push(format!(
                "oracle says JSON, port says text: {:?}",
                shown(data)
            ));
        }
    }
    for data in ORACLE_NOT_JSON {
        if says_json(data) {
            wrong.push(format!(
                "oracle says text, port says JSON: {:?}",
                shown(data)
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} verdict(s) differ from the oracle:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// `["a\0b"]` is `data` for the oracle: a NUL byte keeps the buffer
/// away from the JSON test even when the syntax parses.
#[test]
fn json_needs_a_buffer_without_nul() {
    assert!(says_json(b"[\"ab\"]\n"));
    assert!(!says_json(b"[\"a\x00b\"]\n"));
    assert!(!says_json(b"{\"a\":1}\x00"));
}

#[test]
fn malformed_list_entry_does_not_open_a_lossy_alias_or_stop_the_list() {
    let sc = ScratchCtx::new("file-list");
    fs::write(sc.path("a"), b"abc\n").unwrap();
    fs::write(sc.path("�"), b"abc\n").unwrap();
    fs::write(sc.path("list"), b"a\r\n\xff\na\n").unwrap();
    let (rc, out, err) = run(&sc, &["-b", "-f", "list"]);
    assert_eq!(rc, 0);
    assert!(err.is_empty());
    assert_eq!(
        out,
        "ASCII text\ncannot open `�' (Invalid argument)\nASCII text\n"
    );
}

#[test]
fn ndjson_suffix_and_raw_encoding_fallback() {
    assert!(matches!(json_documents(b"[][]\0"), Json::Multiple));
    assert_eq!(json_charset(b"[\"\xc2\x80\xe9\"]", false), "unknown-8bit");
    assert_eq!(json_charset(b"[\"\xc2\x80\"]", false), "utf-8");
}

#[test]
fn newline_delimited_json_matches_file_5_45() {
    let shown = |data: &[u8]| String::from_utf8_lossy(data).into_owned();
    let multi: &[&[u8]] = &[
        b"[1]\n[2]\n",
        b"[1] [2]\n",
        b"[1][2]\n",
        b"[1][2][3]",
        b"{\"a\":1}\n{\"b\":2}\n",
        b"[1]\n\n[2]\n\n",
        b"[1]\t\t[2]",
        b"[1]\r[2]\n",
        b"[1]\n[2]\r\n",
        // nothing after two good documents is looked at
        b"[1]\n[2]xyz",
        b"[1]\n[2]\n[,]\n",
        b"[1]\n[2]\n[3\n",
        b"[1]\n[2]\n{\"a\":1}\n",
        b"[1]\n[2]\n[3]\n[4]\n[5]\n[,]\n",
        b"[1]\n[2]\n[3]\n[4]]\n",
        b"[[]]\n[1]\n",
        b"{\"a\":[1]}\n{\"b\":{\"c\":2}}\n",
    ];
    for data in multi {
        assert_eq!(
            json_documents(data),
            Json::Multiple,
            "oracle says NDJSON: {:?}",
            shown(data)
        );
    }
    // A second document that fails, or opens with the other bracket,
    // makes the whole buffer text.
    let none: &[&[u8]] = &[
        b"[1]\n[3\n",
        b"[1]\n[,]\n",
        b"[1]\n[,]\n[2]\n",
        b"[1]\n{\"b\":2}\n",
        b"{\"a\":1}\n[1]\n",
        b"[1]\nx\n",
        b"[\"a\x00b\"]\n{}\n",
    ];
    for data in none {
        assert_eq!(
            json_documents(data),
            Json::None,
            "oracle says text: {:?}",
            shown(data)
        );
    }
    let deep_second = format!("[1]\n{}1{}\n", "[".repeat(251), "]".repeat(251));
    assert_eq!(json_documents(deep_second.as_bytes()), Json::None);
}

#[test]
fn newline_delimited_json_faces() {
    let sc = ScratchCtx::new("file-ndjson");
    fs::write(sc.path("two.jsonl"), b"[1]\n[2]\n").unwrap();

    let (rc, out, err) = run(&sc, &["-b", "two.jsonl"]);
    assert_eq!(
        (rc, out.as_str()),
        (0, "New Line Delimited JSON text data\n"),
        "err={err}"
    );
    let (_, out_i, _) = run(&sc, &["-b", "-i", "two.jsonl"]);
    assert_eq!(out_i, "application/x-ndjson; charset=us-ascii\n");
    let (_, out_e, _) = run(&sc, &["-b", "--mime-encoding", "two.jsonl"]);
    assert_eq!(out_e, "us-ascii\n");
}

/// Charset the oracle attaches to a JSON verdict, read off
/// `--mime-encoding`: the outcome of its encoding test.
#[test]
fn json_charset_follows_the_encoding_test() {
    let sc = ScratchCtx::new("file-json-charset");
    let cases: &[(&str, &[u8], &str)] = &[
        ("ascii.json", b"{\"a\": \"b\"}\n", "us-ascii"),
        ("utf8.json", b"{\"a\": \"\xc3\xa9\"}\n", "utf-8"),
        ("utf8key.json", b"{\"k\xc3\xa9\":1}\n", "utf-8"),
        ("c1code.json", b"[\"\xc2\x80\"]\n", "utf-8"),
        ("maxvalid.json", b"[\"\xf4\x8f\xbf\xbf\"]\n", "utf-8"),
        ("latin1.json", b"{\"a\": \"\xe9\"}\n", "iso-8859-1"),
        ("latin1key.json", b"{\"\xe9\":1}\n", "iso-8859-1"),
        ("latin1hi.json", b"[\"\xff\xfe\"]\n", "iso-8859-1"),
        ("latin1a1.json", b"[\"\xa1\"]\n", "iso-8859-1"),
        ("truncated.json", b"[\"\xc3\"]\n", "iso-8859-1"),
        ("fe.json", b"[\"\xfe\"]\n", "iso-8859-1"),
        ("c1raw.json", b"[\"\x80\"]\n", "unknown-8bit"),
        ("c1raw9f.json", b"[\"\x9f\"]\n", "unknown-8bit"),
        ("c1mix.json", b"[\"\x80\xc3\xa9\"]\n", "unknown-8bit"),
        ("overlong2.json", b"[\"\xc0\x80\"]\n", "unknown-8bit"),
        ("overlong3.json", b"[\"\xe0\x80\x80\"]\n", "unknown-8bit"),
        ("surrogate.json", b"[\"\xed\xa0\x80\"]\n", "unknown-8bit"),
        (
            "above10ffff.json",
            b"[\"\xf4\x90\x80\x80\"]\n",
            "unknown-8bit",
        ),
        ("ctrl1.json", b"{\"a\": \"\x01\"}\n", "binary"),
        ("del.json", b"{\"a\": \"\x7f\"}\n", "binary"),
        ("bel.json", b"[\"a\x07b\"]\n", "us-ascii"),
        ("backspace.json", b"[\"a\x08b\"]\n", "us-ascii"),
        ("vtab.json", b"[\"a\x0bb\"]\n", "us-ascii"),
        ("esc.json", b"{\"a\": \"\x1b\"}\n", "us-ascii"),
        ("two.jsonl", b"[1]\n[2]\n", "us-ascii"),
        (
            "two8.jsonl",
            b"{\"a\":\"\xc3\xa9\"}\n{\"b\":\"\xc3\xa8\"}\n",
            "utf-8",
        ),
        ("twoctrl.jsonl", b"{\"a\":\"\x01\"}\n{}\n", "binary"),
    ];
    for (name, bytes, charset) in cases {
        fs::write(sc.path(name), bytes).unwrap();
        let (rc, out, err) = run(&sc, &["-b", "--mime-encoding", name]);
        assert_eq!(rc, 0, "{name}: err={err}");
        assert_eq!(out, format!("{charset}\n"), "{name}");
    }

    let (rc, out, err) = run(
        &sc,
        &[
            "-b",
            "-i",
            "ascii.json",
            "utf8.json",
            "latin1.json",
            "c1raw.json",
            "ctrl1.json",
        ],
    );
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(
        out,
        "application/json; charset=us-ascii\n\
         application/json; charset=utf-8\n\
         application/json; charset=iso-8859-1\n\
         application/json; charset=unknown-8bit\n\
         application/json; charset=binary\n"
    );
    let (_, out, _) = run(
        &sc,
        &["-b", "-i", "two.jsonl", "two8.jsonl", "twoctrl.jsonl"],
    );
    assert_eq!(
        out,
        "application/x-ndjson; charset=us-ascii\n\
         application/x-ndjson; charset=utf-8\n\
         application/x-ndjson; charset=binary\n"
    );

    // Excluding the encoding test drops every JSON charset to binary.
    for (name, _, _) in cases {
        let (rc, out, err) = run(&sc, &["-b", "-i", "-e", "encoding", name]);
        assert_eq!(rc, 0, "{name}: err={err}");
        assert!(out.ends_with("; charset=binary\n"), "{name}: {out}");
    }
}

#[test]
fn line_terminator_suffix_matches_file_5_45() {
    let cases: &[(&[u8], &str)] = &[
        // no terminator at all
        (b"hello world", ", with no line terminators"),
        (b"hello world\r", ", with no line terminators"),
        (b"   ", ", with no line terminators"),
        (b"ab", ", with no line terminators"),
        // LF only is the silent default
        (b"hello world\n", ""),
        (b"line one\nline two", ""),
        (b"\n\n", ""),
        (b"a\nb\r", ""),
        (b"ab\x0bcd\n", ""),
        // CRLF
        (b"hello world\r\n", ", with CRLF line terminators"),
        (b"\r\n", ", with CRLF line terminators"),
        (b"ab\r\nc\r", ", with CRLF line terminators"),
        (b"a\r\nb\r\n", ", with CRLF line terminators"),
        // CR: only a CR that another byte follows
        (b"hello\rworld\r", ", with CR line terminators"),
        (b"ab\rcd", ", with CR line terminators"),
        (b"ab\rcd\r\r", ", with CR line terminators"),
        (b"\r\r", ", with CR line terminators"),
        (b"abc\r ", ", with CR line terminators"),
        // two kinds
        (b"ab\rc\r\n", ", with CRLF, CR line terminators"),
        (b"\r\r\n", ", with CRLF, CR line terminators"),
        (b"a\r\nb\n", ", with CRLF, LF line terminators"),
        (b"a\nb\r\n", ", with CRLF, LF line terminators"),
        (b"abc\r\n\n", ", with CRLF, LF line terminators"),
        (b"a\n\r\nb\n", ", with CRLF, LF line terminators"),
        (b"a\nb\rc\n", ", with CR, LF line terminators"),
        (b"ab\r cd\n", ", with CR, LF line terminators"),
        (b"a\n\nb\rc\n", ", with CR, LF line terminators"),
        // three kinds
        (b"a\r\nb\nc\rd\n", ", with CRLF, CR, LF line terminators"),
        (b"a\rb\r\nc\n", ", with CRLF, CR, LF line terminators"),
    ];
    for (data, suffix) in cases {
        assert_eq!(
            line_terminator_suffix(data),
            *suffix,
            "{:?}",
            String::from_utf8_lossy(data)
        );
    }
}

/// Terminator suffixes on the command face, for each text encoding the
/// port reports, plus the oracle's verdict for a one-byte file.
#[test]
fn text_terminators_and_tiny_files_match_file_5_45() {
    let sc = ScratchCtx::new("file-terminators");
    fs::write(sc.path("nonl.txt"), b"hello world").unwrap();
    fs::write(sc.path("crlf.txt"), b"hello world\r\n").unwrap();
    fs::write(sc.path("cr.txt"), b"hello\rworld\r").unwrap();
    fs::write(sc.path("three.txt"), b"a\r\nb\nc\rd\n").unwrap();
    fs::write(sc.path("lf.txt"), b"hello world\n").unwrap();
    fs::write(sc.path("utf8nonl.txt"), b"caf\xc3\xa9").unwrap();
    fs::write(sc.path("utf8crlf.txt"), b"caf\xc3\xa9\r\n").unwrap();
    fs::write(sc.path("latin1nonl.txt"), b"caf\xe9").unwrap();
    fs::write(sc.path("one.txt"), b"a").unwrap();
    fs::write(sc.path("onenl.txt"), b"\n").unwrap();
    fs::write(sc.path("twobytes.txt"), b"ab").unwrap();

    let (rc, out, err) = run(
        &sc,
        &[
            "-b",
            "nonl.txt",
            "crlf.txt",
            "cr.txt",
            "three.txt",
            "lf.txt",
            "utf8nonl.txt",
            "utf8crlf.txt",
            "latin1nonl.txt",
            "one.txt",
            "onenl.txt",
            "twobytes.txt",
        ],
    );
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(
        out,
        "ASCII text, with no line terminators\n\
         ASCII text, with CRLF line terminators\n\
         ASCII text, with CR line terminators\n\
         ASCII text, with CRLF, CR, LF line terminators\n\
         ASCII text\n\
         Unicode text, UTF-8 text, with no line terminators\n\
         Unicode text, UTF-8 text, with CRLF line terminators\n\
         ISO-8859 text, with no line terminators\n\
         very short file (no magic)\n\
         very short file (no magic)\n\
         ASCII text, with no line terminators\n"
    );

    let (rc, out, _) = run(&sc, &["-b", "-i", "nonl.txt", "one.txt"]);
    assert_eq!(rc, 0);
    assert_eq!(
        out,
        "text/plain; charset=us-ascii\napplication/octet-stream; charset=binary\n"
    );
    let (rc, out, _) = run(&sc, &["-b", "--mime-encoding", "nonl.txt", "one.txt"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "us-ascii\nbinary\n");
}

/// Script languages get the terminator suffix after `text executable`;
/// Perl's label is printed verbatim; `-e encoding` leaves no suffix.
#[test]
fn script_terminators_match_file_5_45() {
    let sc = ScratchCtx::new("file-script-terminators");
    let cases: &[(&str, &[u8], &str)] = &[
        (
            "s.lf",
            b"#!/bin/sh\necho hi\n",
            "POSIX shell script, ASCII text executable",
        ),
        (
            "s.crlf",
            b"#!/bin/sh\r\necho hi\r\n",
            "POSIX shell script, ASCII text executable, with CRLF line terminators",
        ),
        (
            "s.creof",
            b"#!/bin/sh\necho hi\r",
            "POSIX shell script, ASCII text executable",
        ),
        (
            "s.mixed",
            b"#!/bin/sh\r\necho hi\n",
            "POSIX shell script, ASCII text executable, with CRLF, LF line terminators",
        ),
        (
            "b.crlf",
            b"#!/bin/bash\necho hi\r\n",
            "Bourne-Again shell script, ASCII text executable, with CRLF, LF line terminators",
        ),
        (
            "p.crlf",
            b"#!/usr/bin/env python3\nprint(1)\r\n",
            "Python script, ASCII text executable, with CRLF, LF line terminators",
        ),
        (
            "r.crlf",
            b"#!/usr/bin/ruby\nputs 1\r\n",
            "Ruby script, ASCII text executable, with CRLF, LF line terminators",
        ),
        (
            "n.crlf",
            b"#!/usr/bin/env node\nconsole.log(1)\r\n",
            "Node.js script executable, ASCII text, with CRLF, LF line terminators",
        ),
        (
            "pl.crlf",
            b"#!/usr/bin/perl\nprint 1;\r\n",
            "Perl script text executable",
        ),
    ];
    for (name, bytes, expected) in cases {
        fs::write(sc.path(name), bytes).unwrap();
        let (rc, out, err) = run(&sc, &["-b", name]);
        assert_eq!(rc, 0, "{name}: err={err}");
        assert_eq!(out, format!("{expected}\n"), "{name}");
    }
    let (rc, out, _) = run(&sc, &["-b", "-e", "encoding", "s.crlf", "s.mixed"]);
    assert_eq!(rc, 0);
    assert_eq!(
        out,
        "POSIX shell script executable (binary data)\n\
         POSIX shell script executable (binary data)\n"
    );
}

/// The oracle prints Perl's label from its magic file as it stands:
/// `-e encoding` neither drops `text` nor appends `(binary data)`, for
/// every shebang form and whatever the terminators and the bytes are.
#[test]
fn perl_script_keeps_its_label_when_encoding_is_excluded() {
    let sc = ScratchCtx::new("file-perl-excl");
    let cases: &[(&str, &[u8])] = &[
        ("p.pl", b"#!/usr/bin/perl\nuse strict;\nprint 1;\n"),
        ("p.crlf", b"#!/usr/bin/perl\nprint 1;\r\n"),
        ("p.w", b"#!/usr/bin/perl -w\nprint 1;\n"),
        ("p.env", b"#!/usr/bin/env perl\nprint 1;\n"),
        ("p.utf8", b"#!/usr/bin/perl\nprint \"\xc3\xa9\n\";\n"),
    ];
    for (name, bytes) in cases {
        fs::write(sc.path(name), bytes).unwrap();
        let (rc, out, err) = run(&sc, &["-b", "-e", "encoding", name]);
        assert_eq!(rc, 0, "{name}: err={err}");
        assert_eq!(out, "Perl script text executable\n", "{name}");
    }
    let (rc, out, _) = run(&sc, &["-e", "encoding", "p.pl"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "p.pl: Perl script text executable\n");
    let (rc, out, _) = run(&sc, &["-b", "-i", "-e", "encoding", "p.pl"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "text/x-perl; charset=binary\n");
    let (rc, out, _) = run(&sc, &["-b", "--mime-encoding", "-e", "encoding", "p.pl"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "binary\n");

    // The label the oracle's own text test produces still takes the suffix.
    fs::write(sc.path("s.sh"), b"#!/bin/sh\necho hi\n").unwrap();
    let (rc, out, _) = run(&sc, &["-b", "-e", "encoding", "s.sh"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "POSIX shell script executable (binary data)\n");
}

/// The oracle counts the level when it parses a value and rejects a
/// value more than 250 containers deep; the root value is level 0, and
/// arrays and objects count alike. An empty container holds no value,
/// so the innermost empty container of a document may be the 251st.
#[test]
fn json_nesting_boundary_matches_file_5_45() {
    let arrays =
        |depth: usize| format!("{}1{}\n", "[".repeat(depth), "]".repeat(depth)).into_bytes();
    assert!(says_json(&arrays(250)));
    assert!(says_json(&[&b"[]"[..], &arrays(249)].concat()));
    assert!(!says_json(&[&b"[]"[..], &arrays(250)].concat()));
    assert!(!says_json(&arrays(251)));

    let objects =
        |depth: usize| format!("{}1{}\n", "{\"a\":".repeat(depth), "}".repeat(depth)).into_bytes();
    assert!(says_json(&objects(250)));
    assert!(!says_json(&objects(251)));

    // The innermost container is empty: it is a value at level 250, so
    // 251 containers parse and 252 do not.
    let empty_arrays =
        |depth: usize| format!("{}{}\n", "[".repeat(depth), "]".repeat(depth)).into_bytes();
    assert!(says_json(&empty_arrays(251)));
    assert!(!says_json(&empty_arrays(252)));
    assert!(!says_json(&empty_arrays(5000)));

    let empty_objects = |depth: usize| {
        format!(
            "{}{}{}\n",
            "{\"a\":".repeat(depth - 1),
            "{}",
            "}".repeat(depth - 1)
        )
        .into_bytes()
    };
    assert!(says_json(&empty_objects(251)));
    assert!(!says_json(&empty_objects(252)));

    let arrays_around_empty_object = |depth: usize| {
        format!(
            "{}{}{}\n",
            "[".repeat(depth - 1),
            "{}",
            "]".repeat(depth - 1)
        )
        .into_bytes()
    };
    assert!(says_json(&arrays_around_empty_object(251)));
    assert!(!says_json(&arrays_around_empty_object(252)));

    // Whitespace leaves the innermost container empty.
    let padded =
        |depth: usize| format!("{} {}{}\n", "[".repeat(depth), " ", "]".repeat(depth)).into_bytes();
    assert!(says_json(&padded(251)));
    assert!(!says_json(&padded(252)));

    // Two values inside count the same as one: they sit one level
    // deeper than their container.
    let pairs =
        |depth: usize| format!("{}1,2{}\n", "[".repeat(depth), "]".repeat(depth)).into_bytes();
    assert!(says_json(&pairs(250)));
    assert!(!says_json(&pairs(251)));

    let mixed = |arrays: usize| {
        format!("{}{{\"a\":1}}{}\n", "[".repeat(arrays), "]".repeat(arrays)).into_bytes()
    };
    assert!(says_json(&mixed(249)));
    assert!(!says_json(&mixed(250)));

    // Depth is open nesting, not sibling count.
    let siblings = format!(
        "{}{{\"a\":1}},{{\"b\":2}}{}\n",
        "[".repeat(250),
        "]".repeat(250)
    );
    assert!(!says_json(siblings.as_bytes()));

    // 125 arrays around 125 objects around an empty one: 251 containers.
    let deep_mixed = format!(
        "{}{}{}{}{}\n",
        "[".repeat(125),
        "{\"a\":".repeat(125),
        "{}",
        "}".repeat(125),
        "]".repeat(125)
    );
    assert!(says_json(deep_mixed.as_bytes()));

    // The MIME face follows the same verdict.
    let sc = ScratchCtx::new("file-json-nesting");
    fs::write(sc.path("deep.txt"), empty_arrays(251)).unwrap();
    let (rc, out, _) = run(&sc, &["-b", "-i", "deep.txt"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "application/json; charset=us-ascii\n");
    fs::write(sc.path("deep.txt"), empty_arrays(252)).unwrap();
    let (rc, out, _) = run(&sc, &["-b", "-i", "deep.txt"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "text/plain; charset=us-ascii\n");
}

/// The rework shapes through the command face.
#[test]
fn rework_shapes_are_plain_text() {
    let sc = ScratchCtx::new("file-json-rework");
    fs::write(sc.path("section.txt"), b"[section]\n").unwrap();
    fs::write(sc.path("one.txt"), b"[1\n").unwrap();
    fs::write(sc.path("obj.json"), b"{\"a\": 1}\n").unwrap();
    fs::write(sc.path("arr.json"), b"[1, 2]\n").unwrap();
    // Not `nul.json`: a stem of `nul` is the DOS device on Windows.
    fs::write(sc.path("withnul.json"), b"[\"a\x00b\"]\n").unwrap();

    let (rc, out, err) = run(
        &sc,
        &["-b", "section.txt", "one.txt", "obj.json", "arr.json"],
    );
    assert_eq!(rc, 0, "err={err}");
    assert_eq!(
        out,
        "ASCII text\nASCII text\nJSON text data\nJSON text data\n"
    );

    let (rc_i, out_i, _) = run(&sc, &["-b", "-i", "section.txt", "obj.json"]);
    assert_eq!(rc_i, 0);
    assert_eq!(
        out_i,
        "text/plain; charset=us-ascii\napplication/json; charset=us-ascii\n"
    );

    let (rc_nul, out_nul, _) = run(&sc, &["-b", "withnul.json"]);
    assert_eq!(rc_nul, 0);
    assert_eq!(out_nul, "data\n");
}
