use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

#[test]
fn default_plain_include_and_reverse() {
    let sc = ScratchCtx::new("xxd");
    let ctx = sc.ctx();

    let mut io = MemIo::new("hello");
    assert_eq!(xxd_cmd(&[], &mut io.split(), &ctx).unwrap(), 0);
    assert_eq!(
        io.out(),
        "00000000: 6865 6c6c 6f                             hello\n"
    );

    let mut io2 = MemIo::new("68656c6c6f");
    let args2 = vec![OsString::from("-r"), OsString::from("-p")];
    assert_eq!(xxd_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
    assert_eq!(io2.out(), "hello");

    let mut io3 = MemIo::new("hi");
    let args3 = vec![OsString::from("-i")];
    assert_eq!(xxd_cmd(&args3, &mut io3.split(), &ctx).unwrap(), 0);
    assert_eq!(io3.out(), "  0x68, 0x69\n");
}

// Vim 9.2.1417 dump and version regression cases.

fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
    let sc = ScratchCtx::new("xxd-unit");
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = xxd_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

/// `run` for stdout that is not UTF-8 (a reverted byte stream).
fn run_bytes(args: &[&str], stdin: &str) -> (u32, Vec<u8>, String) {
    let sc = ScratchCtx::new("xxd-unit-bytes");
    let mut io = MemIo::new(stdin);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = xxd_cmd(&owned, &mut io.split(), &ctx).unwrap();
    let err = io.err();
    (r, io.output, err)
}

#[test]
fn default_dump_is_sixteen_bytes_per_line() {
    // xxd f  (f = "hello world 0123456789abcdef")
    let (r, out, err) = run(&[], "hello world 0123456789abcdef");
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert_eq!(
        out,
        "00000000: 6865 6c6c 6f20 776f 726c 6420 3031 3233  hello world 0123\n\
         00000010: 3435 3637 3839 6162 6364 6566            456789abcdef\n"
    );
}

#[test]
fn plain_wraps_at_thirty_bytes() {
    // xxd -p: 60 hex characters per line, and -c still overrides it.
    let (r, out, _) = run(&["-p"], "hello world 0123456789abcdef");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "68656c6c6f20776f726c642030313233343536373839616263646566\n"
    );

    let (r, out, _) = run(&["-p", "-c", "8"], "hello world 0123456789abcdef");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "68656c6c6f20776f\n726c642030313233\n3435363738396162\n63646566\n"
    );
}

