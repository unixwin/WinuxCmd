use std::ffi::OsString;
use winux_core::test_support::{MemCtx, MemIo};

#[test]
fn directory_and_stream_roundtrip() {
    let m = MemCtx::new("dispatch1900");
    let ctx = m.ctx();
    let run = |name: &str, args: &[&str], input: &str| {
        let args: Vec<_> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new(input);
        let rc = winux_cmds::dispatch(name, &args, &mut io.split(), &ctx)
            .expect("registered command")
            .expect("successful dispatch");
        assert_eq!((rc, io.err()), (0, String::new()), "{name}");
        io.out()
    };
    assert_eq!(run("mkdir", &["-p", "fruit/box"], ""), "");
    let text = "pear\napple\n";
    assert_eq!(run("tee", &["fruit/box/list"], text), text);
    assert_eq!(run("head", &["-n", "1", "fruit/box/list"], ""), "pear\n");
    assert_eq!(run("cat", &[r"fruit\box\list"], ""), text);
    assert_eq!(m.read("fruit/box/list").as_deref(), Some(text));
    assert!(m.host_untouched());
}
