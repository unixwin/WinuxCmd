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
