// [GNU] `--help`/`--version` print the probed coreutils text and exit 0
// (strict gate rows b2a19/b2a23, s224a12/s224a19, s384a12/s384a19).
#[test]
fn gnu_help_version_surface() {
    for prog in ["b2sum", "sha224sum", "sha384sum"] {
        let (r, out, err) = run(prog, &["--help"], "");
        assert_eq!(r, 0, "{prog} --help");
        assert!(err.is_empty());
        assert!(
            out.starts_with(&format!("Usage: {prog} [OPTION]... [FILE]...\n")),
            "{prog} usage line"
        );
        assert!(out.contains("GNU coreutils online help:"));
        let (r, out, _) = run(prog, &["--version"], "");
        assert_eq!(r, 0, "{prog} --version");
        assert!(
            out.starts_with(&format!("{prog} (GNU coreutils) 9.4\n")),
            "{prog} version line"
        );
        assert!(out.ends_with("\n"));
        // GNU getopt order: the first flag seen wins.
        let (r, out, _) = run(prog, &["--version", "--help"], "");
        assert_eq!(r, 0);
        assert!(out.starts_with(&format!("{prog} (GNU coreutils) 9.4\n")));
    }
    // per-program authors lines
    let (_, out, _) = run("b2sum", &["--version"], "");
    assert!(out.ends_with("Written by P\u{e1}draig Brady and Samuel Neves.\n"));
    let (_, out, _) = run("sha224sum", &["--version"], "");
    assert!(out.ends_with("Written by Ulrich Drepper, Scott Miller, and David Madore.\n"));
    // b2sum help carries the -l block and RFC 7693; sha384 names FIPS-180-2
    let (_, out, _) = run("b2sum", &["--help"], "");
    assert!(out.contains("-l, --length=BITS"));
    assert!(out.contains("The sums are computed as described in RFC 7693."));
    assert!(out.ends_with("info '(coreutils) b2sum invocation'\n"));
    let (_, out, _) = run("sha384sum", &["--help"], "");
    assert!(!out.contains("-l, --length=BITS"));
    assert!(out.contains("The sums are computed as described in FIPS-180-2."));
    assert!(out.ends_with("info '(coreutils) sha2 utilities'\n"));
}

// ---- wave6 (#1488): md5sum / sha1sum / sha256sum / sha512sum ----
// All expected strings are WSL coreutils 9.4 probed values
// (probe 2026-11-12); digest inputs are fixed bytes so GNU and Rust
// hash identical data.

#[test]
fn wave6_default_format_values() {
    // stdin: `printf abc | <cmd>`
    let (r, out, _) = run("md5sum", &[], "abc");
    assert_eq!(r, 0);
    assert_eq!(out, "900150983cd24fb0d6963f7d28e17f72  -\n");
    let (r, out, _) = run("sha1sum", &[], "abc");
    assert_eq!(r, 0);
    assert_eq!(out, "a9993e364706816aba3e25717850c26c9cd0d89d  -\n");
    let (r, out, _) = run("sha256sum", &[], "abc");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  -\n"
    );
    let (r, out, _) = run("sha512sum", &[], "abc");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        concat!(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
            "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f  -\n"
        )
    );
    // empty input
    let (r, out, _) = run("md5sum", &[], "");
    assert_eq!(out, "d41d8cd98f00b204e9800998ecf8427e  -\n");
    let (r, out, _) = run("sha512sum", &[], "");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        concat!(
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce",
            "47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e  -\n"
        )
    );
}

