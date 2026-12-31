use super::*;
use winux_core::test_support::{os, MemIo, ScratchCtx};

fn run(sb: &ScratchCtx, args: &[&str], stdin: &[u8]) -> (u32, Vec<u8>, String) {
    let ctx = sb.ctx();
    let mut h = MemIo::new("");
    h.input = std::io::Cursor::new(stdin.to_vec());
    let rc = {
        let mut io = h.split();
        cpio_cmd(&os(args), &mut io, &ctx).unwrap()
    };
    (rc, h.output.clone(), h.err())
}

/// One newc member (crc when `crc`), as GNU writes it.
fn newc_member(
    name: &str,
    mode: u64,
    data: &[u8],
    rdev: (u64, u64),
    mtime: u64,
    crc: bool,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(if crc { b"070702" } else { b"070701" });
    let sum = if crc { checksum(data) } else { 0 };
    for v in [
        0,
        mode,
        0,
        0,
        1,
        mtime,
        data.len() as u64,
        0,
        0,
        rdev.0,
        rdev.1,
        name.len() as u64 + 1,
        sum,
    ] {
        to_ascii(&mut out, v, 8, 4);
    }
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}

fn newc_archive(members: &[Vec<u8>], crc: bool) -> Vec<u8> {
    let mut out: Vec<u8> = members.concat();
    let mut t = newc_member(TRAILER_NAME, 0, b"", (0, 0), 0, crc);
    // the trailer's nlink is 1 like the members'; keep it
    out.append(&mut t);
    out
}

#[test]
fn sparse_extract_and_pass_preserve_holes_and_length() {
    let sb = ScratchCtx::new("cpio-sparse");
    let mut data = vec![0; 262_147];
    data[131_072] = 42;
    let member = newc_member("holes", 0o100644, &data, (0, 0), 0, false);
    let archive = newc_archive(&[member], false);
    let (rc, _, err) = run(&sb, &["-i", "--sparse"], &archive);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(fs::read(sb.path("holes")).unwrap(), data);
    let (rc, _, err) = run(&sb, &["-pd", "--sparse", "dest"], b"holes\n");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(fs::read(sb.path("dest/holes")).unwrap(), data);
}

#[test]
fn default_format_is_binary() {
    let sb = ScratchCtx::new("cpio-newc");
    let (rc, out, _) = run(&sb, &["-o", "--quiet"], b"");
    assert_eq!(rc, 0);
    assert_eq!(&out[..2], &[0xc7, 0x71]);
    assert_eq!(out, run(&sb, &["-o", "--quiet", "-H", "bin"], b"").1);
    let (rc, ascii, _) = run(&sb, &["-o", "--quiet", "-H", "newc"], b"");
    assert_eq!(rc, 0);
    assert_eq!(&ascii[..6], b"070701");
}

#[test]
fn explicit_bin_roundtrips() {
    let sb = ScratchCtx::new("cpio-bin");
    fs::write(sb.path("a.txt"), b"hello\n").unwrap();
    let (rc, out, err) = run(&sb, &["-o", "-H", "bin"], b"a.txt\n");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(&out[..2], &[0xc7, 0x71]);
    assert_eq!(out.len(), 512);
    assert_eq!(err, "1 block\n");
    // name "a.txt\0" (6) after the 26-byte header, then the data
    assert_eq!(&out[26..32], b"a.txt\0");
    assert_eq!(&out[32..38], b"hello\n");
    let (rc, list, _) = run(&sb, &["-t"], &out);
    assert_eq!(rc, 0);
    assert_eq!(list, b"a.txt\n");
}

