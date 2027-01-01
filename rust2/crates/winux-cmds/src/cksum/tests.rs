use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(args: &[&str], stdin: &str) -> (u32, String, String, ScratchCtx) {
    let sc = ScratchCtx::new("cksum");
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = cksum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err(), sc)
}

fn run3(args: &[&str], stdin: &str) -> (u32, String, String) {
    let (r, out, err, _) = run(args, stdin);
    (r, out, err)
}

/// One scratch shared by several invocations (check-mode lists).
fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = cksum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn misaligned_length_precedes_algorithm_check() {
    for args in [&["-a", "crc", "-l", "5"], &["-l", "5", "-l", "8"]] {
        assert_eq!(
            run3(args, ""),
            (
                1,
                String::new(),
                "cksum: invalid length: '5'\ncksum: length is not a multiple of 8\n".into()
            )
        );
    }
    assert_eq!(run3(&["-a", "crc", "-l", "0"], ""), run3(&[], ""));
}

#[test]
fn crc_classic_vectors() {
    // probed: empty -> 4294967295; "123456789" -> 930766865 (the
    // canonical CRC-32/CKSUM test vector)
    assert_eq!(crc_cksum(b""), 4294967295);
    assert_eq!(crc_cksum(b"123456789"), 930766865);
    assert_eq!(crc_cksum(b"abc"), 1219131554);
}

#[test]
fn crc_named_and_stdin() {
    // probed c5/c6: stdin prints no name, "-" prints "-"
    let (r, out, _) = run3(&[], "123456789");
    assert_eq!(r, 0);
    assert_eq!(out, "930766865 9\n");
    let (r, out, _) = run3(&["-"], "123456789");
    assert_eq!(r, 0);
    assert_eq!(out, "930766865 9 -\n");
}

#[test]
fn bsd_sysv_forms() {
    // probed k1/k19/k20/s1/s2
    let (_, out, _) = run3(&["-a", "bsd"], "123456789");
    assert_eq!(out, "53615     1\n");
    let (_, out, _) = run3(&["-a", "sysv"], "123456789");
    assert_eq!(out, "477 1\n");
    let (_, out, _) = run3(&["-a", "bsd", "/dev/null"], "");
    assert_eq!(out, "00000     0 /dev/null\n");
    let (_, out, _) = run3(&["-a", "sysv"], "");
    assert_eq!(out, "0 0\n");
}

#[test]
fn digest_tags() {
    // probed k14 (stdin name is "-"): SHA256 tag line
    let (_, out, _) = run3(&["-a", "sha256"], "123456789");
    assert_eq!(
        out,
        "SHA256 (-) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\n"
    );
    // probed k17/k18/k19: the sha2 tag words
    let (_, out, _) = run3(&["-a", "sha224"], "123456789");
    assert!(
        out.starts_with("SHA224 (-) = 9b3e61bf29f17c75572fae2e86e17809a4513d07c8a18152acf34521\n")
    );
    let (_, out, _) = run3(&["-a", "sha512"], "123456789");
    assert!(out.starts_with(
        "SHA512 (-) = d9e6762dd1c8eaf6d61b3c6192fc408d4d6d5f1176d0c29169bc24e71c3f274a"
    ));
    // probed 2/3: blake2b default tag and -l 256 suffix form
    let (_, out, _) = run3(&["-a", "blake2b"], "123456789");
    assert!(out.starts_with("BLAKE2b (-) = f5ab8bafa6f2f72b431188ac38ae2de7"));
    let (_, out, _) = run3(&["-a", "blake2b", "-l", "256"], "123456789");
    assert!(out.starts_with("BLAKE2b-256 (-) = 16e0bf1f85594a11e75030981c0b6703"));
    let (_, out, _) = run3(&["-a", "blake2b", "-l", "8"], "123456789");
    assert_eq!(out, "BLAKE2b-8 (-) = fb\n");
}

#[test]
fn untagged_digest_two_spaces() {
    // probed k11/case-1: untagged digest = hex + TWO spaces + name
    let (_, out, _) = run3(&["--untagged", "-a", "sha256"], "123456789");
    assert_eq!(
        out,
        "15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225  -\n"
    );
}