#[test]
fn include_emits_array_and_length_symbol() {
    // xxd -i f names the array after the file and appends _len.
    let sc = ScratchCtx::new("xxd-include");
    std::fs::write(sc.path("f"), b"hi").unwrap();
    let ctx = sc.ctx();
    let mut io = MemIo::new("");
    let args = vec![OsString::from("-i"), OsString::from("f")];
    assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    assert_eq!(
        io.out(),
        "unsigned char f[] = {\n  0x68, 0x69\n};\nunsigned int f_len = 2;\n"
    );

    // -n replaces the derived identifier.
    let mut io2 = MemIo::new("hi");
    let args2 = vec![
        OsString::from("-i"),
        OsString::from("-n"),
        OsString::from("myname"),
    ];
    assert_eq!(xxd_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
    assert_eq!(
        io2.out(),
        "unsigned char myname[] = {\n  0x68, 0x69\n};\n\
                           unsigned int myname_len = 2;\n"
    );
}

#[test]
fn reverse_round_trips_a_dump() {
    // xxd b.bin > h.txt; xxd -r h.txt  must give b.bin back. The fixture
    // keeps the ASCII gutter non-hex: the huntype port ends the data
    // column at cols bytes and skips the rest of the line, so an
    // all-hex gutter is skipped as data-line garbage now (xx35 face),
    // not re-parsed; this fixture still pins the decode itself.
    let sc = ScratchCtx::new("xxd-roundtrip");
    let body: Vec<u8> = vec![
        0x00, 0x01, 0x02, 0x1f, 0x20, 0x7e, 0x7f, 0xc8, 0xff, b'A', b'B', b'C',
    ];
    std::fs::write(sc.path("b.bin"), &body).unwrap();
    let ctx = sc.ctx();

    let mut dump = MemIo::new("");
    let one = vec![OsString::from("b.bin")];
    assert_eq!(xxd_cmd(&one, &mut dump.split(), &ctx).unwrap(), 0);
    std::fs::write(sc.path("h.txt"), dump.output.as_slice()).unwrap();

    let mut decoded = MemIo::new("");
    let rev = vec![OsString::from("-r"), OsString::from("h.txt")];
    assert_eq!(xxd_cmd(&rev, &mut decoded.split(), &ctx).unwrap(), 0);
    assert_eq!(decoded.output, body);
}

#[test]
fn seek_moves_the_displayed_address() {
    // xxd -s 5 f: the address column starts at the seek position
    // (#1950 item 5; the oracle labels the first line 00000005).
    // Captures are the oracle's FILE face: the gate feeds stdin as a
    // .stdin redirect, and fseek(ftell) is what sets the address base.
    let (r, out, _) = run(&["-s", "5"], "hello world 0123456789abcdef");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000005: 2077 6f72 6c64 2030 3132 3334 3536 3738   world 012345678\n\
         00000015: 3961 6263 6465 66                        9abcdef\n"
    );

    // Relative and hex spellings share the strtol base-0 parse.
    let (r, out, _) = run(&["-s", "+5", "-l", "4"], "hello world");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000005: 2077 6f72                                 wor\n"
    );

    let (r, out, _) = run(&["-s", "0x10", "-l", "4"], "hello world 0123456789abcdef");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000010: 3435 3637                                4567\n"
    );

    // -s -N reads the tail and starts the address at len-N (FILE face).
    let sc = ScratchCtx::new("xxd-tail");
    std::fs::write(sc.path("file"), b"hello world").unwrap();
    let mut h = MemIo::new("");
    let argv = ["-s".into(), "-5".into(), "file".into()];
    assert_eq!(xxd_cmd(&argv, &mut h.split(), &sc.ctx()).unwrap(), 0);
    let out = h.out();
    assert_eq!(run(&["-s", "-5"], "hello world").0, 4);
    assert_eq!(
        out,
        "00000006: 776f 726c 64                             world\n"
    );

    let mut h = MemIo::new("");
    let argv = ["-s".into(), "999".into(), "file".into()];
    assert_eq!(xxd_cmd(&argv, &mut h.split(), &sc.ctx()).unwrap(), 0);
    assert!(h.out().is_empty());
    assert_eq!(run(&["-s", "999"], "hello").0, 4);
    assert_eq!(
        run(&["-s", "5"], "hello"),
        (0, String::new(), String::new())
    );
    assert_eq!(run(&["-s", "-0"], "hello").0, 4);

    // -s -N past the start cannot seek: rc 4.
    let (r, out, err) = run(&["-s", "-999"], "hello");
    assert_eq!(r, 4);
    assert!(out.is_empty());
    assert_eq!(err, "xxd: Sorry, cannot seek.\n");
}

#[test]
fn missing_operand_diagnostic_and_status() {
    // vim xxd: "xxd: nosuch: No such file or directory" with status 2
    // (#1950 item 10; the reason string is this platform's strerror).
    let (r, out, err) = run(&["nosuch"], "");
    assert_eq!(r, 2);
    assert!(out.is_empty());
    assert!(err.starts_with("xxd: nosuch: "));
}

#[test]
fn bits_mode_dumps_binary_digits() {
    // xxd -b -c 4 (#1950 item 1).
    let (r, out, _) = run(&["-b", "-c", "4"], "hello");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 01101000 01100101 01101100 01101100  hell\n\
         00000004: 01101111                             o\n"
    );

    // -b defaults to six bytes per line (colsgiven is false).
    let (r, out, _) = run(&["-b"], "abcdefghij");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 01100001 01100010 01100011 01100100 01100101 01100110  abcdef\n\
         00000006: 01100111 01101000 01101001 01101010                    ghij\n"
    );
}

#[test]
fn little_endian_reverses_byte_order_per_group() {
    // xxd -e -c 8 (#1950 item 2): four-byte groups, byte-reversed; a
    // partial trailing group sits at its xor-computed cell.
    let (r, out, _) = run(&["-e", "-c", "8"], "abcdef");
    assert_eq!(r, 0);
    assert_eq!(out, "00000000: 64636261     6665  abcdef\n");

    let (r, out, _) = run(&["-e"], "0123456789abcdef");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 33323130 37363534 62613938 66656463  0123456789abcdef\n"
    );
}