#[test]
fn empty_lists_give_deterministic_trailers() {
    let sb = ScratchCtx::new("cpio-trailer");
    let (rc, bin, _) = run(&sb, &["-o", "-H", "bin", "--quiet"], b"");
    assert_eq!(rc, 0);
    let mut want = vec![0u8; 512];
    let words: [u16; 13] = [0o70707, 0, 0, 0, 0, 0, 1, 0, 0, 0, 11, 0, 0];
    for (k, w) in words.iter().enumerate() {
        want[2 * k..2 * k + 2].copy_from_slice(&w.to_le_bytes());
    }
    want[26..37].copy_from_slice(b"TRAILER!!!\0");
    assert_eq!(bin, want);

    let (_, newc, _) = run(&sb, &["-o", "--quiet", "-H", "newc"], b"");
    let trailer = newc_member(TRAILER_NAME, 0, b"", (0, 0), 0, false);
    assert_eq!(&newc[..trailer.len()], &trailer[..]);
    assert!(trailer.starts_with(b"07070100000000"));
    assert_eq!(&trailer[94..110], b"0000000B00000000");
    let (_, odc, _) = run(&sb, &["-o", "--quiet", "-c"], b"");
    let mut want = b"070707".to_vec();
    for (v, digits) in [
        (0, 6),
        (0, 6),
        (0, 6),
        (0, 6),
        (0, 6),
        (1, 6),
        (0, 6),
        (0, 11),
        (11, 6),
        (0, 11),
    ] {
        to_ascii(&mut want, v, digits, 3);
    }
    want.extend_from_slice(b"TRAILER!!!\0");
    assert_eq!(&odc[..want.len()], &want[..]);
    assert_eq!(&want[59..65], b"000013");
}

#[test]
fn modes_and_formats_are_exclusive() {
    let sb = ScratchCtx::new("cpio-usage");
    let try_line = "Try 'cpio --help' or 'cpio --usage' for more information.\n";
    let cases: &[(&[&str], &str)] = &[
        (&[], "cpio: You must specify one of -oipt options.\n"),
        (&["-o", "-i"], "cpio: Mode already defined\n"),
        (&["-i", "-p", "d"], "cpio: Mode already defined\n"),
        (&["-o", "-H", "newc", "-H", "odc"], "cpio: Archive format multiply defined\n"),
        (&["-o", "-c", "-H", "newc"], "cpio: Archive format multiply defined\n"),
        (
            &["-p", "-H", "newc", "dst"],
            "cpio: Archive format is not specified in copy-pass mode (use --format option)\n",
        ),
        (&["-p"], "cpio: Not enough arguments\n"),
        (&["-p", "a", "b"], "cpio: Too many arguments\n"),
        (&["-o", "extra"], "cpio: Too many arguments\n"),
        (&["-t", "-o"], "cpio: --list is meaningless with --create\n"),
        (&["-t", "-p", "x"], "cpio: --list is meaningless with --pass-through\n"),
        (&["-i", "-a"], "cpio: --reset is meaningless with --extract\n"),
        (&["-o", "-s"], "cpio: --swap-bytes (--swap) is meaningless with --create\n"),
        (&["-i", "--to-stdout", "-d"], "cpio: --make-directories is meaningless with --to-stdout\n"),
        (
            &["-p", "--no-absolute-filenames", "x"],
            "cpio: --no-absolute-pathnames is meaningless with --pass-through\n",
        ),
        (&["-o", "-O", "a", "-F", "b"], "cpio: Both -O and -F are used in copy-out mode\n"),
        (&["-i", "-I", "a", "-F", "b"], "cpio: Both -I and -F are used in copy-in mode\n"),
        (
            &["-o", "-A"],
            "cpio: --append is used but no archive file name is given (use -F or -O options)\n",
        ),
        (&["-o", "-C", "0"], "cpio: invalid block size\n"),
        (&["-o", "--block-size=abc"], "cpio: invalid block size\n"),
        (&["-o", "-W", "bogus"], "cpio: Invalid value for --warning option: bogus\n"),
        (
            &["-o", "-R", "0", "--no-preserve-owner"],
            "cpio: --no-preserve-owner cannot be used with --owner\n",
        ),
        (
            &["-o", "--no-preserve-owner", "-R", "0"],
            "cpio: --owner cannot be used with --no-preserve-owner\n",
        ),
        (&["-o", "-R", "1234."], "cpio: 1234.: cannot get the login group of a numeric UID\n"),
        (
            &["-o", "-H", "bogus"],
            "cpio: invalid archive format `bogus'; valid formats are:\ncrc newc odc bin ustar tar (all-caps also recognized)\n",
        ),
    ];
    for (args, want) in cases {
        let (rc, out, err) = run(&sb, args, b"");
        assert_eq!(rc, 2, "{args:?}: {err}");
        assert!(out.is_empty(), "{args:?}");
        assert_eq!(err, format!("{want}{try_line}"), "{args:?}");
    }
    let (rc, _, err) = run(&sb, &["-p", "-F", "x", "d"], b"");
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        "cpio: -F can be used only with --create or --extract\n"
    );
}

