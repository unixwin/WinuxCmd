use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

type Cmd = fn(&[OsString], &mut Io, &Ctx) -> CmdResult;

struct Out {
    rc: u32,
    out: Vec<u8>,
    err: String,
}

fn run_bytes(sc: &ScratchCtx, cmd: Cmd, args: &[&str], stdin: &[u8]) -> Out {
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    let mut io = MemIo::new("");
    io.input = std::io::Cursor::new(stdin.to_vec());
    let rc = {
        let mut sio = io.split();
        cmd(&owned, &mut sio, &sc.ctx()).unwrap()
    };
    Out {
        rc,
        out: io.output.clone(),
        err: io.err(),
    }
}

fn d2u(args: &[&str], stdin: &[u8]) -> Out {
    let sc = ScratchCtx::new("d2u-stdin");
    run_bytes(&sc, dos2unix_cmd, args, stdin)
}

fn u2d(args: &[&str], stdin: &[u8]) -> Out {
    let sc = ScratchCtx::new("u2d-stdin");
    run_bytes(&sc, unix2dos_cmd, args, stdin)
}

#[test]
fn stdin_conversions_match_the_oracle() {
    let o = d2u(&[], b"a\r\nb\r\n");
    assert_eq!(
        (o.rc, o.out.as_slice(), o.err.as_str()),
        (0, &b"a\nb\n"[..], "")
    );
    let o = d2u(&["-v"], b"a\r\nb\r\n");
    assert_eq!(o.err, "dos2unix: Converted 2 out of 2 line breaks.\n");
    assert_eq!(d2u(&["-e"], b"a\r\nb\r\nc").out, b"a\nb\nc\n");
    assert_eq!(d2u(&["-l"], b"a\r\nb\r\n").out, b"a\n\nb\n\n");
    assert_eq!(d2u(&[], b"a\rb\r\nc\n").out, b"a\rb\nc\n");
    let o = d2u(&["-c", "mac", "-v"], b"a\rb\r\nc\n");
    assert_eq!(o.out, b"a\nb\r\nc\n");
    assert_eq!(o.err, "dos2unix: Converted 1 out of 3 line breaks.\n");
    assert_eq!(d2u(&["-l", "-c", "mac"], b"a\rb\r").out, b"a\n\nb\n\n");
    assert_eq!(d2u(&[], b"a\r\r\n").out, b"a\r\n");
    let o = u2d(&["-v"], b"a\nb\r\nc\n");
    assert_eq!(o.out, b"a\r\nb\r\nc\r\n");
    assert_eq!(o.err, "unix2dos: Converted 2 out of 3 line breaks.\n");
    let o = u2d(&["-e", "-v"], b"a\nb\r\nc");
    assert_eq!(o.out, b"a\r\nb\r\nc\r\n");
    assert_eq!(
        o.err,
        "unix2dos: Added line break to last line.\nunix2dos: Converted 1 out of 2 line breaks.\n"
    );
    assert_eq!(u2d(&["-l"], b"a\nb\r\nc\n").out, b"a\r\n\r\nb\r\nc\r\n\r\n");
    assert_eq!(
        u2d(&["-c", "mac"], b"a\nb\r\nc\rd\n").out,
        b"a\rb\r\nc\rd\r"
    );
    assert_eq!(u2d(&["-l", "-c", "mac"], b"a\nb\n").out, b"a\r\rb\r\r");
    assert_eq!(u2d(&[], b"a\r").out, b"a\r");
    let o = d2u(&["-v"], b"x");
    assert_eq!(
        (o.out.as_slice(), o.err.as_str()),
        (&b"x"[..], "dos2unix: Converted 0 out of 0 line breaks.\n")
    );
}