#[test]
fn partial_little_endian_group_reserves_a_full_cell() {
    let (rc, out, _) = run(&["-e", "-c", "5"], "abcdefg");
    assert_eq!(rc, 0);
    assert_eq!(
        out,
        "00000000: 64636261       65  abcde\n00000005:     6766           fg\n"
    );
}

#[test]
fn autoskip_collapses_zero_lines() {
    // xxd -a (#1950 item 3). Oracle captures: runs of two zero lines
    // print in full; three or more mid-stream collapse to the first
    // line plus '*'; at end of input the flush shows the tail line
    // instead of the star — except the three-line run, which the
    // xxdline flush prints in full (probed quirk).
    let z = "\0".repeat(16);
    let zeros32 = format!("{z}{z}");
    let zeros48 = format!("{zeros32}{z}");
    let zeros64 = format!("{zeros32}{zeros32}");
    let l0 = "00000000: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
    let l1 = "00000010: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
    let l2 = "00000020: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
    let l3 = "00000030: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n";
    let ab2 = "00000020: 4142                                     AB\n";
    let ab3 = "00000030: 4142                                     AB\n";

    // run of 2 mid-stream: no star
    let (r, out, _) = run(&["-a"], &format!("{zeros32}AB"));
    assert_eq!(r, 0);
    assert_eq!(out, format!("{l0}{l1}{ab2}"));

    // run of 3 mid-stream: first line + '*'
    let (r, out, _) = run(&["-a"], &format!("{zeros48}AB"));
    assert_eq!(r, 0);
    assert_eq!(out, format!("{l0}*\n{ab3}"));

    // 2 zero lines at EOF: both print
    let (r, out, _) = run(&["-a"], &zeros32);
    assert_eq!(r, 0);
    assert_eq!(out, format!("{l0}{l1}"));

    // 3 zero lines at EOF: the flush prints all three (quirk)
    let (r, out, _) = run(&["-a"], &zeros48);
    assert_eq!(r, 0);
    assert_eq!(out, format!("{l0}{l1}{l2}"));

    // 4 zero lines at EOF: first line, '*', last line
    let (r, out, _) = run(&["-a"], &zeros64);
    assert_eq!(r, 0);
    assert_eq!(out, format!("{l0}*\n{l3}"));
}

#[test]
fn version_flag_answers_on_stderr_with_rc_zero() {
    // xxd -v (#1950 item 4): the version line goes to stderr, rc 0.
    let (r, out, err) = run(&["-v"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert_eq!(err, "xxd 2026-06-16 by Juergen Weigert et al.\n");
}

#[test]
fn cols_and_group_edge_faces() {
    // -c 0 and non-numeric -c re-default to the type default, rc 0
    // (#1950 item 6).
    let (r, out, _) = run(&["-c", "0"], "hello");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 6865 6c6c 6f                             hello\n"
    );
    let (r, out, _) = run(&["-c", "x"], "hello");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 6865 6c6c 6f                             hello\n"
    );

    // Over the COLS limit is a usage error, rc 1.
    let (r, _, err) = run(&["-c", "257"], "hello");
    assert_eq!(r, 1);
    assert_eq!(err, "xxd: invalid number of columns (max. 256).\n");

    // -g 0 clamps to the line width (no visible grouping); -g 1
    // separates every byte (#1950 item 7).
    let (r, out, _) = run(&["-g", "0"], "hello world");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 68656c6c6f20776f726c64            hello world\n"
    );
    let (r, out, _) = run(&["-g", "1"], "hello");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 68 65 6c 6c 6f                                   hello\n"
    );

    // -e -g 3 is not a power of two: rc 1.
    let (r, _, err) = run(&["-e", "-g", "3"], "hello");
    assert_eq!(r, 1);
    assert_eq!(
        err,
        "xxd: number of octets per group must be a power of 2 with -e.\n"
    );
}

#[test]
fn upper_case_keeps_the_address_lower() {
    // -u upper-cases the data face only (#1950 item 8); the address
    // column and the include prefix follow the oracle (-i -u prints
    // 0X68 with the prefix upper-cased, the address never).
    let (r, out, _) = run(&["-u", "-o", "170"], "hi");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "000000aa: 6869                                     hi\n"
    );

    let sc = ScratchCtx::new("xxd-upper");
    std::fs::write(sc.path("f"), b"hi").unwrap();
    let ctx = sc.ctx();
    let mut io = MemIo::new("");
    let args = vec![
        OsString::from("-i"),
        OsString::from("-u"),
        OsString::from("f"),
    ];
    assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    assert_eq!(
        io.out(),
        "unsigned char f[] = {\n  0X68, 0X69\n};\nunsigned int f_len = 2;\n"
    );
}