#[test]
fn argp_parse_errors_exit_64() {
    let sb = ScratchCtx::new("cpio-argp");
    let (rc, _, err) = run(&sb, &["-q"], b"");
    assert_eq!(rc, 64);
    assert_eq!(
        err,
        "cpio: invalid option -- 'q'\nTry 'cpio --help' or 'cpio --usage' for more information.\n"
    );
    let (rc, _, err) = run(&sb, &["--re"], b"");
    assert_eq!(rc, 64);
    assert!(err.starts_with(
        "cpio: option '--re' is ambiguous; possibilities: '--rename' '--rename-batch-file' '--renumber-inodes' '--reproducible' '--reset-access-time'\n"
    ), "{err}");
    let (rc, _, _) = run(&sb, &["-H"], b"");
    assert_eq!(rc, 64);
    // --form abbreviation and --repro alias resolve
    let (rc, out, _) = run(&sb, &["--form=newc", "-o", "--quiet", "--repro"], b"");
    assert_eq!(rc, 0);
    assert!(out.starts_with(b"070701"));
    // ARGP_IN_ORDER: options after the first operand are patterns
    let archive = newc_archive(
        &[newc_member("a.txt", 0o100644, b"x", (0, 0), 0, false)],
        false,
    );
    let (rc, out, _) = run(&sb, &["-t", "a.txt", "-v"], &archive);
    assert_eq!(rc, 0);
    assert_eq!(out, b"a.txt\n");
}

#[test]
fn premature_ends_and_junk() {
    let sb = ScratchCtx::new("cpio-premature");
    for input in [&b""[..], b"garbage-not-cpio", &[0u8; 3000][..]] {
        let (rc, out, err) = run(&sb, &["-t"], input);
        assert_eq!(rc, 2);
        assert!(out.is_empty());
        assert_eq!(err, "cpio: premature end of archive\n");
    }
    let archive = newc_archive(
        &[
            newc_member("a.txt", 0o100644, b"hello\n", (0, 0), 0, false),
            newc_member("b.txt", 0o100644, b"second\n", (0, 0), 0, false),
        ],
        false,
    );
    let (rc, out, err) = run(&sb, &["-t"], &archive[..140]);
    assert_eq!(rc, 2);
    assert_eq!(out, b"a.txt\n");
    assert_eq!(err, "cpio: premature end of file\n");
    let mut junk = b"JUNKJUNK".to_vec();
    junk.extend_from_slice(&archive);
    let (rc, out, err) = run(&sb, &["-t"], &junk);
    assert_eq!(rc, 0);
    assert_eq!(out, b"a.txt\nb.txt\n");
    assert_eq!(err, "cpio: warning: skipped 8 bytes of junk\n1 block\n");
}

#[test]
fn block_size_options_apply_in_argv_order() {
    let sb = ScratchCtx::new("cpio-blocks");
    let (_, out, _) = run(&sb, &["-o", "--quiet", "--block-size=2", "-B"], b"");
    assert_eq!(out.len(), 5120);
    let (_, out, _) = run(&sb, &["-o", "--quiet", "-B", "--block-size=2"], b"");
    assert_eq!(out.len(), 1024);
    let (_, out, err) = run(&sb, &["-o", "-C", "1000"], b"");
    assert_eq!(out.len(), 1000);
    assert_eq!(err, "1 block\n");
    // atoi(): "3x" is 3
    let (rc, out, _) = run(&sb, &["-o", "--quiet", "--block-size=3x"], b"");
    assert_eq!(rc, 0);
    assert_eq!(out.len(), 1536);
}