#[test]
fn wave6_file_binary_tag_zero() {
    let sc = ScratchCtx::new("w6file");
    std::fs::write(sc.path("f"), b"abc").unwrap();
    // file operand prints the operand name
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = vec!["f".into()];
    let r = super::md5sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "900150983cd24fb0d6963f7d28e17f72  f\n");
    // binary marker ` *`
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = vec!["-b".into(), "f".into()];
    let r = super::md5sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "900150983cd24fb0d6963f7d28e17f72 *f\n");
    // text after binary: last wins (two spaces again)
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = vec!["-b".into(), "-t".into(), "f".into()];
    let r = super::md5sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "900150983cd24fb0d6963f7d28e17f72  f\n");
    // --tag form per algorithm (probed)
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = vec!["--tag".into(), "f".into()];
    let r = super::sha1sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(
        io.out(),
        "SHA1 (f) = a9993e364706816aba3e25717850c26c9cd0d89d\n"
    );
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = vec!["--tag".into(), "f".into()];
    let r = super::sha512sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    let s512 = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        .replace(char::is_whitespace, "");
    assert_eq!(io.out(), format!("SHA512 (f) = {s512}\n"));
    // -z terminator with the name NUL-terminated
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = vec!["-z".into(), "f".into()];
    let r = super::md5sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert_eq!(io.out(), "900150983cd24fb0d6963f7d28e17f72  f\0");
}

#[test]
fn wave6_missing_and_directory() {
    // missing file: GNU stderr reason, rc 1
    let (r, out, err) = run("md5sum", &["nosuchfile"], "");
    assert_eq!(r, 1);
    assert_eq!(out, "");
    assert!(err.contains("md5sum: nosuchfile:"), "got {err}");
    // directory operand: `Is a directory` (GNU hash-mode open recovery)
    let sc = ScratchCtx::new("w6dir");
    std::fs::create_dir(sc.path("d")).unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = vec!["d".into()];
    let r = super::sha1sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(io.err().contains("Is a directory"), "got {}", io.err());
}

#[test]
fn wave6_check_machinery() {
    // OK / quiet / FAILED
    let ok = "900150983cd24fb0d6963f7d28e17f72  f\n";
    let files2 = [("f", &b"abc"[..]), ("ck", ok.as_bytes())];
    let (r, out, _) = check_run("md5sum", &["-c", "ck"], "", &files2);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    // quiet suppresses OK lines
    let (r, out, _) = check_run("md5sum", &["-c", "--quiet", "ck"], "", &files2);
    assert_eq!(r, 0);
    assert_eq!(out, "");
    // mismatch: a valid sha1 line whose digest is sha1(abc) but the
    // file content differs -> `f: FAILED`, rc 1
    let bad = "a9993e364706816aba3e25717850c26c9cd0d89d  f\n";
    let files3 = [("f", &b"xyz"[..]), ("ck", bad.as_bytes())];
    let (r, out, _) = check_run("sha1sum", &["-c", "ck"], "", &files3);
    assert_eq!(r, 1);
    assert_eq!(out, "f: FAILED\n");
    // BSD-reversed single-space line parses (bsd_split latch)
    let rev = "900150983cd24fb0d6963f7d28e17f72 f\n";
    let files4 = [("f", &b"abc"[..]), ("ck", rev.as_bytes())];
    let (r, out, _) = check_run("md5sum", &["-c", "ck"], "", &files4);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
}