#[test]
fn decimal_offsets_render_decimal_addresses() {
    // -d renders the address in decimal (xx39 face).
    let (r, out, _) = run(&["-d"], "hi");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000000: 6869                                     hi\n"
    );
    let (r, out, _) = run(&["-d", "-o", "170"], "hi");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000170: 6869                                     hi\n"
    );

    // Vim 9.2.1417 prints decimal offsets as unsigned longs.
    for offset in ["-1", "18446744073709551615", "18446744073709551616"] {
        let (r, out, _) = run(&["-d", "-o", offset], "hi");
        assert_eq!(
            (r, out.as_str()),
            (
                0,
                "18446744073709551615: 6869                                     hi\n"
            ),
            "{offset}"
        );
    }
    let (r, out, _) = run(&["-d", "-o", "9223372036854775808"], "hi");
    assert_eq!(
        (r, out.as_str()),
        (
            0,
            "9223372036854775808: 6869                                     hi\n"
        )
    );
}

#[test]
fn reverse_fills_address_gaps_with_zeroes() {
    // xxd -r (#1950 item 9): a jump between line positions zero-fills.
    let (r, out, _) = run(&["-r"], "00000000: 4142\n00000004: 43\n");
    assert_eq!(r, 0);
    assert_eq!(out, "AB\0\0C");

    // -r -s N shifts the base: the leading gap is zero-filled too.
    let (r, out, _) = run(&["-r", "-s", "4"], "00000000: 4142\n");
    assert_eq!(r, 0);
    assert_eq!(out, "\0\0\0\0AB");

    // A backwards address is a rewind, not a refusal: on the fresh
    // regular file a `>` redirect gives (the gate's .out face too), the
    // oracle fseeks its output back and overwrites in place, rc 0.
    let (r, out, err) = run(&["-r"], "00000004: 41\n00000000: 42\n");
    assert_eq!(r, 0);
    assert_eq!(out, "B\0\0\0A");
    assert_eq!(err, "");

    // The same rewind after a garbage line that spelled a hex address:
    // "garbage" parses as address 0xa, "here" leaves 0xba there, and
    // the real first line then rewinds to 0.
    let (r, bytes, _) = run_bytes(
        &["-r"],
        "garbage here\n00000000: 4142 43  hello\n   \n00000002: xxxx\n",
    );
    assert_eq!(
        (r, bytes.as_slice()),
        (0, b"ABC\0\0\0\0\0\0\0\xba".as_slice())
    );

    // A seek past the last write never extends the output.
    let (r, out, _) = run(&["-r"], "00000064: zz\n");
    assert_eq!((r, out.as_str()), (0, ""));

    // An address above LONG_MAX is a negative offset: the fseek fails
    // and the fallback cannot go before the start — rc 5, nothing out.
    let (r, out, err) = run(&["-r"], "fffffffffffffff0: 41\n");
    assert_eq!(r, 5);
    assert_eq!(out, "");
    assert_eq!(err, "xxd: Sorry, cannot seek backwards.\n");

    // An all-hex ASCII gutter is line garbage, not data (xx35 face).
    let (r, out, _) = run(
        &["-r"],
        "00000000: 4142 4344  4142 4344 4546 4748  ABCDEFGH\n",
    );
    assert_eq!(r, 0);
    assert_eq!(out, "ABCD");

    // -e cannot revert, rc 255.
    let (r, _, err) = run(&["-e", "-r"], "00000000: 4142\n");
    assert_eq!(r, 255);
    assert_eq!(err, "xxd: Sorry, cannot revert this type of hexdump\n");
}

#[test]
fn output_operand_receives_the_dump() {
    // xxd f out writes the dump into out for every dump type, not just
    // -r (#1950 item 11).
    let sc = ScratchCtx::new("xxd-outfile");
    std::fs::write(sc.path("f"), b"hi").unwrap();
    let ctx = sc.ctx();
    let mut io = MemIo::new("");
    let args = vec![OsString::from("f"), OsString::from("o.txt")];
    assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    assert!(io.out().is_empty());
    assert_eq!(
        std::fs::read_to_string(sc.path("o.txt")).unwrap(),
        "00000000: 6869                                     hi\n"
    );
}