#[test]
fn verbose_listing_shows_device_numbers() {
    let sb = ScratchCtx::new("cpio-devices");
    // 2000-01-15T12:00:00Z: an old file, printed with its year
    let archive = newc_archive(
        &[
            newc_member("cdev", 0o020644, b"", (1, 3), 947_937_600, false),
            newc_member("bdev", 0o060600, b"", (8, 17), 947_937_600, false),
            newc_member("f", 0o100644, b"abc", (0, 0), 947_937_600, false),
        ],
        false,
    );
    let (rc, out, _) = run(&sb, &["-tvn"], &archive);
    assert_eq!(rc, 0);
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[0],
        "crw-r--r--   1 0        0          1,   3 Jan 15  2000 cdev"
    );
    assert_eq!(
        lines[1],
        "brw-------   1 0        0          8,  17 Jan 15  2000 bdev"
    );
    assert_eq!(
        lines[2],
        "-rw-r--r--   1 0        0               3 Jan 15  2000 f"
    );
}

#[test]
fn patterns_nonmatching_pattern_file_and_null() {
    let sb = ScratchCtx::new("cpio-patterns");
    let archive = newc_archive(
        &[
            newc_member("a.txt", 0o100644, b"A", (0, 0), 0, false),
            newc_member("b.txt", 0o100644, b"B", (0, 0), 0, false),
            newc_member("d/sub", 0o040755, b"", (0, 0), 0, false),
            newc_member("d/sub/c.txt", 0o100644, b"C", (0, 0), 0, false),
        ],
        false,
    );
    let (_, out, _) = run(&sb, &["-t", "d/*"], &archive);
    assert_eq!(out, b"d/sub\nd/sub/c.txt\n");
    let (_, out, _) = run(&sb, &["-t", "-f", "d/*"], &archive);
    assert_eq!(out, b"a.txt\nb.txt\n");
    fs::write(sb.path("pats"), b"b.txt\n").unwrap();
    let (_, out, _) = run(&sb, &["-t", "-E", "pats", "a*"], &archive);
    assert_eq!(out, b"a.txt\nb.txt\n");
    let (_, out, _) = run(&sb, &["-t", "-0"], &archive);
    assert_eq!(out, b"a.txt\0b.txt\0d/sub\0d/sub/c.txt\0");
    let (rc, _, err) = run(&sb, &["-t", "-E", "nosuch"], &archive);
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        "cpio: nosuch: Cannot open: No such file or directory\n"
    );
}

#[test]
fn to_stdout_swaps_and_verifies() {
    let sb = ScratchCtx::new("cpio-swap");
    let archive = newc_archive(
        &[newc_member(
            "s.txt",
            0o100644,
            b"abcdefgh",
            (0, 0),
            0,
            false,
        )],
        false,
    );
    let (_, out, _) = run(&sb, &["-i", "--to-stdout"], &archive);
    assert_eq!(out, b"abcdefgh");
    let (_, out, _) = run(&sb, &["-i", "--to-stdout", "-b"], &archive);
    assert_eq!(out, b"dcbahgfe");
    let (_, out, _) = run(&sb, &["-i", "--to-stdout", "-s"], &archive);
    assert_eq!(out, b"badcfehg");
    let (_, out, _) = run(&sb, &["-i", "--to-stdout", "-S"], &archive);
    assert_eq!(out, b"cdabghef");
    let odd = newc_archive(
        &[newc_member("o", 0o100644, b"abc", (0, 0), 0, false)],
        false,
    );
    let (_, out, err) = run(&sb, &["-i", "--to-stdout", "-s"], &odd);
    assert_eq!(out, b"abc");
    assert!(
        err.starts_with("cpio: cannot swap bytes of o: odd number of bytes\n"),
        "{err}"
    );

    let mut crc = newc_archive(
        &[newc_member("a.txt", 0o100644, b"hello\n", (0, 0), 0, true)],
        true,
    );
    let at = crc.windows(5).position(|w| w == b"hello").unwrap();
    crc[at] = b'X';
    let (rc, out, err) = run(&sb, &["-t", "--only-verify-crc"], &crc);
    assert_eq!(rc, 0);
    assert_eq!(out, b"a.txt\n");
    assert_eq!(
        err,
        "cpio: a.txt: checksum error (0x20e, should be 0x21e)\n1 block\n"
    );
    let (rc, out, err) = run(&sb, &["-i", "--only-verify-crc", "-v"], &crc);
    assert_eq!(rc, 0);
    assert!(out.is_empty());
    assert_eq!(
        err,
        "cpio: a.txt: checksum error (0x20e, should be 0x21e)\na.txt\n1 block\n"
    );
    assert!(!sb.path("a.txt").exists());
}