#[test]
fn raw_forms() {
    // probed s4/s6: crc --raw = 4 bytes big-endian, no name, no newline
    let sc = ScratchCtx::new("cksum-raw");
    let raw = |args: &[&str], stdin: &str| -> Vec<u8> {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        cksum_cmd(&owned, &mut io.split(), &ctx).unwrap();
        io.output.clone()
    };
    assert_eq!(raw(&["--raw"], "123456789"), vec![0x37, 0x7a, 0x60, 0x11]);
    assert_eq!(raw(&["--raw"], ""), vec![0xff, 0xff, 0xff, 0xff]);
}

#[test]
fn base64_digest_form() {
    // probed k17/s8b: base64-encoded digest in the tag line
    let (_, out, _) = run3(&["--base64", "-a", "sha256"], "123456789");
    assert!(out.starts_with("SHA256 (-) = FeKw08M4keuw8e9gnsQZQgwg4yDOlMZfvIwzEkSOsiU=\n"));
    // crc ignores --base64 (probed s7)
    let (_, out, _) = run3(&["--base64"], "123456789");
    assert_eq!(out, "930766865 9\n");
}

#[test]
fn algorithm_validation() {
    // probed k28/k29: no abbreviation, case-sensitive; full list in the
    // diagnostic; sm3 has no core yet, so it stays in the rejected set
    for a in ["bogus", "CRC", "s", "sm3"] {
        let (r, out, err) = run3(&["-a", a], "123456789");
        assert_eq!(r, 1, "{a}");
        assert!(out.is_empty());
        assert!(err.contains(&format!("invalid argument '{a}' for '--algorithm'")));
        assert!(err.contains("- 'sha256'"));
    }
}

#[test]
fn md5_sha1_wired_forms() {
    // probed 2026-11-17: cksum -a md5 / -a sha1 print the BSD tag form,
    // --untagged the hex + two spaces form (digest.c, digest_check).
    let (r, out, _) = run3(&["-a", "md5"], "abc");
    assert_eq!(r, 0);
    assert_eq!(out, "MD5 (-) = 900150983cd24fb0d6963f7d28e17f72\n");
    let (r, out, _) = run3(&["-a", "sha1"], "abc");
    assert_eq!(r, 0);
    assert_eq!(out, "SHA1 (-) = a9993e364706816aba3e25717850c26c9cd0d89d\n");
    let (_, out, _) = run3(&["-a", "md5", "--untagged"], "abc");
    assert_eq!(out, "900150983cd24fb0d6963f7d28e17f72  -\n");
    let (_, out, _) = run3(&["-a", "md5", "--base64"], "abc");
    assert_eq!(out, "MD5 (-) = kAFQmDzST7DWlj99KOF/cg==\n");
}