#[test]
fn operand_stops_the_option_scan() {
    // vim xxd stops the scan at the first operand, so a later
    // option-looking token is the outfile operand.
    let sc = ScratchCtx::new("xxd-scan");
    std::fs::write(sc.path("f"), b"hi").unwrap();
    let ctx = sc.ctx();
    let mut io = MemIo::new("");
    let args = vec![OsString::from("f"), OsString::from("-u")];
    assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    // The dump went to the file literally named "-u", unmodified face.
    assert_eq!(
        std::fs::read_to_string(sc.path("-u")).unwrap(),
        "00000000: 6869                                     hi\n"
    );
}

#[test]
fn offset_hex_and_wrap_faces() {
    // -o parses strtoul base 0 (xx24 face).
    let (r, out, _) = run(&["-o", "0x10", "-l", "4"], "hello world");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "00000010: 6865 6c6c                                hell\n"
    );

    // -o -5 wraps like strtoul's unsigned negation.
    let (r, out, _) = run(&["-o", "-5"], "hi");
    assert_eq!(r, 0);
    assert_eq!(
        out,
        "fffffffffffffffb: 6869                                     hi\n"
    );
}

#[test]
fn c7_spacing_matches_the_fixed_width_cell_model() {
    // Odd column counts keep the fixed-width data area (xx44 face).
    let (r, out, _) = run(&["-c", "7"], "hello");
    assert_eq!(r, 0);
    assert_eq!(out, "00000000: 6865 6c6c 6f       hello\n");
}

#[test]
fn reverse_patches_the_outfile_in_place() {
    // xxd -r HEX OUTFILE is the patch form: the outfile is a real
    // file, so an address gap seeks over the bytes already there and a
    // backwards address rewinds and overwrites. Captures with a new
    // outfile and with one holding eight bytes beforehand.
    let sc = ScratchCtx::new("xxd-rev-outfile");
    let ctx = sc.ctx();
    let revert = |hex: &str, args: &[&str]| -> (u32, Vec<u8>, String) {
        std::fs::write(sc.path("hex"), hex).unwrap();
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = xxd_cmd(&owned, &mut io.split(), &ctx).unwrap();
        let err = io.err();
        (r, io.output, err)
    };
    let outfile = || std::fs::read(sc.path("f.bin")).unwrap();

    // A forward gap is NUL holes in a new file, and leaves the bytes of
    // an existing one alone.
    let _ = std::fs::remove_file(sc.path("f.bin"));
    assert_eq!(revert("00000004: 4142\n", &["-r", "hex", "f.bin"]).0, 0);
    assert_eq!(outfile(), b"\0\0\0\0AB");
    std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
    assert_eq!(revert("00000004: 4142\n", &["-r", "hex", "f.bin"]).0, 0);
    assert_eq!(outfile(), b"xxxxABxx");
    std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
    assert_eq!(
        revert("00000000: 4142\n00000004: 4344\n", &["-r", "hex", "f.bin"]).0,
        0
    );
    assert_eq!(outfile(), b"ABxxCDxx");

    // A backwards address rewinds and overwrites, rc 0.
    let _ = std::fs::remove_file(sc.path("f.bin"));
    assert_eq!(
        revert("00000004: 41\n00000000: 42\n", &["-r", "hex", "f.bin"]).0,
        0
    );
    assert_eq!(outfile(), b"B\0\0\0A");
    std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
    assert_eq!(
        revert("00000004: 41\n00000000: 42\n", &["-r", "hex", "f.bin"]).0,
        0
    );
    assert_eq!(outfile(), b"BxxxAxxx");

    // Past the old size the file grows, with a hole before the write.
    std::fs::write(sc.path("f.bin"), b"xxxxxxxx").unwrap();
    revert(
        "garbage here\n00000000: 4142 43  hello\n   \n00000002: xxxx\n",
        &["-r", "hex", "f.bin"],
    );
    assert_eq!(outfile(), b"ABCxxxxx\0\0\xba");

    // Nothing decoded leaves the outfile exactly as it was.
    assert_eq!(revert("", &["-r", "hex", "f.bin"]).0, 0);
    assert_eq!(revert("00000064: zz\n", &["-r", "hex", "f.bin"]).0, 0);
    assert_eq!(outfile(), b"ABCxxxxx\0\0\xba");

    // A byte in the middle of a longer file is replaced and nothing else.
    std::fs::write(sc.path("f.bin"), b"ABCDEF").unwrap();
    assert_eq!(revert("00000001: 7a7a\n", &["-r", "hex", "f.bin"]).0, 0);
    assert_eq!(outfile(), b"AzzDEF");

    // Past the old size the outfile grows to the last byte written.
    assert_eq!(revert("00000005: 4142\n", &["-r", "hex", "f.bin"]).0, 0);
    assert_eq!(outfile(), b"AzzDEAB");

    // -s -N shifts the patch base below zero: the fseek to -4 fails
    // and the fallback cannot go backwards — rc 5, the outfile as it was.
    std::fs::write(sc.path("f.bin"), b"ABCDEF").unwrap();
    let (r, _, err) = revert("00000000: 4142\n", &["-r", "-s", "-4", "hex", "f.bin"]);
    assert_eq!(
        (r, err.as_str()),
        (5, "xxd: Sorry, cannot seek backwards.\n")
    );
    assert_eq!(outfile(), b"ABCDEF");

    // An outfile that cannot be opened is exit 3.
    let (r, _, err) = revert("00000000: 4142\n", &["-r", "hex", "nosuchdir/out"]);
    assert_eq!(r, 3);
    assert!(err.starts_with("xxd: nosuchdir/out: "), "{err}");
}