#[test]
fn unmapped_numeric_override_does_not_silently_succeed() {
    let sb = ScratchCtx::new("cpio-unmapped-owner");
    fs::write(sb.path("x"), b"x").unwrap();
    let (_, archive, _) = run(&sb, &["-o", "--quiet"], b"x\n");
    fs::remove_file(sb.path("x")).unwrap();
    let (rc, _, err) = run(&sb, &["-i", "-R", "+123:+456", "--quiet"], &archive);
    assert_eq!(rc, 2);
    assert!(err.contains("Cannot chown x"));
}

#[test]
fn next_reel_reopens_after_eom_only() {
    assert!(tape_name(r"\\.\Tape0"));
    assert!(!tape_name("tape0"));
    assert!(!tape_name(r"\\.\Tape0\file"));
    let mut opens = 0;
    let mut prompt = Vec::new();
    let mut seen = Vec::new();
    tape_io(
        || {
            opens += 1;
            Ok(opens)
        },
        |reel| tape_prompt("Reel %d %d", reel, &mut &b"\n"[..], &mut prompt),
        |device| {
            seen.push(*device);
            if *device == 1 {
                Err(std::io::Error::from_raw_os_error(1100))
            } else {
                Ok(false)
            }
        },
    )
    .unwrap();
    assert_eq!(seen, [1, 2]);
    assert_eq!(prompt, b"Reel 2 %d");
    assert!(tape_io(
        || Ok(()),
        |_| panic!("disk full must not prompt"),
        |_| Err(std::io::Error::from_raw_os_error(112))
    )
    .is_err());
}

#[test]
fn owner_spec_sets_header_ids() {
    let sb = ScratchCtx::new("cpio-owner");
    fs::write(sb.path("a.txt"), b"x").unwrap();
    let (rc, out, _) = run(
        &sb,
        &["-o", "-H", "newc", "-R", "1234:5678", "--quiet"],
        b"a.txt\n",
    );
    assert_eq!(rc, 0);
    let (_, list, _) = run(&sb, &["-tvn"], &out);
    let text = String::from_utf8(list).unwrap();
    assert!(
        text.starts_with("-rw-r--r--   1 1234     5678            1 "),
        "{text}"
    );
    let (_, out, _) = run(
        &sb,
        &["-o", "-H", "newc", "-R", ":99", "--quiet"],
        b"a.txt\n",
    );
    let (_, list, _) = run(&sb, &["-tvn"], &out);
    assert!(String::from_utf8(list)
        .unwrap()
        .starts_with("-rw-r--r--   1 0        99 "));
}

#[test]
fn copy_out_errors_and_names() {
    let sb = ScratchCtx::new("cpio-out-errors");
    fs::write(sb.path("a.txt"), b"hello\n").unwrap();
    let (rc, out, err) = run(&sb, &["-o", "-H", "newc"], b"a.txt\nnosuch\n\n./a.txt\n");
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        "cpio: nosuch: Cannot stat: No such file or directory\ncpio: blank line ignored\n1 block\n"
    );
    let (_, list, _) = run(&sb, &["-t"], &out);
    // the leading "./" is stripped from stored names
    assert_eq!(list, b"a.txt\na.txt\n");
    let (rc, out, _) = run(
        &sb,
        &["-o", "-0", "-H", "newc", "--quiet"],
        b"a.txt\0a.txt\0",
    );
    assert_eq!(rc, 0);
    let (_, list, _) = run(&sb, &["-t"], &out);
    assert_eq!(list, b"a.txt\na.txt\n");
    // --renumber-inodes starts at 0 like GNU's next_inode
    let (_, out, _) = run(
        &sb,
        &["-o", "-H", "newc", "--quiet", "--device-independent"],
        b"a.txt\na.txt\n",
    );
    assert_eq!(&out[6..14], b"00000000");
    let second = out.windows(6).skip(1).position(|w| w == b"070701").unwrap() + 1;
    assert_eq!(&out[second + 6..second + 14], b"00000001");
}