#[test]
fn binary_input_is_skipped_after_partial_output() {
    let o = d2u(&[], b"abc\x01");
    assert_eq!(o.rc, 1);
    assert_eq!(o.out, b"ab");
    assert_eq!(
        o.err,
        "dos2unix: Binary symbol 0x01 found at line 1\ndos2unix: Skipping binary file stdin\n"
    );
    let o = d2u(&["-q"], b"a\x01b\r\n");
    assert_eq!((o.rc, o.err.as_str()), (0, ""));
    assert_eq!(d2u(&["-f"], b"a\x01b\r\n").out, b"a\x01b\n");
    let o = u2d(&[], b"ab\nc\x01");
    assert_eq!(o.out, b"ab\r\nc");
    assert!(o
        .err
        .starts_with("unix2dos: Binary symbol 0x01 found at line 2\n"));
    // Upstream 7.5.4 reads EOF as a binary symbol on an empty input.
    let o = d2u(&[], b"");
    assert_eq!(o.rc, 1);
    assert_eq!(
        o.err,
        "dos2unix: Binary symbol 0xFFFFFFFF found at line 1\ndos2unix: Skipping binary file stdin\n"
    );
    let o = u2d(&["-v"], b"");
    assert_eq!(
        (o.rc, o.err.as_str()),
        (0, "unix2dos: Converted 0 out of 0 line breaks.\n")
    );
}

#[test]
fn byte_order_marks() {
    assert_eq!(d2u(&[], b"\xef\xbb\xbfa\r\n").out, b"a\n");
    let o = d2u(&["-v", "-b"], b"\xef\xbb\xbfa\r\n");
    assert_eq!(o.out, b"\xef\xbb\xbfa\n");
    assert_eq!(
        o.err,
        "dos2unix: Input file stdin has UTF-8 BOM.\ndos2unix: Writing UTF-8 BOM.\n\
         dos2unix: Converted 1 out of 1 line breaks.\n"
    );
    assert_eq!(d2u(&["-m"], b"a\r\n").out, b"\xef\xbb\xbfa\n");
    assert_eq!(d2u(&["-r", "-b", "-m"], b"a\r\n").out, b"\xef\xbb\xbfa\n");
    assert_eq!(u2d(&[], b"\xef\xbb\xbfa\n").out, b"\xef\xbb\xbfa\r\n");
    assert_eq!(u2d(&["-r"], b"\xef\xbb\xbfa\n").out, b"a\r\n");
}

#[test]
fn utf16_input() {
    let o = d2u(&["-v"], b"\xff\xfea\x00\r\x00\n\x00");
    assert_eq!(o.out, b"a\n");
    assert_eq!(
        o.err,
        "dos2unix: Input file stdin has UTF-16LE BOM.\ndos2unix: Converted 1 out of 1 line breaks.\n"
    );
    assert_eq!(
        d2u(&["-u"], b"\xff\xfea\x00\r\x00\n\x00").out,
        b"a\x00\n\x00"
    );
    assert_eq!(
        d2u(&["-b"], b"\xff\xfea\x00\r\x00\n\x00").out,
        b"\xef\xbb\xbfa\n"
    );
    assert_eq!(
        d2u(&["-u", "-m"], b"\xff\xfea\x00\r\x00\n\x00").out,
        b"\xff\xfea\x00\n\x00"
    );
    assert_eq!(d2u(&[], b"\xfe\xff\x00a\x00\r\x00\n").out, b"a\n");
    let o = d2u(&["-ul", "-v"], b"a\x00\r\x00\n\x00");
    assert_eq!(o.out, b"a\n");
    assert_eq!(
        o.err,
        "dos2unix: Assuming UTF-16LE encoding.\ndos2unix: Converted 1 out of 1 line breaks.\n"
    );
    assert_eq!(d2u(&["-ub"], b"\x00a\x00\r\x00\n").out, b"a\n");
    assert_eq!(
        u2d(&["-ul", "-u"], b"a\x00\n\x00").out,
        b"\xff\xfea\x00\r\x00\n\x00"
    );
    // A surrogate pair decodes to one UTF-8 character.
    assert_eq!(
        d2u(&[], b"\xff\xfe=\xd8\x00\xde\r\x00\n\x00").out,
        "\u{1f600}\n".as_bytes()
    );
    let o = d2u(&["-v"], b"\xff\xfe=\xd8a\x00\r\x00\n\x00");
    assert_eq!((o.rc, o.out.as_slice()), (0, &b""[..]));
    assert_eq!(
        o.err,
        "dos2unix: Input file stdin has UTF-16LE BOM.\n\
         dos2unix: error: Invalid surrogate pair. Missing low surrogate.\n\
         dos2unix: Skipping UTF-16 file stdin, an UTF-16 conversion error occurred on line 1.\n"
    );
    // An odd trailing byte and a dangling lead surrogate are dropped.
    assert_eq!(d2u(&[], b"\xff\xfea\x00b").out, b"a");
    assert_eq!(d2u(&[], b"\xff\xfea\x00\x3d\xd8").out, b"a");
    let o = d2u(&["-v"], b"\xff\xfea\x00\x01\x00");
    assert!(o
        .err
        .contains("dos2unix: Binary symbol 0x0001 found at line 1\n"));
}