#[test]
fn check_bsd_md5_sha1_tags() {
    // probed 2026-11-17: `MD5 (name) = hex` and `SHA1 (name) = hex`
    // verify (digest.c:bsd_split_3); the tag is case-sensitive and the
    // hex is case-insensitive.
    let sc = ScratchCtx::new("cksum-check-md5");
    std::fs::write(sc.path("ck"), "abc").unwrap();
    make_list(
        &sc,
        "md5.lst",
        "MD5 (ck) = 900150983cd24fb0d6963f7d28e17f72\n",
    );
    let (r, out, _) = run_in(&sc, &["-c", "md5.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "ck: OK\n");
    make_list(
        &sc,
        "sha1.lst",
        "SHA1 (ck) = A9993E364706816ABA3E25717850C26C9CD0D89D\n",
    );
    let (r, out, _) = run_in(&sc, &["-c", "sha1.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "ck: OK\n");
    make_list(
        &sc,
        "md5bad.lst",
        "MD5 (ck) = 00000000000000000000000000000000\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "md5bad.lst"], "");
    assert_eq!(r, 1);
    assert_eq!(out, "ck: FAILED\n");
    assert!(err.contains("WARNING: 1 computed checksum did NOT match"));
    // case-sensitive tag: mixed case is not a checksum line at all
    make_list(
        &sc,
        "md5low.lst",
        "md5 (ck) = 900150983cd24fb0d6963f7d28e17f72\n",
    );
    let (r, _, err) = run_in(&sc, &["-c", "md5low.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("no properly formatted checksum lines found"));
}

#[test]
fn length_only_for_blake2b() {
    // probed k22/c22: -l outside blake2b is refused before file work
    let (r, _, err) = run3(&["-a", "sha256", "-l", "128"], "123456789");
    assert_eq!(r, 1);
    assert!(err.contains("--length is only supported with --algorithm=blake2b"));
    // probed s10/s11: multiple-of-8 and max-512 diagnostics
    let (r, _, err) = run3(&["-a", "blake2b", "-l", "7"], "123456789");
    assert_eq!(r, 1);
    assert!(err.contains("invalid length: '7'"));
    assert!(err.contains("length is not a multiple of 8"));
    let (r, _, err) = run3(&["-a", "blake2b", "-l", "520"], "123456789");
    assert_eq!(r, 1);
    assert!(err.contains("invalid length: '520'"));
    assert!(err.contains("maximum digest length for 'BLAKE2b' is 512 bits"));
}

#[test]
fn missing_and_dir_operands() {
    // probed k30/c9/c11: missing continues with rc 1; dir is EISDIR
    let (r, _, err) = run3(&["nosuch"], "");
    assert_eq!(r, 1);
    assert!(err.contains("cksum: nosuch: No such file or directory"));
    let sc = ScratchCtx::new("cksum-mixed");
    std::fs::write(sc.path("f"), "abc").unwrap();
    let ctx = sc.ctx();
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["nosuch", "f"].iter().map(Into::into).collect();
    let r = cksum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert_eq!(io.out(), "1219131554 3 f\n");
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["."].iter().map(Into::into).collect();
    let r = cksum_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(io.err().contains("cksum: .: Is a directory"));
}

#[test]
fn zero_terminator() {
    // probed k13/s21: -z ends the record with NUL
    let (_, out, _) = run3(&["-z"], "123456789");
    assert_eq!(out, "930766865 9\0");
    let (_, out, _) = run3(&["-z", "-a", "sha256"], "123456789");
    assert!(out.ends_with("8eb225\0"));
}

fn make_list(sc: &ScratchCtx, name: &str, content: &str) {
    std::fs::write(sc.path(name), content).unwrap();
}

#[test]
fn check_ok_and_failed() {
    // probed k23/w5-cksum5 case 1/2: OK on stdout rc 0; FAILED line +
    // WARNING rc 1
    let sc = ScratchCtx::new("cksum-check");
    std::fs::write(sc.path("ck"), "123456789").unwrap();
    make_list(
        &sc,
        "ok.lst",
        "SHA256 (ck) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "ok.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "ck: OK\n");
    assert!(err.is_empty());
    make_list(
        &sc,
        "bad.lst",
        "SHA256 (ck) = 0000000000000000000000000000000000000000000000000000000000000000\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "bad.lst"], "");
    assert_eq!(r, 1);
    assert_eq!(out, "ck: FAILED\n");
    assert!(err.contains("cksum: WARNING: 1 computed checksum did NOT match"));
}

#[test]
fn check_base64_roundtrip_issue1752() {
    // [--base64 output must verify]: GNU 9.4 accepts a tagged line
    // whose digest is base64 (probed ck46).
    let sc = ScratchCtx::new("cksum-check-b64");
    std::fs::write(sc.path("ck9"), "123456789").unwrap();
    let (r, out, _) = run_in(&sc, &["--base64", "-a", "sha256", "ck9"], "");
    assert_eq!(r, 0);
    assert!(out.contains("SHA256 (ck9) = FeKw08M4keuw8e9gnsQZQgwg4yDOlMZfvIwzEkSOsiU="));
    make_list(&sc, "b64.lst", &out);
    let (r, out, err) = run_in(&sc, &["-c", "b64.lst"], "");
    assert_eq!(r, 0, "{err}");
    assert_eq!(out, "ck9: OK\n");
    assert!(err.is_empty(), "{err}");
}

#[test]
fn check_crc_and_untagged_rejected() {
    // probed k22/case-7/case-8: legacy formats never parse
    let sc = ScratchCtx::new("cksum-check2");
    std::fs::write(sc.path("ck"), "123456789").unwrap();
    make_list(&sc, "c.lst", "930766865 9 ck\n");
    let (r, _, err) = run_in(&sc, &["-c", "c.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("no properly formatted checksum lines found"));
    make_list(
        &sc,
        "u.lst",
        "15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225  ck\n",
    );
    let (r, _, err) = run_in(&sc, &["-c", "u.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("no properly formatted checksum lines found"));
    make_list(&sc, "g.lst", "garbage\n");
    let (r, _, err) = run_in(&sc, &["-c", "g.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("no properly formatted checksum lines found"));
    // empty list file: same rejection (probed)
    make_list(&sc, "e.lst", "");
    let (r, _, err) = run_in(&sc, &["-c", "e.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("no properly formatted checksum lines found"));
}

#[test]
fn check_missing_and_flags() {
    // probed case 3/4/5/6: FAILED open or read + warnings; --status
    // silences stdout; --quiet keeps FAILED out; --ignore-missing with
    // all missing -> no file was verified rc 1
    let sc = ScratchCtx::new("cksum-check3");
    std::fs::write(sc.path("ck"), "123456789").unwrap();
    make_list(
        &sc,
        "m.lst",
        "SHA256 (gone) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "m.lst"], "");
    assert_eq!(r, 1);
    assert_eq!(out, "gone: FAILED open or read\n");
    assert!(err.contains("cksum: gone: No such file or directory"));
    assert!(err.contains("cksum: WARNING: 1 listed file could not be read"));
    let (r, out, err) = run_in(&sc, &["--status", "-c", "m.lst"], "");
    assert_eq!(r, 1);
    assert!(out.is_empty());
    // GNU 9.4 digest_file still reports the failed open on stderr under
    // --status (probed 2026-11-17: `cksum --status -c m.lst` prints
    // "cksum: gone: No such file or directory" and nothing else); the
    // old assertion that --status silences both streams was 1.x drift.
    assert_eq!(err, "cksum: gone: No such file or directory\n");
    make_list(
        &sc,
        "ok.lst",
        "SHA256 (ck) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\n",
    );
    let (r, out, _) = run_in(&sc, &["--quiet", "-c", "ok.lst"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    let (r, _, err) = run_in(&sc, &["--ignore-missing", "-c", "m.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("cksum: m.lst: no file was verified"));
}

#[test]
fn check_accepts_base64_and_case_insensitive_hex() {
    // probed s16 (base64 tag OK) and s18 (uppercase hex parses)
    let sc = ScratchCtx::new("cksum-check4");
    std::fs::write(sc.path("ck"), "123456789").unwrap();
    make_list(
        &sc,
        "b64.lst",
        "SHA256 (ck) = FeKw08M4keuw8e9gnsQZQgwg4yDOlMZfvIwzEkSOsiU=\n",
    );
    let (r, out, _) = run_in(&sc, &["-c", "b64.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "ck: OK\n");
    make_list(
        &sc,
        "up.lst",
        "SHA256 (ck) = 15E2B0D3C33891EBB0F1EF609EC419420C20E320CE94C65FBC8C3312448EB225\n",
    );
    let (r, out, _) = run_in(&sc, &["-c", "up.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "ck: OK\n");
}

#[test]
fn help_version_surface() {
    let (r, out, err) = run3(&["--help"], "");
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert!(out.starts_with("Usage: cksum [OPTION]... [FILE]...\n"));
    assert!(out.contains("  sysv      (equivalent to sum -s)\n"));
    assert!(out.ends_with("info '(coreutils) cksum invocation'\n"));
    let (r, out, _) = run3(&["--version"], "");
    assert_eq!(r, 0);
    assert!(out.starts_with("cksum (GNU coreutils) 9.4\n"));
    assert!(out.ends_with("Written by Pádraig Brady and Q. Frank Xia.\n"));
}

// ---- 2026-11-17 parity probes (GNU coreutils 9.4, digest.c) ----

#[test]
fn check_malformed_summary_is_not_gated_on_warn() {
    // GNU digest.c:1294-1307: with at least one properly formatted line,
    // the "N line(s) are improperly formatted" summary prints unless
    // --status; --warn only adds the per-line diagnostic.
    let sc = ScratchCtx::new("cksum-malformed");
    std::fs::write(sc.path("good.txt"), "hello").unwrap();
    make_list(
        &sc,
        "mixed.lst",
        "bad-line\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "mixed.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "good.txt: OK\n");
    assert_eq!(err, "cksum: WARNING: 1 line is improperly formatted\n");

    let (r, out, err) = run_in(&sc, &["--quiet", "-c", "mixed.lst"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert_eq!(err, "cksum: WARNING: 1 line is improperly formatted\n");

    // --status suppresses the summary (and stays silent otherwise).
    let (r, out, err) = run_in(&sc, &["--status", "-c", "mixed.lst"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert!(err.is_empty());

    // Plural form and the "summary still prints under --strict" rule.
    make_list(
        &sc,
        "mixed2.lst",
        "bad-line\nbad-two\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\n",
    );
    let (r, out, err) = run_in(&sc, &["--strict", "-c", "mixed2.lst"], "");
    assert_eq!(r, 1);
    assert_eq!(out, "good.txt: OK\n");
    assert_eq!(err, "cksum: WARNING: 2 lines are improperly formatted\n");

    // Comment and empty lines are skipped, not counted as malformed.
    make_list(
        &sc,
        "comments.lst",
        "# note\n\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "comments.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "good.txt: OK\n");
    assert!(err.is_empty());
}

#[test]
fn check_warn_names_algorithm_in_force() {
    // digest.c:1209 prints DIGEST_TYPE_STRING: CRC by default, the
    // selected algorithm under -a.  With -a sha256 the MD5-tagged line is
    // malformed too (split_3 only accepts the tag in force).
    let sc = ScratchCtx::new("cksum-warn-tag");
    std::fs::write(sc.path("good.txt"), "hello").unwrap();
    make_list(
        &sc,
        "mixed.lst",
        "bad-line\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\n",
    );
    let (r, out, err) = run_in(&sc, &["--warn", "-c", "mixed.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "good.txt: OK\n");
    assert_eq!(
        err,
        "cksum: mixed.lst: 1: improperly formatted CRC checksum line\n\
         cksum: WARNING: 1 line is improperly formatted\n"
    );

    let (_, _, err) = run_in(&sc, &["--warn", "-a", "md5", "-c", "mixed.lst"], "");
    assert!(err.contains("cksum: mixed.lst: 1: improperly formatted MD5 checksum line"));

    let (r, out, err) = run_in(&sc, &["--warn", "-a", "sha256", "-c", "mixed.lst"], "");
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert_eq!(
        err,
        "cksum: mixed.lst: 1: improperly formatted SHA256 checksum line\n\
         cksum: mixed.lst: 2: improperly formatted SHA256 checksum line\n\
         cksum: mixed.lst: no properly formatted checksum lines found\n"
    );
}

#[test]
fn check_base64_digest_validation_issue1752() {
    // valid_digits: base64 must have exactly BASE64_LENGTH bytes with
    // bits%3 trailing '='.  Wrong padding is malformed (#1752); a
    // well-formed but wrong digest is a FAILED record.
    let sc = ScratchCtx::new("cksum-b64-validate");
    std::fs::write(sc.path("ck"), "hello").unwrap();
    make_list(
        &sc,
        "ok.lst",
        "SHA256 (ck) = LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "ok.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "ck: OK\n");
    assert!(err.is_empty());

    make_list(
        &sc,
        "pad.lst",
        "SHA256 (ck) = LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQX\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "pad.lst"], "");
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert_eq!(
        err,
        "cksum: pad.lst: no properly formatted checksum lines found\n"
    );

    make_list(
        &sc,
        "tamper.lst",
        "SHA256 (ck) = XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX=\n",
    );
    let (r, out, err) = run_in(&sc, &["-c", "tamper.lst"], "");
    assert_eq!(r, 1);
    assert_eq!(out, "ck: FAILED\n");
    assert!(err.contains("WARNING: 1 computed checksum did NOT match"));
}

#[test]
fn output_mode_last_wins_issue1362() {
    // -b/-t are last-wins; --tag also forces binary mode; -t with the
    // default tagged output is refused (digest.c:1416-1450,1520-1531).
    let tag = "6137cde4893c59f76f005a8123d8e8e6";
    let (r, out, _) = run3(&["-a", "md5", "-t", "-b"], "data\n");
    assert_eq!(r, 0);
    assert_eq!(out, format!("MD5 (-) = {tag}\n"));

    let (r, out, _) = run3(&["-a", "md5", "--untagged", "-t", "-b"], "data\n");
    assert_eq!(r, 0);
    assert_eq!(out, format!("{tag} *-\n"));

    let (r, out, _) = run3(&["-a", "md5", "--untagged", "-b", "-t"], "data\n");
    assert_eq!(r, 0);
    assert_eq!(out, format!("{tag}  -\n"));

    let (r, out, err) = run3(&["-a", "md5", "-b", "-t"], "data\n");
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert_eq!(
        err,
        "cksum: --text mode is only supported with --untagged\n\
         Try 'cksum --help' for more information.\n"
    );

    // --tag leaves binary=1 behind, so a later --untagged prints '*'
    // (probed `cksum -a md5 --tag --untagged f`).
    let (r, out, _) = run3(&["-a", "md5", "--tag", "--untagged"], "data\n");
    assert_eq!(r, 0);
    assert_eq!(out, format!("{tag} *-\n"));

    let (r, out, _) = run3(&["-a", "md5", "--untagged", "--tag"], "data\n");
    assert_eq!(r, 0);
    assert_eq!(out, format!("MD5 (-) = {tag}\n"));

    // CRC ignores the marker, but -t still conflicts with tagged mode.
    let (r, out, _) = run3(&["--untagged", "-t"], "data\n");
    assert_eq!(r, 0);
    assert_eq!(out, "2797087131 5\n");
    let (r, _, err) = run3(&["-t"], "data\n");
    assert_eq!(r, 1);
    assert!(err.contains("--text mode is only supported with --untagged"));
}

#[test]
fn check_switch_order_matches_gnu() {
    // --status/--warn/--quiet clear each other in argv order.
    let sc = ScratchCtx::new("cksum-switch-order");
    std::fs::write(sc.path("good.txt"), "hello").unwrap();
    make_list(
        &sc,
        "mixed.lst",
        "bad-line\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\n",
    );
    let (r, out, err) = run_in(&sc, &["--status", "--warn", "-c", "mixed.lst"], "");
    assert_eq!(r, 0);
    assert_eq!(out, "good.txt: OK\n");
    assert!(err.contains("improperly formatted CRC checksum line"));

    let (r, out, err) = run_in(&sc, &["--warn", "--status", "-c", "mixed.lst"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert!(err.is_empty());
}

#[test]
fn verification_only_options_require_check() {
    // digest.c:main rejects these switches without -c, with the same
    // "Try ... --help" trailer argopt emits for option errors.
    for (args, needle) in [
        (
            &["--warn"][..],
            "the --warn option is meaningful only when verifying checksums",
        ),
        (
            &["--quiet"][..],
            "the --quiet option is meaningful only when verifying checksums",
        ),
        (
            &["--status"][..],
            "the --status option is meaningful only when verifying checksums",
        ),
        (
            &["--strict"][..],
            "the --strict option is meaningful only when verifying checksums",
        ),
        (
            &["--ignore-missing"][..],
            "the --ignore-missing option is meaningful only when verifying checksums",
        ),
    ] {
        let (r, out, err) = run3(args, "");
        assert_eq!(r, 1, "{args:?}");
        assert!(out.is_empty());
        assert!(err.contains(needle), "{err}");
        assert!(err.contains("Try 'cksum --help' for more information."));
    }

    let sc = ScratchCtx::new("cksum-verify-errors");
    std::fs::write(sc.path("f"), "data\n").unwrap();
    make_list(&sc, "l.lst", "MD5 (f) = 6137cde4893c59f76f005a8123d8e8e6\n");
    let (r, _, err) = run_in(&sc, &["-c", "-b", "l.lst"], "");
    assert_eq!(r, 1);
    assert!(
        err.contains("the --binary and --text options are meaningless when verifying checksums")
    );
    let (r, _, err) = run_in(&sc, &["-c", "-t", "l.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("--text mode is only supported with --untagged"));
    let (r, _, err) = run_in(&sc, &["-c", "-z", "l.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("the --zero option is not supported when verifying checksums"));
    let (r, _, err) = run_in(&sc, &["-a", "crc", "-c", "l.lst"], "");
    assert_eq!(r, 1);
    assert!(err.contains("--check is not supported with --algorithm={bsd,sysv,crc}"));
    let (r, _, err) = run3(&["--base64", "--raw", "f"], "");
    assert_eq!(r, 1);
    assert!(err.contains("--base64 and --raw are mutually exclusive"));
}