#[test]
fn reset_access_time_restores_source_times() {
    let sb = ScratchCtx::new("cpio-atime");
    fs::write(sb.path("a.txt"), b"hello\n").unwrap();
    let ctx = sb.ctx();
    let old = fs_win::FileTime::from_epoch(1_000_000_000, 0);
    fs_win::set_file_times(&ctx, "a.txt", None, Some(old), Some(old), false, false).unwrap();
    let (rc, _, _) = run(&sb, &["-o", "-a", "--quiet"], b"a.txt\n");
    assert_eq!(rc, 0);
    let meta = fs_win::file_meta(&ctx, "a.txt", true).unwrap();
    assert_eq!(meta.atime.to_epoch().0, 1_000_000_000);
    assert_eq!(meta.mtime.to_epoch().0, 1_000_000_000);
}

#[test]
fn copy_pass_reports_blocks_and_skips_dot() {
    let sb = ScratchCtx::new("cpio-pass");
    fs::write(sb.path("a.txt"), b"hello\n").unwrap();
    fs::create_dir_all(sb.path("d/sub")).unwrap();
    fs::write(sb.path("d/sub/c.txt"), b"deep\n").unwrap();
    let (rc, _, err) = run(&sb, &["-p", "-d", "pd"], b"a.txt\nd/sub/c.txt\n.\n./\n\n");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(err, "cpio: blank line ignored\n1 block\n");
    assert_eq!(fs::read(sb.path("pd/a.txt")).unwrap(), b"hello\n");
    assert_eq!(fs::read(sb.path("pd/d/sub/c.txt")).unwrap(), b"deep\n");
    let (rc, _, err) = run(&sb, &["-p", "-d", "pd"], b"a.txt\n");
    assert_eq!(rc, 0);
    assert_eq!(
        err,
        "cpio: pd/a.txt not created: newer or same age version exists\n0 blocks\n"
    );
    let (rc, _, err) = run(&sb, &["-p", "-d", "-l", "-v", "pd3"], b"a.txt\n");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(
        err,
        "cpio: a.txt linked to pd3/a.txt\npd3/a.txt\n0 blocks\n"
    );
    assert_eq!(fs::read(sb.path("pd3/a.txt")).unwrap(), b"hello\n");
    let (rc, _, err) = run(&sb, &["-p", "pd"], b"nosuch\n");
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        "cpio: nosuch: Cannot stat: No such file or directory\n0 blocks\n"
    );
}

#[test]
fn append_needs_the_same_format() {
    let sb = ScratchCtx::new("cpio-append");
    fs::write(sb.path("a.txt"), b"AAA").unwrap();
    fs::write(sb.path("b.txt"), b"BBB").unwrap();
    let (rc, _, _) = run(
        &sb,
        &["-o", "-H", "newc", "-F", "arc.cpio", "--quiet"],
        b"a.txt\n",
    );
    assert_eq!(rc, 0);
    let (rc, _, err) = run(
        &sb,
        &["-o", "-A", "-H", "bin", "-F", "arc.cpio"],
        b"b.txt\n",
    );
    assert_eq!(rc, 2);
    assert_eq!(err, "cpio: premature end of file\n");
    let (rc, _, _) = run(
        &sb,
        &["-o", "-A", "-H", "newc", "-F", "arc.cpio", "--quiet"],
        b"b.txt\n",
    );
    assert_eq!(rc, 0);
    let (rc, list, _) = run(&sb, &["-t", "-F", "arc.cpio", "--quiet"], b"");
    assert_eq!(rc, 0);
    assert_eq!(list, b"a.txt\nb.txt\n");
    let (rc, _, err) = run(&sb, &["-t", "-F", "nosuch.cpio"], b"");
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        "cpio: Cannot open nosuch.cpio: No such file or directory\n"
    );
}