#[test]
fn code_pages() {
    let o = d2u(&["-437"], b"a\xe9b\r\n");
    assert_eq!(o.out, b"a.b\n");
    assert_eq!(o.err, "dos2unix: using code page 437.\n");
    assert_eq!(d2u(&["-7"], b"a\xe9b\r\n").out, b"a b\n");
    assert_eq!(d2u(&["-c", "7bit"], b"a\xe9b\r\n").out, b"a b\n");
    let o = u2d(&["-1252", "-v"], b"a\xe9b\n");
    assert_eq!(o.out, b"a\xe9b\r\n");
    assert_eq!(
        o.err,
        "unix2dos: using code page 1252.\nunix2dos: Converted 1 out of 1 line breaks.\n"
    );
    // A UTF-8 BOM switches the table off but the notice still prints.
    let o = d2u(&["-437", "-v"], b"\xef\xbb\xbfa\xe9\r\n");
    assert_eq!(o.out, b"a\xe9\n");
    assert!(o.err.contains("dos2unix: using code page 437.\n"));
    assert_eq!(tables::D2U_437[0x80], 0xc7);
    assert_eq!(tables::U2D_437[0xe9], 0x82);
}

#[test]
fn info_mode() {
    assert_eq!(
        d2u(&["-i"], b"a\r\nb\r\nc\nd\re").out,
        b"       2       1       1  no_bom    text  \n"
    );
    assert_eq!(
        d2u(&["-idumbte"], b"a\r\nb\r\nc\nd\re").out,
        b"       2       1       1  no_bom    text   noeol \n"
    );
    assert_eq!(
        d2u(&["-ih"], b"a\r\nb\r\nc\nd\re").out,
        b"     DOS    UNIX     MAC  BOM       TXTBIN\n       2       1       1  no_bom    text  \n"
    );
    assert_eq!(d2u(&["-ic"], b"a\r\nb\r\n").out, b"\n");
    assert_eq!(d2u(&["-ic"], b"a\nb\n").out, b"");
    assert_eq!(u2d(&["-ic"], b"a\nb\n").out, b"\n");
    assert_eq!(d2u(&["-it"], b"a\x01b\r\n").out, b"  binary\n");
    assert_eq!(
        d2u(&["-ib"], b"\xff\xfea\x00\r\x00\n\x00").out,
        b"  UTF-16LE\n"
    );
    assert_eq!(
        d2u(&["-i0"], b"a\r\n").out,
        b"       1       0       0  no_bom    text  \0"
    );
    assert_eq!(
        d2u(&["-e", "-i"], b"a\r\n").out,
        b"       1       0       0  no_bom    text   dos   \n"
    );
    assert_eq!(d2u(&["-ieh"], b"a\r\n").out, b" LASTLN\n dos   \n");
    assert_eq!(d2u(&["-ice"], b"a\r\nb").out, b" noeol \n");
    assert_eq!(d2u(&["-ic", "-e"], b"a\nb").out, b"\n");
    assert_eq!(d2u(&["-ic", "-f"], b"a\x01\r\n").out, b"\n");
    assert_eq!(d2u(&["-ic"], b"a\x01\r\n").out, b"");
    assert_eq!(
        d2u(&["-i", "-ul"], b"a\x00\r\x00\n\x00").out,
        b"       1       0       0  no_bom    text  \n"
    );
    let o = d2u(&["-ix"], b"");
    assert_eq!(
        (o.rc, o.err.as_str()),
        (1, "dos2unix: wrong flag 'x' for option -i or --info\n")
    );
}