#[test]
fn reverse_on_a_terminal_streams_and_cannot_rewind() {
    // stdout isatty: fseek fails, so a forward gap is NUL-padded and a
    // backwards address ends the revert after the decoded prefix, rc 5
    // — the oracle's non-seekable (pipe) face.
    let sc = ScratchCtx::new("xxd-rev-tty");
    let host = winux_core::host::MapHost {
        stdio: winux_core::StdioMeta::with_tty([false, true, false]),
        ..winux_core::host::MapHost::default()
    };
    let ctx = Ctx::with_host(sc.dir.clone(), &sc.env, &host);
    let args = vec![OsString::from("-r")];

    let mut io = MemIo::new("00000004: 41\n00000000: 42\n");
    assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 5);
    assert_eq!(io.output, b"\0\0\0\0A");
    assert_eq!(io.err(), "xxd: Sorry, cannot seek backwards.\n");

    let mut io = MemIo::new("00000000: 4142\n00000004: 43\n");
    assert_eq!(xxd_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    assert_eq!(io.output, b"AB\0\0C");

    let mut io = MemIo::new("00000000: 4142\n");
    let rev = vec![
        OsString::from("-r"),
        OsString::from("-s"),
        OsString::from("4"),
    ];
    assert_eq!(xxd_cmd(&rev, &mut io.split(), &ctx).unwrap(), 0);
    assert_eq!(io.output, b"\0\0\0\0AB");
}

#[test]
fn seek_relative_backwards_cannot_reach() {
    // -s +-N is fseek(fp, -N, SEEK_CUR) on an input still at position
    // 0: N > 0 is never reached and the read fallback meets EOF at
    // once — "Sorry, cannot seek.", rc 4. The sign spellings around it
    // are checked below with non-seekable stdin.
    assert_eq!(
        run(&["-s", "+-5"], "hello world"),
        (4, String::new(), "xxd: Sorry, cannot seek.\n".to_string())
    );
    assert_eq!(run(&["-s+-5"], "hello world").0, 4);
    assert_eq!(run(&["-s", "+-0"], "hello").0, 4);
    assert_eq!(run(&["-s", "+-x"], "hello").0, 4);
    assert_eq!(
        run(&["-s", "++5"], "hello world").1,
        "00000005: 2077 6f72 6c64                            world\n"
    );
    assert_eq!(run(&["-s", "-+5"], "hello world").0, 4);
}