#[test]
fn wave6_check_sha256_tag_and_uppercase() {
    let tag = "SHA256 (f) = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n";
    let files = [("f", &b"abc"[..]), ("ck", tag.as_bytes())];
    let (r, out, _) = check_run("sha256sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    // uppercase hex accepted (hex_equal is case-insensitive)
    let upper = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  f\n";
    let files = [("f", &b"abc"[..]), ("ck", upper.as_bytes())];
    let (r, out, _) = check_run("sha256sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    // too-short line: no properly formatted checksum lines
    let files = [("f", &b"abc"[..]), ("ck", &b"ba78  f\n"[..])];
    let (r, out, err) = check_run("sha256sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 1);
    assert_eq!(out, "");
    assert!(err.contains("no properly formatted checksum lines found"));
    // min line length: sha512 needs 130 chars before the name side; a
    // 64-hex-digit line is invalid for sha512
    let s256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  f\n";
    let files = [("f", &b"abc"[..]), ("ck", s256.as_bytes())];
    let (r, out, err) = check_run("sha512sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 1);
    assert!(err.contains("no properly formatted"));
    let _ = out;
}

use std::ffi::OsString;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(prog: &str, args: &[&str], stdin: &str) -> (u32, String, String) {
    let mut io = MemIo::new(stdin);
    let sc = ScratchCtx::new(prog);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = match prog {
        "b2sum" => super::b2sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "md5sum" => super::md5sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha1sum" => super::sha1sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha224sum" => super::sha224sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha256sum" => super::sha256sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha384sum" => super::sha384sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        _ => super::sha512sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
    };
    (r, io.out(), io.err())
}

// Expected outputs are GNU coreutils 9.4 probed values (the digest
// inputs are fixed, so GNU and Rust hashes are identical bytes).
#[test]
fn b2sum_default_format() {
    let sc = ScratchCtx::new("b2f");
    std::fs::write(sc.path("abc.txt"), b"abc").unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = vec!["abc.txt".into()];
    let r = super::b2sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    let out = io.out();
    let hash = "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d1\
                7d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923"
        .replace(char::is_whitespace, "");
    assert_eq!(out, format!("{hash}  abc.txt\n"));
}

#[test]
fn b2sum_stdin_dash() {
    let (r, out, _) = run("b2sum", &[], "abc");
    assert_eq!(r, 0);
    assert!(out.trim_end().ends_with("  -"));
    assert!(out.starts_with("ba80a53f981c4d0d"));
}

#[test]
fn sha224_and_sha384_formats() {
    let (r, out, _) = run("sha224sum", &[], "abc");
    assert_eq!(r, 0);
    assert!(
        out.starts_with("23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  -"),
        "got {out}"
    );
    let (r, out, _) = run("sha384sum", &[], "abc");
    assert_eq!(r, 0);
    assert!(out.starts_with("cb00753f45a35e8b"));
    // binary marker
    let (_, out, _) = run("sha224sum", &["-b"], "abc");
    assert!(out.contains(" *-"));
    // text after binary wins
    let (_, out, _) = run("sha224sum", &["-b", "-t"], "abc");
    assert!(out.contains("  -"));
}

#[test]
fn b2sum_length_flags() {
    let (_, out, _) = run("b2sum", &["-l", "8"], "abc");
    assert!(out.starts_with("6b  "), "got {out}");
    let (_, out, _) = run("b2sum", &["-l", "128"], "abc");
    assert!(
        out.starts_with("cf4ab791c62b8d2b2109c90275287816  "),
        "got {out}"
    );
    let (_, out, _) = run("b2sum", &["-l", "512", "-l", "128"], "abc");
    assert!(out.starts_with("cf4ab791c62b8d2b"), "got {out}"); // last wins
                                                               // invalid lengths: rc 1 + second diagnostic line
    let (r, _, err) = run("b2sum", &["-l", "7"], "abc");
    assert_eq!(r, 1);
    assert!(err.contains("invalid length: '7'"));
    assert!(err.contains("length is not a multiple of 8"));
    let (r, _, err) = run("b2sum", &["-l", "520"], "abc");
    assert_eq!(r, 1);
    assert!(err.contains("maximum digest length for 'BLAKE2b' is 512 bits"));
    let (r, _, err) = run("b2sum", &["-l", "xyz"], "abc");
    assert_eq!(r, 1);
    assert!(err.contains("invalid length: 'xyz'"));
    // -l 0 is "unspecified" and selects the 512-bit default
    // (digest.c: `if (digest_length == 0) digest_length = 512;`).
    // probed WSL GNU coreutils 9.4: byte-identical to `-l 512`, rc 0.
    let (r0, out0, err0) = run("b2sum", &["-l", "0"], "abc");
    assert_eq!(r0, 0, "-l 0 rc");
    assert!(err0.is_empty(), "-l 0 stderr: {err0}");
    let (r512, out512, _) = run("b2sum", &["-l", "512"], "abc");
    assert_eq!(out0, out512, "-l 0 must equal the 512-bit default");
    assert_eq!(r0, r512);
    assert_eq!(out0.len(), 128 + "  -\n".len());
    // long form + leading '+' (xstrtoumax number grammar)
    let (r, out, _) = run("b2sum", &["--length=0"], "abc");
    assert_eq!(r, 0);
    assert_eq!(out, out0);
    let (r, out, _) = run("b2sum", &["-l", "+0"], "abc");
    assert_eq!(r, 0);
    assert_eq!(out, out0);
}

#[test]
fn tag_format() {
    let (_, out, _) = run("b2sum", &["--tag"], "");
    assert!(out.starts_with("BLAKE2b (-) = "), "got {out}");
    let (_, out, _) = run("sha224sum", &["--tag"], "abc");
    assert!(out.starts_with("SHA224 (-) = 23097d22"), "got {out}");
    let (_, out, _) = run("sha384sum", &["--tag"], "abc");
    assert!(out.starts_with("SHA384 (-) = cb00753f"), "got {out}");
}

#[test]
fn zero_terminator_and_errors() {
    let (_, out, _) = run("b2sum", &["-z"], "abc");
    assert!(out.ends_with("  -\0"));
    // missing file: rc 1, message, later files still processed
    let sc = ScratchCtx::new("b2miss");
    std::fs::write(sc.path("g"), b"x").unwrap();
    let (r, out, err) = {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = vec!["missing".into(), "g".into()];
        let r = super::b2sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    };
    assert_eq!(r, 1);
    assert!(err.contains("missing: No such file or directory"));
    assert_eq!(out.lines().count(), 1);
    // directory operand: Is a directory, rc 1
    let sc = ScratchCtx::new("b2dir");
    std::fs::create_dir(sc.path("d")).unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = vec!["d".into()];
    let r = super::b2sum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    let _ = io;
    assert!(io.err().contains("Is a directory"));
}

// ---- --check machinery ------------------------------------------------
//
// Expected values are GNU coreutils 9.4 probed behavior (WSL), see the
// module header and the probe scripts under target/probe1/.

use super::{split_3, Algo, CheckLine};

const S224_ABC: &str = "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7";
const S384_ABC: &str = "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7";
const B2_ABC: &str = "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923";
const B2_128_ABC: &str = "cf4ab791c62b8d2b2109c90275287816";
const B2_16_ABC: &str = "ae1e"; // b2sum -l 16 of "abc" (GNU 9.4 probed)

fn p(line: &[u8], algo: Algo, latch: &mut Option<bool>) -> Option<CheckLine> {
    split_3(line, algo, latch)
}

#[track_caller]
fn expect_name(cl: &CheckLine, name: &[u8]) {
    assert_eq!(cl.name, name, "name mismatch for line");
}

#[test]
fn check_standard_and_marker_lines() {
    let mut l = None;
    let cl = p(format!("{S224_ABC}  f").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b"f");
    assert_eq!(cl.hex_bytes, 56);
    assert_eq!(cl.hex, S224_ABC.as_bytes());
    assert_eq!(l, Some(false));
    // binary marker ` *`
    let mut l = None;
    let cl = p(format!("{S224_ABC} *f").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b"f");
    assert_eq!(l, Some(false));
    // tab behaves like BSD-reversed (one whitespace, no mode char)
    let mut l = None;
    let cl = p(format!("{S224_ABC}\tf").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b"f");
    assert_eq!(l, Some(true));
    // leading whitespace is skipped
    let mut l = None;
    let cl = p(format!("  {S224_ABC}  f").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b"f");
    // name keeps interior+trailing whitespace
    let mut l = None;
    let cl = p(format!("{S224_ABC}  f x ").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b"f x ");
    // digest + two spaces + EOL: name is " " (one space, from the
    // s_len-i==1 BSD branch); digest + one space + EOL is improper
    // (no separator after the NUL'd digest).
    let mut l = None;
    let cl = p(format!("{S224_ABC}  ").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b" ");
    let mut l = None;
    assert!(p(format!("{S224_ABC} ").as_bytes(), Algo::Sha224, &mut l).is_none());
}

#[test]
fn check_min_length_rejects() {
    // sha224: 57-char line (digest + one space + EOL) is improper,
    // the 58-char digest + " x" line parses (checked in the test above)
    let mut l = None;
    assert!(p(format!("{S224_ABC} ").as_bytes(), Algo::Sha224, &mut l).is_none());
    // digest only, no separator
    let mut l = None;
    assert!(p(format!("{S224_ABC}").as_bytes(), Algo::Sha224, &mut l).is_none());
    // wrong digest length (sha224 needs exactly 56 hex)
    let mut l = None;
    assert!(p(
        format!("{S224_ABC}0  f").as_bytes(), // 57 hex digits: too long
        Algo::Sha224,
        &mut l
    )
    .is_none());
    assert!(p(
        format!("{}  f", &S224_ABC[..54]).as_bytes(),
        Algo::Sha224,
        &mut l
    )
    .is_none());
    // non-hex digest
    let mut l = None;
    assert!(p(
        format!("{}{}  f", &S224_ABC[..50], "zzzzzz").as_bytes(),
        Algo::Sha224,
        &mut l
    )
    .is_none());
    // uppercase hex is VALID (hex_equal is case-insensitive in GNU)
    let mut l = None;
    let up = S224_ABC.to_uppercase();
    let cl = p(format!("{up}  f").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b"f");
}

#[test]
fn check_bsd_reversed_latch() {
    // one-space line latches to BSD; a following standard line keeps
    // its separator in the name
    let mut l = None;
    let cl = p(format!("{S224_ABC} f").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b"f");
    assert_eq!(l, Some(true));
    let cl = p(format!("{S224_ABC}  f").as_bytes(), Algo::Sha224, &mut l).unwrap();
    expect_name(&cl, b" f");
    // standard first, then BSD-reversed is improper
    let mut l = None;
    assert!(p(format!("{S224_ABC}  f").as_bytes(), Algo::Sha224, &mut l).is_some());
    assert_eq!(l, Some(false));
    assert!(p(format!("{S224_ABC} f").as_bytes(), Algo::Sha224, &mut l).is_none());
}

#[test]
fn check_b2sum_auto_length_and_tiny() {
    // 2-hex-digit digest (BLAKE2b-8) with a 4-char line parses
    let mut l = None;
    let cl = p(b"6b f", Algo::Blake2b, &mut l).unwrap();
    assert_eq!(cl.hex_bytes, 2);
    expect_name(&cl, b"f");
    // odd-length hex run is improper
    let mut l = None;
    assert!(p(b"a f", Algo::Blake2b, &mut l).is_none());
    // over-long run (>128 digits) is improper
    let mut l = None;
    let long = "a".repeat(130);
    assert!(p(format!("{long}  f").as_bytes(), Algo::Blake2b, &mut l).is_none());
    // 128-digit run parses with hex_bytes = 128
    let mut l = None;
    let maxd = "a".repeat(128);
    let cl = p(format!("{maxd}  f").as_bytes(), Algo::Blake2b, &mut l).unwrap();
    assert_eq!(cl.hex_bytes, 128);
}

#[test]
fn check_tag_lines() {
    // SHA224 tag form
    let mut l = None;
    let cl = p(
        format!("SHA224 (f) = {S224_ABC}").as_bytes(),
        Algo::Sha224,
        &mut l,
    )
    .unwrap();
    expect_name(&cl, b"f");
    assert_eq!(cl.hex_bytes, 56);
    // openssl no-space form
    let mut l = None;
    let cl = p(
        format!("SHA224(f) = {S224_ABC}").as_bytes(),
        Algo::Sha224,
        &mut l,
    )
    .unwrap();
    expect_name(&cl, b"f");
    // -N suffix is improper for the fixed-length algorithms
    let mut l = None;
    assert!(p(
        format!("SHA224-224 (f) = {S224_ABC}").as_bytes(),
        Algo::Sha224,
        &mut l
    )
    .is_none());
    // tag with wrong digest length is improper
    let mut l = None;
    assert!(p(
        format!("SHA384 (f) = {S224_ABC}").as_bytes(),
        Algo::Sha384,
        &mut l
    )
    .is_none());
    let mut l = None;
    let cl = p(
        format!("SHA384 (f) = {S384_ABC}").as_bytes(),
        Algo::Sha384,
        &mut l,
    )
    .unwrap();
    expect_name(&cl, b"f");
    // BLAKE2b tag without -N requires 128 hex digits
    let mut l = None;
    assert!(p(
        format!("BLAKE2b (f) = {B2_128_ABC}").as_bytes(),
        Algo::Blake2b,
        &mut l
    )
    .is_none());
    let mut l = None;
    let cl = p(
        format!("BLAKE2b (f) = {B2_ABC}").as_bytes(),
        Algo::Blake2b,
        &mut l,
    )
    .unwrap();
    assert_eq!(cl.hex_bytes, 128);
    // BLAKE2b-128 tag
    let mut l = None;
    let cl = p(
        format!("BLAKE2b-128 (f) = {B2_128_ABC}").as_bytes(),
        Algo::Blake2b,
        &mut l,
    )
    .unwrap();
    assert_eq!(cl.hex_bytes, 32);
    expect_name(&cl, b"f");
    // -N must be positive, <= 512 and a multiple of 8
    for bad in ["0", "130", "520", ""] {
        let mut l = None;
        let line = if bad.is_empty() {
            format!("BLAKE2b- (f) = {B2_128_ABC}\n")
        } else {
            format!("BLAKE2b-{bad} (f) = {B2_128_ABC}\n")
        };
        assert!(
            p(line.as_bytes(), Algo::Blake2b, &mut l).is_none(),
            "BLAKE2b-{} should be improper",
            bad
        );
    }
    // tag without parens is improper
    let mut l = None;
    assert!(p(format!("SHA224 nope here").as_bytes(), Algo::Sha224, &mut l).is_none());
    // missing '=' is improper
    let mut l = None;
    assert!(p(
        format!("SHA224 (f) {S224_ABC}").as_bytes(),
        Algo::Sha224,
        &mut l
    )
    .is_none());
}

#[test]
fn check_escaped_names() {
    // leading \ marks an escaped name: we\\ird -> we\ird
    let mut l = None;
    let cl = p(
        format!("\\{S224_ABC}  we\\\\ird").as_bytes(),
        Algo::Sha224,
        &mut l,
    )
    .unwrap();
    expect_name(&cl, b"we\\ird");
    // \n and \r escapes
    let mut l = None;
    let cl = p(
        format!("\\{S224_ABC}  a\\nb\\rc").as_bytes(),
        Algo::Sha224,
        &mut l,
    )
    .unwrap();
    expect_name(&cl, b"a\nb\rc");
    // invalid escape sequence is improper
    let mut l = None;
    assert!(p(
        format!("\\{S224_ABC}  we\\qird").as_bytes(),
        Algo::Sha224,
        &mut l
    )
    .is_none());
    // trailing lone backslash is improper
    let mut l = None;
    assert!(p(
        format!("\\{S224_ABC}  x\\").as_bytes(),
        Algo::Sha224,
        &mut l
    )
    .is_none());
    // WITHOUT the marker a raw backslash name parses verbatim
    let mut l = None;
    let cl = p(
        format!("{S224_ABC}  we\\ird").as_bytes(),
        Algo::Sha224,
        &mut l,
    )
    .unwrap();
    expect_name(&cl, b"we\\ird");
}

fn check_run(
    prog: &str,
    args: &[&str],
    stdin: &str,
    files: &[(&str, &[u8])],
) -> (u32, String, String) {
    let sc = ScratchCtx::new(prog);
    for (name, content) in files {
        std::fs::write(sc.path(name), content).unwrap();
    }
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = match prog {
        "b2sum" => super::b2sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "md5sum" => super::md5sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha1sum" => super::sha1sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha224sum" => super::sha224sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha256sum" => super::sha256sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        "sha384sum" => super::sha384sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        _ => super::sha512sum_cmd(&owned, &mut io.split(), &ctx).unwrap(),
    };
    (r, io.out(), io.err())
}

#[test]
fn check_flow_ok_failed_quiet_status() {
    let ck = format!("{S224_ABC}  f\n{S224_ABC}  g\n");
    let files = [
        ("f", &b"abc"[..]),
        ("g", &b"xyz"[..]),
        ("ck", ck.as_bytes()),
    ];
    let (r, out, _) = check_run("sha224sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 1);
    assert_eq!(out, "f: OK\ng: FAILED\n");
    // quiet suppresses only OK
    let (r, out, _) = check_run("sha224sum", &["-c", "--quiet", "ck"], "", &files);
    assert_eq!(r, 1);
    assert_eq!(out, "g: FAILED\n");
    // status suppresses all stdout
    let (r, out, _) = check_run("sha224sum", &["-c", "--status", "ck"], "", &files);
    assert_eq!(r, 1);
    assert_eq!(out, "");
    // rc 0 with status when all match
    let ck = format!("{S224_ABC}  f\n");
    let files2 = [("f", &b"abc"[..]), ("ck", ck.as_bytes())];
    let (r, out, _) = check_run("sha224sum", &["-c", "--status", "ck"], "", &files2);
    assert_eq!(r, 0);
    assert_eq!(out, "");
}

#[test]
fn check_flow_missing_and_ignore_missing() {
    let ck = format!("{S224_ABC}  nope\n{S224_ABC}  f\n");
    let files = [("f", &b"abc"[..]), ("ck", ck.as_bytes())];
    let (r, out, err) = check_run("sha224sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 1);
    assert_eq!(out, "nope: FAILED open or read\nf: OK\n");
    assert!(err.contains("WARNING: 1 listed file could not be read"));
    // ignore-missing: skipped silently, rc 0 (something matched)
    let (r, out, err) = check_run("sha224sum", &["-c", "--ignore-missing", "ck"], "", &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    assert!(!err.contains("could not be read"));
    // ignore-missing with nothing verified: "no file was verified", rc 1
    let ck = format!("{S224_ABC}  nope\n");
    let files2 = [("ck", ck.as_bytes())];
    let (r, out, err) = check_run("sha224sum", &["-c", "--ignore-missing", "ck"], "", &files2);
    assert_eq!(r, 1);
    assert_eq!(out, "");
    assert!(err.contains("ck: no file was verified"));
}

#[test]
fn check_flow_bad_lines_warn_strict() {
    let ck = format!("{S224_ABC}  f\nbogus\nzz zz\n");
    let files = [("f", &b"abc"[..]), ("ck", ck.as_bytes())];
    // without --strict: warning only, rc 0
    let (r, out, err) = check_run("sha224sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    assert!(err.contains("WARNING: 2 lines are improperly formatted"));
    // --strict: rc 1
    let (r, _, _) = check_run("sha224sum", &["-c", "--strict", "ck"], "", &files);
    assert_eq!(r, 1);
    // -w: per-line diagnostics with line numbers (comment/blank shift them)
    let ck = format!("# comment\n\nbogus\n{S224_ABC}  f\n");
    let files2 = [("f", &b"abc"[..]), ("ck", ck.as_bytes())];
    let (r, _, err) = check_run("sha224sum", &["-c", "-w", "ck"], "", &files2);
    assert_eq!(r, 0);
    assert!(err.contains("ck: 3: improperly formatted SHA224 checksum line"));
    assert!(err.contains("WARNING: 1 line is improperly formatted"));
    // b2sum warn names BLAKE2b
    let ckb = format!("{B2_ABC}  f\ngarbage\n");
    let files3 = [("f", &b"abc"[..]), ("ck", ckb.as_bytes())];
    let (_, _, err) = check_run("b2sum", &["-c", "-w", "ck"], "", &files3);
    assert!(err.contains("improperly formatted BLAKE2b checksum line"));
    // no properly formatted lines: error, rc 1 (even under --status)
    let files4 = [("ck", b"garbage\n".as_slice())];
    let (r, out, err) = check_run("sha224sum", &["-c", "--status", "ck"], "", &files4);
    assert_eq!(r, 1);
    assert_eq!(out, "");
    assert!(err.contains("ck: no properly formatted checksum lines found"));
    // comments and blank lines alone are not checksum lines
    let files5 = [("ck", b"# only\n\n".as_slice())];
    let (r, _, err) = check_run("sha224sum", &["-c", "ck"], "", &files5);
    assert_eq!(r, 1);
    assert!(err.contains("no properly formatted checksum lines found"));
}

#[test]
fn check_flow_crlf_tag_stdin_and_flags() {
    // CRLF check file (strip the CR)
    let ck = format!("{S224_ABC}  f\r\n");
    let files = [("f", &b"abc"[..]), ("ck", ck.as_bytes())];
    let (r, out, _) = check_run("sha224sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    // tag round trip
    let ck = format!("SHA224 (f) = {S224_ABC}\n");
    let files = [("f", &b"abc"[..]), ("ck", ck.as_bytes())];
    let (r, out, _) = check_run("sha224sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    // checking stdin via "-"
    let ck = format!("{S224_ABC}  f\n");
    let files = [("f", &b"abc"[..])];
    let (r, out, _) = check_run("sha224sum", &["-c", "-"], &ck, &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
    // a check line naming "-" while reading stdin is improper
    let ck = format!("{S224_ABC}  -\n");
    let (r, _, err) = check_run("sha224sum", &["-c", "-"], &ck, &files);
    assert_eq!(r, 1);
    assert!(err.contains("standard input"));
    // missing check file operand
    let (r, out, err) = check_run("sha224sum", &["-c", "nosuchck"], "", &files);
    assert_eq!(r, 1);
    assert_eq!(out, "");
    assert!(err.contains("nosuchck: No such file or directory"));
}

#[test]
fn check_flag_validation() {
    let files = [("f", &b"abc"[..])];
    // -b/-t with -c
    let (r, _, err) = check_run("sha224sum", &["-b", "-c", "f"], "", &files);
    assert_eq!(r, 1);
    assert!(
        err.contains("the --binary and --text options are meaningless when verifying checksums"),
        "got {err}"
    );
    // -z with -c
    let (r, _, err) = check_run("sha224sum", &["-z", "-c", "f"], "", &files);
    assert_eq!(r, 1);
    assert!(err.contains("the --zero option is not supported when verifying checksums"));
    // --tag with -c
    let (r, _, err) = check_run("sha224sum", &["--tag", "-c", "f"], "", &files);
    assert_eq!(r, 1);
    assert!(err.contains("the --tag option is meaningless when verifying checksums"));
    // check-only flags without -c
    for opt in [
        "--quiet",
        "--status",
        "--strict",
        "--warn",
        "--ignore-missing",
    ] {
        let (r, _, err) = check_run("sha224sum", &[opt, "f"], "", &files);
        assert_eq!(r, 1, "{opt}");
        assert!(
            err.contains(&format!(
                "the {opt} option is meaningful only when verifying checksums"
            )),
            "{opt}: {err}"
        );
    }
    // b2sum tag with -l round trip and auto-length lines
    let ck128 = format!("{B2_128_ABC}  f\n");
    let ck16 = format!("{B2_16_ABC}  f\n");
    let files = [("f", &b"abc"[..]), ("ck", ck128.as_bytes())];
    let (r, out, _) = check_run("b2sum", &["-l", "512", "-c", "ck"], "", &files);
    assert_eq!(r, 0); // -l is ignored on the check side
    assert_eq!(out, "f: OK\n");
    let files = [("f", &b"abc"[..]), ("ck", ck16.as_bytes())];
    let (r, out, _) = check_run("b2sum", &["-c", "ck"], "", &files);
    assert_eq!(r, 0);
    assert_eq!(out, "f: OK\n");
}