#[test]
fn option_errors_and_texts() {
    let sc = ScratchCtx::new("d2u-help-texts");
    let ctx = sc.ctx();
    let o = d2u(&["--bogus"], b"");
    assert_eq!(o.rc, 1);
    assert_eq!(
        String::from_utf8(o.out).unwrap(),
        usage_text(&ctx, "dos2unix", Family::Dos2Unix)
    );
    // No abbreviations: --verb is a wrong option, `-` too.
    assert_eq!(d2u(&["--verb"], b"").rc, 1);
    assert_eq!(d2u(&["-"], b"").rc, 1);
    let o = d2u(&["-c"], b"");
    assert_eq!(
        (o.rc, o.err.as_str()),
        (1, "dos2unix: option '-c' requires an argument\n")
    );
    let o = d2u(&["-c", "bogus"], b"");
    assert_eq!(
        (o.rc, o.err.as_str()),
        (1, "dos2unix: invalid bogus conversion mode specified\n")
    );
    let o = d2u(&["-c", "-v"], b"");
    assert_eq!(o.err, "dos2unix: invalid -v conversion mode specified\n");
    let o = d2u(&["-n", "a", "-o"], b"");
    assert_eq!(
        (o.rc, o.err.as_str()),
        (
            1,
            "dos2unix: target of file a not specified in new-file mode\n"
        )
    );
    let o = d2u(&["-h", "--bogus"], b"");
    assert_eq!(o.rc, 0);
    let o = d2u(&["--bogus", "-h"], b"");
    assert_eq!(o.rc, 1);
    let help = String::from_utf8(d2u(&["--help"], b"").out).unwrap();
    assert!(help.starts_with(
        "Usage: dos2unix [options] [file ...] [-n infile outfile ...]\n --allow-chown"
    ));
    assert!(help.contains(" -r, --remove-bom      remove Byte Order Mark (default)\n"));
    assert!(help.ends_with(" -V, --version         display version number\n"));
    let uhelp = String::from_utf8(u2d(&["-h"], b"").out).unwrap();
    assert!(uhelp.contains(" -b, --keep-bom        keep Byte Order Mark (default)\n"));
    let v = String::from_utf8(d2u(&["-V"], b"").out).unwrap();
    assert!(v.starts_with("dos2unix 7.5.4 (2026-01-30)\nWith Unicode UTF-16 support.\n"));
    assert!(v.ends_with("https://dos2unix.sourceforge.io/\n"));
    let l = String::from_utf8(u2d(&["--license"], b"").out).unwrap();
    assert!(l.starts_with(
        "Copyright (C) 2009-2025 Erwin Waterlander\nCopyright (C) 1994-1995 Benjamin Lin\n"
    ));
    // -o/-O/-n without files still convert stdin.
    assert_eq!(d2u(&["-O"], b"a\r\n").out, b"a\n");
    assert_eq!(d2u(&["-n"], b"a\r\n").out, b"a\n");
}