#[test]
fn rename_batch_and_no_absolute_filenames() {
    let sb = ScratchCtx::new("cpio-rename");
    let archive = newc_archive(
        &[
            newc_member("a.txt", 0o100644, b"A", (0, 0), 0, false),
            newc_member("b.txt", 0o100644, b"B", (0, 0), 0, false),
        ],
        false,
    );
    fs::write(sb.path("rb"), b"renamed.txt\n\n").unwrap();
    let (rc, _, _) = run(&sb, &["-i", "--rename-batch-file=rb", "--quiet"], &archive);
    assert_eq!(rc, 0);
    assert_eq!(fs::read(sb.path("renamed.txt")).unwrap(), b"A");
    assert!(!sb.path("a.txt").exists());
    assert!(!sb.path("b.txt").exists());

    let abs = newc_archive(
        &[newc_member("/top/x.txt", 0o100644, b"X", (0, 0), 0, false)],
        false,
    );
    let (rc, _, err) = run(
        &sb,
        &["-i", "-d", "--no-absolute-filenames", "--quiet"],
        &abs,
    );
    assert_eq!(rc, 0, "{err}");
    assert_eq!(err, "cpio: Removing leading `/' from member names\n");
    assert_eq!(fs::read(sb.path("top/x.txt")).unwrap(), b"X");
}

#[test]
fn directory_option_must_exist_unless_created() {
    let sb = ScratchCtx::new("cpio-chdir");
    let (rc, _, err) = run(&sb, &["-o", "-D", "nodir", "--quiet"], b"");
    assert_eq!(rc, 2);
    assert_eq!(
        err,
        "cpio: cannot change to directory `nodir': No such file or directory\n"
    );
    let archive = newc_archive(
        &[newc_member("f.txt", 0o100644, b"F", (0, 0), 0, false)],
        false,
    );
    let (rc, _, _) = run(&sb, &["-i", "-d", "-D", "out", "--quiet"], &archive);
    assert_eq!(rc, 0);
    assert_eq!(fs::read(sb.path("out/f.txt")).unwrap(), b"F");
}

#[test]
fn help_usage_version() {
    let sb = ScratchCtx::new("cpio-help");
    let (rc, out, _) = run(&sb, &["--help"], b"");
    assert_eq!(rc, 0);
    assert_eq!(out, CPIO_HELP.as_bytes());
    let (_, out, _) = run(&sb, &["-?"], b"");
    assert_eq!(out, CPIO_HELP.as_bytes());
    let (_, out, _) = run(&sb, &["--usage"], b"");
    assert_eq!(out, CPIO_USAGE.as_bytes());
    let (_, out, _) = run(&sb, &["--version"], b"");
    assert!(out.starts_with(b"cpio (GNU cpio) 2.15\n"));
    // -V is --dot, never the version
    let (rc, out, err) = run(&sb, &["-o", "-V", "--quiet"], b"");
    assert_eq!(rc, 0);
    assert_eq!(out.len(), 512);
    assert_eq!(err, "\n");
}

#[test]
fn bin_and_odc_roundtrip_through_extraction() {
    let sb = ScratchCtx::new("cpio-formats");
    fs::write(sb.path("a.txt"), b"odd!!").unwrap();
    for fmt in ["bin", "odc", "newc", "crc", "BIN"] {
        let (rc, out, err) = run(&sb, &["-o", "-H", fmt, "--quiet"], b"a.txt\n");
        assert_eq!(rc, 0, "{fmt}: {err}");
        let (rc, data, err) = run(&sb, &["-i", "--to-stdout", "--quiet"], &out);
        assert_eq!(rc, 0, "{fmt}: {err}");
        assert_eq!(data, b"odd!!", "{fmt}");
    }
    // a big-endian bin header is read with one warning
    let (_, mut out, _) = run(&sb, &["-o", "-H", "bin", "--quiet"], b"a.txt\n");
    for k in 0..13 {
        out.swap(2 * k, 2 * k + 1);
    }
    // the trailer header after the 26 + 6 + 6 byte member
    for k in 0..13 {
        out.swap(38 + 2 * k, 38 + 2 * k + 1);
    }
    let (rc, list, err) = run(&sb, &["-t", "--quiet"], &out);
    assert_eq!(rc, 0);
    assert_eq!(list, b"a.txt\n");
    assert_eq!(
        err,
        "cpio: warning: archive header has reverse byte-order\n"
    );
}