#[test]
fn cols_and_group_are_int_typed() {
    // xxd.c keeps -c and -g in an int: the long strtol result is cut to
    // 32 bits. 2^32 + 16 is sixteen columns, 2^32 + 8 is eight, 2^32
    // alone (and the LONG_MIN of a negative overflow) arrive as 0 and
    // re-default, LONG_MAX arrives as -1 and 2^31 as INT_MIN: both are
    // the column error, and so is any negative count.
    let input = "hello world 0123456789abcdef";
    let sixteen = "00000000: 6865 6c6c 6f20 776f 726c 6420 3031 3233  hello world 0123\n\
                   00000010: 3435 3637 3839 6162 6364 6566            456789abcdef\n";
    for cols in [
        "4294967312",
        "-4294967280",
        "4294967296",
        "-4294967296",
        "-99999999999999999999",
    ] {
        let (r, out, _) = run(&["-c", cols], input);
        assert_eq!((r, out.as_str()), (0, sixteen), "-c {cols}");
    }
    assert_eq!(
        run(&["-c", "8589934600"], input).1,
        "00000000: 6865 6c6c 6f20 776f  hello wo\n\
         00000008: 726c 6420 3031 3233  rld 0123\n\
         00000010: 3435 3637 3839 6162  456789ab\n\
         00000018: 6364 6566            cdef\n"
    );
    let column_error = (
        1,
        String::new(),
        "xxd: invalid number of columns (max. 256).\n".to_string(),
    );
    for cols in [
        "2147483648",
        "2147483664",
        "-2147483649",
        "99999999999999999999",
        "-3",
    ] {
        assert_eq!(run(&["-c", cols], input), column_error, "-c {cols}");
    }

    // The same cut applies to -g: 2^32 + N groups N bytes, a negative
    // result re-defaults like the -1 sentinel, and a huge positive one
    // clamps to the line width.
    let two = sixteen;
    for group in ["4294967298", "-4294967294"] {
        assert_eq!(run(&["-g", group], input).1, two, "-g {group}");
    }
    assert_eq!(
        run(&["-g", "4294967300"], input).1,
        "00000000: 68656c6c 6f20776f 726c6420 30313233  hello world 0123\n\
         00000010: 34353637 38396162 63646566           456789abcdef\n"
    );
    let whole_line = "00000000: 68656c6c6f20776f726c642030313233  hello world 0123\n\
                      00000010: 343536373839616263646566          456789abcdef\n";
    for group in ["4294967312", "-2147483649"] {
        assert_eq!(run(&["-g", group], input).1, whole_line, "-g {group}");
    }
    for group in ["2147483648", "99999999999999999999"] {
        assert_eq!(run(&["-g", group], input).1, two, "-g {group}");
    }
}

// ---- #2204 review follow-up: driver-face pins for the 1.x spellings and
// the GNU answers the ababa4fc body got wrong. Every expected value is
// a byte capture of the gate oracle for the same argv.

#[test]
fn long_abbreviations_match_vims_two_char_reading() {
    // `--rev`/`--pl`/`--up`/`--in` are -r/-p/-u/-i in vim's scan; the
    // single-letter value forms are -c/-g/-l/-s/-o/-n.
    let (r, out, _) = run(&["--rev"], "00000000: 4142\n");
    assert_eq!((r, out.as_str()), (0, "AB"));

    let (r, out, _) = run(&["--pl"], "hello");
    assert_eq!((r, out.as_str()), (0, "68656c6c6f\n"));

    let (r, out, _) = run(&["--up"], "hello");
    assert_eq!(
        (r, out.as_str()),
        (
            0,
            "00000000: 6865 6C6C 6F                             hello\n"
        )
    );

    let (r, out, _) = run(&["--in"], "hi");
    assert_eq!((r, out.as_str()), (0, "  0x68, 0x69\n"));

    let (r, out, _) = run(&["--c", "8"], "hello world 0123456789abcdef");
    assert_eq!(
        (r, out.as_str()),
        (
            0,
            "00000000: 6865 6c6c 6f20 776f  hello wo\n\
             00000008: 726c 6420 3031 3233  rld 0123\n\
             00000010: 3435 3637 3839 6162  456789ab\n\
             00000018: 6364 6566            cdef\n"
        )
    );

    let (r, out, _) = run(&["--g", "4"], "hello world 0123456789abcdef");
    assert_eq!(
        (r, out.as_str()),
        (
            0,
            "00000000: 68656c6c 6f20776f 726c6420 30313233  hello world 0123\n\
             00000010: 34353637 38396162 63646566           456789abcdef\n"
        )
    );

    let (r, out, _) = run(&["--l", "4"], "hello world 0123456789abcdef");
    assert_eq!(
        (r, out.as_str()),
        (
            0,
            "00000000: 6865 6c6c                                hell\n"
        )
    );

    let (r, out, _) = run(&["--s", "4"], "hello world 0123456789abcdef");
    assert_eq!(
        (r, out.as_str()),
        (
            0,
            "00000004: 6f20 776f 726c 6420 3031 3233 3435 3637  o world 01234567\n\
             00000014: 3839 6162 6364 6566                      89abcdef\n"
        )
    );

    let (r, out, _) = run(&["--o", "4"], "hi");
    assert_eq!(
        (r, out.as_str()),
        (0, "00000004: 6869                                     hi\n")
    );

    let (r, out, _) = run(&["-i", "--n", "x"], "hi");
    assert_eq!(
        (r, out.as_str()),
        (
            0,
            "unsigned char x[] = {\n  0x68, 0x69\n};\nunsigned int x_len = 2;\n"
        )
    );

    // Multi-character prefixes of the valued spellings are NOT vim
    // readings (`--co 8` is `-c o 8`, not cols); the product dispatcher
    // expands them for the 1.x face only.
    let (r, _, err) = run(&["--co", "8"], "hello");
    assert_eq!(r, 1);
    assert!(err.starts_with("xxd: unrecognized option '--co'"), "{err}");
}