#[test]
fn files_in_place_new_file_and_stdout() {
    let sc = ScratchCtx::new("d2u-files");
    std::fs::write(sc.path("f"), b"one\r\ntwo\r\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["f"], b"");
    assert_eq!(
        (o.rc, o.err.as_str()),
        (0, "dos2unix: converting file f to Unix format...\n")
    );
    assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"one\ntwo\n");

    std::fs::write(sc.path("f"), b"one\r\ntwo\r\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["-v", "f"], b"");
    assert_eq!(
        o.err,
        "dos2unix: Converted 2 out of 2 line breaks.\ndos2unix: converting file f to Unix format...\n"
    );

    std::fs::write(sc.path("in"), b"one\r\ntwo\r\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["-n", "in", "out"], b"");
    assert_eq!(
        o.err,
        "dos2unix: converting file in to file out in Unix format...\n"
    );
    assert_eq!(std::fs::read(sc.path("in")).unwrap(), b"one\r\ntwo\r\n");
    assert_eq!(std::fs::read(sc.path("out")).unwrap(), b"one\ntwo\n");

    // An unpaired last -n operand is silently ignored.
    let o = run_bytes(&sc, dos2unix_cmd, &["-n", "in"], b"");
    assert_eq!((o.rc, o.err.as_str()), (0, ""));

    let o = run_bytes(&sc, dos2unix_cmd, &["-O", "in"], b"");
    assert_eq!(o.out, b"one\ntwo\n");
    assert_eq!(o.err, "dos2unix: converting file in to Unix format...\n");

    let o = run_bytes(&sc, dos2unix_cmd, &["-q", "-O", "in"], b"");
    assert_eq!((o.out.as_slice(), o.err.as_str()), (&b"one\ntwo\n"[..], ""));

    std::fs::write(sc.path("g"), b"x\r\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["in", "-q", "g"], b"");
    assert_eq!(o.err, "dos2unix: converting file in to Unix format...\n");
    assert_eq!(std::fs::read(sc.path("g")).unwrap(), b"x\n");
}

#[test]
fn missing_directory_binary_and_exit_status() {
    let sc = ScratchCtx::new("d2u-errors");
    let o = run_bytes(&sc, dos2unix_cmd, &["nofile"], b"");
    assert_eq!(o.rc, 2);
    assert_eq!(
        o.err,
        "dos2unix: nofile: No such file or directory\ndos2unix: Skipping nofile, not a regular file.\n"
    );
    let o = run_bytes(&sc, dos2unix_cmd, &["-q", "nofile"], b"");
    assert_eq!((o.rc, o.err.as_str()), (0, ""));
    std::fs::create_dir(sc.path("d")).unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["d"], b"");
    assert_eq!(
        (o.rc, o.err.as_str()),
        (0, "dos2unix: Skipping d, not a regular file.\n")
    );
    std::fs::write(sc.path("bin"), b"a\x01b\r\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["bin"], b"");
    assert_eq!(o.rc, 0);
    assert_eq!(
        o.err,
        "dos2unix: Binary symbol 0x01 found at line 1\ndos2unix: Skipping binary file bin\n"
    );
    assert_eq!(std::fs::read(sc.path("bin")).unwrap(), b"a\x01b\r\n");
    let o = run_bytes(&sc, dos2unix_cmd, &["-f", "bin"], b"");
    assert_eq!(o.err, "dos2unix: converting file bin to Unix format...\n");
    assert_eq!(std::fs::read(sc.path("bin")).unwrap(), b"a\x01b\n");
    // -- ends option processing: -f is a (missing) file name.
    std::fs::write(sc.path("f"), b"a\r\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["--", "-f", "f"], b"");
    assert_eq!(o.rc, 2);
    assert!(o
        .err
        .starts_with("dos2unix: -f: No such file or directory\n"));
    assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"a\n");
    // No stray temporary files are left behind.
    let leftovers: Vec<_> = std::fs::read_dir(&sc.dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("d2utmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn utf16_file_messages_and_info_files() {
    let sc = ScratchCtx::new("d2u-utf16-file");
    std::fs::write(sc.path("u"), b"\xff\xfea\x00\r\x00\n\x00").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["u"], b"");
    assert_eq!(
        o.err,
        "dos2unix: converting UTF-16LE file u to UTF-8 Unix format...\n"
    );
    assert_eq!(std::fs::read(sc.path("u")).unwrap(), b"a\n");
    std::fs::write(sc.path("u"), b"\xff\xfea\x00\r\x00\n\x00").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["-n", "u", "o"], b"");
    assert_eq!(
        o.err,
        "dos2unix: converting UTF-16LE file u to UTF-8 file o in Unix format...\n"
    );
    let o = run_bytes(&sc, dos2unix_cmd, &["-u", "u"], b"");
    assert_eq!(
        o.err,
        "dos2unix: converting UTF-16LE file u to UTF-16LE Unix format...\n"
    );

    std::fs::write(sc.path("f"), b"a\r\n").unwrap();
    std::fs::create_dir(sc.path("sub")).unwrap();
    std::fs::write(sc.path("sub/g"), b"b\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["-i", "f", "sub/g"], b"");
    assert_eq!(
        o.out,
        b"       1       0       0  no_bom    text    f\n       0       1       0  no_bom    text    sub/g\n"
    );
    let o = run_bytes(&sc, dos2unix_cmd, &["-ip", "sub/g"], b"");
    assert_eq!(o.out, b"       0       1       0  no_bom    text    g\n");
    let o = run_bytes(&sc, dos2unix_cmd, &["-ich", "f", "sub/g"], b"");
    assert_eq!(o.out, b"FILE\nf\n");
    let o = run_bytes(&sc, dos2unix_cmd, &["-i", "nofile", "f"], b"");
    assert_eq!(o.rc, 2);
    assert_eq!(o.out, b"       1       0       0  no_bom    text    f\n");
}

#[test]
fn keepdate_and_readonly_attribute_survive() {
    let sc = ScratchCtx::new("d2u-keep");
    std::fs::write(sc.path("f"), b"a\r\n").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400 * 30);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(sc.path("f"))
        .unwrap();
    file.set_times(fs::FileTimes::new().set_modified(old))
        .unwrap();
    drop(file);
    let o = run_bytes(&sc, dos2unix_cmd, &["-k", "f"], b"");
    assert_eq!(o.rc, 0, "{}", o.err);
    let mtime = std::fs::metadata(sc.path("f")).unwrap().modified().unwrap();
    assert_eq!(mtime, old);

    std::fs::write(sc.path("ro"), b"a\r\n").unwrap();
    let mut perms = std::fs::metadata(sc.path("ro")).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(sc.path("ro"), perms).unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["ro"], b"");
    assert_eq!(o.rc, 0, "{}", o.err);
    assert_eq!(std::fs::read(sc.path("ro")).unwrap(), b"a\n");
    assert!(std::fs::metadata(sc.path("ro"))
        .unwrap()
        .permissions()
        .readonly());
}

// #1969: the wildcard operand pin. Windows shells hand `*.txt` through
// unexpanded, so the family globs its own file operands (expand_operands
// -> crate::glob::glob_expand_in, this Rust body, not the C++
// dispatcher). One wildcard operand over two DOS files must convert both
// and leave the non-matching name alone.
#[test]
fn wildcard_operand_expands_over_the_directory() {
    let sc = ScratchCtx::new("d2u-glob");
    std::fs::write(sc.path("one.txt"), b"a\r\nb\r\n").unwrap();
    std::fs::write(sc.path("two.txt"), b"c\r\n").unwrap();
    std::fs::write(sc.path("skip.log"), b"d\r\n").unwrap();
    let o = run_bytes(&sc, dos2unix_cmd, &["*.txt"], b"");
    assert_eq!(o.rc, 0, "{}", o.err);
    assert_eq!(std::fs::read(sc.path("one.txt")).unwrap(), b"a\nb\n");
    assert_eq!(std::fs::read(sc.path("two.txt")).unwrap(), b"c\n");
    // The wildcard never matches the operand it did not name.
    assert_eq!(std::fs::read(sc.path("skip.log")).unwrap(), b"d\r\n");
    // Both matches were reported, in either directory order.
    assert_eq!(o.err.matches("converting file ").count(), 2, "{}", o.err);
}

#[test]
fn aliases_use_their_own_name() {
    let sc = ScratchCtx::new("d2u-alias");
    std::fs::write(sc.path("f"), b"one\r\n").unwrap();
    let o = run_bytes(&sc, d2u_cmd, &["f"], b"");
    assert_eq!(o.err, "d2u: converting file f to Unix format...\n");
    let o = run_bytes(&sc, u2d_cmd, &["f"], b"");
    assert_eq!(o.err, "u2d: converting file f to DOS format...\n");
    assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"one\r\n");
}
