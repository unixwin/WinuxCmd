use winux_core::test_support::{os, MemIo, ScratchCtx};

#[test]
fn binary_output_stays_in_the_callers_buffers() {
    let scratch = ScratchCtx::new("portable-smoke");
    let ctx = scratch.ctx();
    for (name, args, expected) in [
        ("head", ["-c", "3"], &b"a\0\xff"[..]),
        ("cut", ["-b", "2-3"], &b"\0\xff\n"[..]),
    ] {
        let mut io = MemIo::new("");
        io.input = std::io::Cursor::new(b"a\0\xffb\n".to_vec());
        let result = winux_cmds::run(name, &os(&args), &mut io.split(), &ctx).unwrap();
        assert_eq!(result.status(), 0);
        assert_eq!(io.output, expected);
        assert!(io.errout.is_empty());
    }
}

#[test]
fn relative_file_uses_injected_cwd() {
    let scratch = ScratchCtx::new("portable-cwd");
    std::fs::write(scratch.path("sample"), b"key:value\n").unwrap();
    let mut io = MemIo::new("wrong:input\n");
    let result = winux_cmds::run(
        "cut",
        &os(&["-d:", "-f2", "sample"]),
        &mut io.split(),
        &scratch.ctx(),
    )
    .unwrap();
    assert_eq!(result.status(), 0);
    assert_eq!(io.output, b"value\n");
    assert!(io.errout.is_empty());
}

#[cfg(unix)]
#[test]
fn unix_cli_preserves_literal_operands_and_header_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;

    let scratch = ScratchCtx::new("portable-names");
    let run = |args: &[&str], name: &[u8]| {
        Command::new(env!("CARGO_BIN_EXE_winux-portable-smoke"))
            .current_dir(&scratch.dir)
            .args(args)
            .arg(OsStr::from_bytes(name))
            .output()
            .unwrap()
    };
    std::fs::write(scratch.path("other.txt"), b"wrong:input\n").unwrap();
    // A pattern passed in argv must not pick up the other file.
    for args in [&["head"][..], &["cut", "-d:", "-f2"]] {
        let missing = run(args, b"*.txt");
        assert_eq!(missing.status.code(), Some(1));
        assert!(missing.stdout.is_empty());
        assert!(!missing.stderr.is_empty());
    }
    for name in [b"x:y".as_slice(), b"f-\xff", b"a\\b", b"*.txt"] {
        let path = scratch.dir.join(OsStr::from_bytes(name));
        std::fs::write(path, b"key:value\n").unwrap();
        let head = run(&["head", "-v"], name);
        assert!(head.status.success());
        assert_eq!(head.stdout, [b"==> ", name, b" <==\nkey:value\n"].concat());
        assert!(head.stderr.is_empty());
        let cut = run(&["cut", "-d:", "-f2"], name);
        assert!(cut.status.success());
        assert_eq!(cut.stdout, b"value\n");
        assert!(cut.stderr.is_empty());
    }
}