#[test]
fn version_family_answers_with_the_oracle_line() {
    // --ver, --v and the inline `--version=x` all read as -v in vim.
    // (`--verbose` is NOT one of them on any WinuxCmd face: the 1.x
    // table rejected it as unrecognized and that base answer stands.)
    for args in [
        &["--ver"][..],
        &["--v"][..],
        &["--version=x"][..],
        &["--version"][..],
    ] {
        let (r, out, err) = run(args, "hello");
        assert_eq!(r, 0, "{args:?}");
        assert!(out.is_empty(), "{args:?}");
        assert_eq!(
            err, "xxd 2026-06-16 by Juergen Weigert et al.\n",
            "{args:?}"
        );
    }
}

#[test]
fn non_sole_help_and_help_equals_are_usage_errors() {
    // `--help f`, `--help --version`: vim's -h usage block, rc 1.
    for args in [
        &["--help", "f"][..],
        &["--help", "--version"][..],
        &["--help=x"][..],
        &["--help="][..],
    ] {
        let (r, out, err) = run(args, "hello");
        assert_eq!(r, 1, "{args:?}");
        assert!(out.is_empty(), "{args:?}");
        assert!(
            err.starts_with("Usage:\n       xxd [options] [infile [outfile]]\n"),
            "{args:?}"
        );
        assert_eq!(err.len(), 1439, "{args:?}");
    }
    // The sole --help keeps status 0 for the gate's win row xx52.
    let (r, out, err) = run(&["--help"], "");
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert_eq!(err.len(), 1439);
}

#[test]
fn malformed_inline_long_values_are_usage_errors() {
    // GNU reads `--opt=value` as a two-char match with strtol: a value
    // whose digits do not parse leaves 0, which fails the range checks
    // (--cols=x, --cols=8x, --cols=0, --cols=, --cols=+8, --cols=0x8,
    // --group=x, --offset=x, --seek=x, --len=x, --len=4x). All answer
    // the oracle's usage block, rc 1, empty stdout.
    for args in [
        &["--cols=x"][..],
        &["--cols=8x"][..],
        &["--cols=0"][..],
        &["--cols="][..],
        &["--cols=+8"][..],
        &["--cols=0x8"][..],
        &["--cols=0x10"][..],
        &["--group=x"][..],
        &["--group=0x2"][..],
        &["--offset=x"][..],
        &["--offset=+5"][..],
        &["--seek=x"][..],
        &["--seek=+5"][..],
        &["--len=x"][..],
        &["--len=4x"][..],
        &["--len="][..],
    ] {
        let (r, out, err) = run(args, "hello world");
        assert_eq!(r, 1, "{args:?}");
        assert!(out.is_empty(), "{args:?}");
        assert_eq!(err.len(), 1439, "{args:?}: {err:.40}");
        assert!(err.starts_with("Usage:\n"), "{args:?}");
    }
    // A valid inline decimal keeps the 1.x reading: --cols=010 is ten
    // columns (not strtol octal 8), and --cols=999 is the oracle's
    // max-columns error with its wording.
    let (r, out, _) = run(&["--cols=010"], "hello world 0123456789abcdef");
    assert_eq!(r, 0);
    assert!(
        out.starts_with("00000000: 6865 6c6c 6f20 776f 726c  hello worl\n"),
        "{out}"
    );
    // Ten columns: the 49-char line wraps after ten bytes, three lines.
    assert_eq!(out.lines().count(), 3);
    let (r, _, err) = run(&["--cols=999"], "hello");
    assert_eq!(r, 1);
    assert_eq!(err, "xxd: invalid number of columns (max. 256).\n");
}
