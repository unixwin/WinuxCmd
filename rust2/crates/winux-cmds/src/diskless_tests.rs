//! Diskless execution (unixwin/WinuxCmd#1900): commands migrated onto
//! `ctx.vfs` run end to end against an in-memory filesystem.
//!
//! Every scenario runs on a `MemCtx`, whose cwd is a unique path that never
//! exists on the host disk. A command that reached past `ctx.vfs` would
//! find none of its inputs there, could create none of its outputs, and
//! anything that slipped through is caught by `host_untouched()`. The
//! commands run through the registry exactly as the ABI dispatches them.

use std::ffi::OsString;

use winux_core::test_support::{MemCtx, MemIo};
use winux_core::vfs::Vfs;

/// `name args...` through the registry on `mc`'s context:
/// (status, stdout, stderr).
fn run(mc: &MemCtx, name: &str, args: &[&str], stdin: &str) -> (u32, String, String) {
    let ctx = mc.ctx();
    let mut io = MemIo::new(stdin);
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let rc = crate::dispatch(name, &args, &mut io.split(), &ctx)
        .unwrap_or_else(|| panic!("{name} is not registered"))
        .unwrap_or_else(|e| panic!("{name} {args:?}: {e:?}"));
    (rc, io.out(), io.err())
}

/// A run that must succeed with an empty stderr; returns stdout.
fn ok(mc: &MemCtx, name: &str, args: &[&str], stdin: &str) -> String {
    let (rc, out, err) = run(mc, name, args, stdin);
    assert_eq!((rc, err.as_str()), (0, ""), "{name} {args:?}");
    out
}

#[test]
fn text_commands_read_and_write_in_memory() {
    let mc = MemCtx::new("diskless-text");
    mc.write("in.txt", "pear\napple\nfig\napple\n");
    assert_eq!(
        ok(&mc, "sort", &["in.txt"], ""),
        "apple\napple\nfig\npear\n"
    );
    // -o writes through the VFS (after the early create-or-write probe)
    assert_eq!(
        ok(&mc, "sort", &["-u", "-o", "sorted.txt", "in.txt"], ""),
        ""
    );
    assert_eq!(mc.read("sorted.txt").as_deref(), Some("apple\nfig\npear\n"));
    assert_eq!(
        ok(&mc, "head", &["-n", "2", "sorted.txt"], ""),
        "apple\nfig\n"
    );
    assert_eq!(ok(&mc, "tac", &["sorted.txt"], ""), "pear\nfig\napple\n");
    assert_eq!(
        ok(&mc, "cat", &["-n", "sorted.txt"], ""),
        "     1\tapple\n     2\tfig\n     3\tpear\n"
    );
    assert_eq!(ok(&mc, "cut", &["-c1-2", "sorted.txt"], ""), "ap\nfi\npe\n");
    assert_eq!(ok(&mc, "rev", &["sorted.txt"], ""), "elppa\ngif\nraep\n");
    mc.write("dup.txt", "a\na\nb\n");
    assert_eq!(ok(&mc, "uniq", &["-c", "dup.txt", "counts.txt"], ""), "");
    assert_eq!(
        mc.read("counts.txt").as_deref(),
        Some("      2 a\n      1 b\n")
    );
    assert!(mc.host_untouched());
}

#[test]
fn tee_outputs_are_read_back_by_the_digest_family() {
    let mc = MemCtx::new("diskless-tee");
    assert_eq!(ok(&mc, "tee", &["a.txt", "b.txt"], "hello\n"), "hello\n");
    assert_eq!(ok(&mc, "tee", &["-a", "a.txt"], "more\n"), "more\n");
    assert_eq!(mc.read("a.txt").as_deref(), Some("hello\nmore\n"));
    assert_eq!(mc.read("b.txt").as_deref(), Some("hello\n"));
    assert_eq!(
        ok(&mc, "md5sum", &["b.txt"], ""),
        "b1946ac92492d2347c6235b4d2611184  b.txt\n"
    );
    assert_eq!(
        ok(&mc, "sha256sum", &["b.txt"], ""),
        "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03  b.txt\n"
    );
    // --check reads both the list and every target through the VFS
    mc.write("sums.md5", "b1946ac92492d2347c6235b4d2611184  b.txt\n");
    assert_eq!(ok(&mc, "md5sum", &["-c", "sums.md5"], ""), "b.txt: OK\n");
    assert_eq!(ok(&mc, "base64", &["b.txt"], ""), "aGVsbG8K\n");
    assert!(mc.host_untouched());
}

#[test]
fn directory_commands_mutate_the_in_memory_tree() {
    let mc = MemCtx::new("diskless-dirs");
    assert_eq!(
        ok(&mc, "mkdir", &["-p", "-v", "a/b/c"], ""),
        "mkdir: created directory 'a'\n\
         mkdir: created directory 'a/b'\n\
         mkdir: created directory 'a/b/c'\n"
    );
    assert!(mc.exists("a/b/c"));
    let (rc, _, err) = run(&mc, "mkdir", &["a"], "");
    assert_eq!(rc, 1);
    assert_eq!(err, "mkdir: cannot create directory 'a': File exists\n");
    // -m persists the owner-write bit as the read-only flag
    assert_eq!(ok(&mc, "mkdir", &["-m", "555", "ro"], ""), "");
    assert!(mc.fs.metadata(&mc.path("ro")).unwrap().readonly());

    mc.write("f.txt", "x");
    for (args, want) in [
        (&["-d", "a/b"][..], 0),
        (&["-f", "a/b"][..], 1),
        (&["-e", "nope"][..], 1),
        (&["-f", "f.txt"][..], 0),
        (&["-s", "f.txt"][..], 0),
        (&["-d", "f.txt"][..], 1),
    ] {
        assert_eq!(run(&mc, "test", args, "").0, want, "test {args:?}");
    }
    assert_eq!(run(&mc, "[", &["-d", "a", "]"], "").0, 0);

    let (rc, _, err) = run(&mc, "rmdir", &["a"], "");
    assert_eq!(rc, 1);
    assert_eq!(err, "rmdir: failed to remove 'a': Directory not empty\n");
    assert_eq!(ok(&mc, "rmdir", &["-p", "a/b/c"], ""), "");
    assert!(!mc.exists("a"));
    assert!(mc.host_untouched());
}

#[test]
fn failures_keep_gnu_wording_on_the_memory_tree() {
    let mc = MemCtx::new("diskless-errors");
    mc.mkdir("d");
    let cases: [(&str, &[&str], u32, &str); 4] = [
        (
            "cat",
            &["missing"],
            1,
            "cat: missing: No such file or directory\n",
        ),
        // a directory never opens as a file; the GNU EISDIR shape is
        // recovered through the VFS metadata, not the host's
        ("cat", &["d"], 1, "cat: d: Is a directory\n"),
        (
            "head",
            &["missing"],
            1,
            "head: cannot open 'missing' for reading: No such file or directory\n",
        ),
        ("sort", &["d"], 2, "sort: read failed: d: Is a directory\n"),
    ];
    for (name, args, want_rc, want_err) in cases {
        let (rc, out, err) = run(&mc, name, args, "");
        assert_eq!((rc, out.as_str(), err.as_str()), (want_rc, "", want_err));
    }
    // an output that cannot be created leaves the other outputs flowing
    let (rc, out, err) = run(&mc, "tee", &["nodir/x", "kept.txt"], "data\n");
    assert_eq!(rc, 1);
    assert_eq!(out, "data\n");
    assert_eq!(err, "tee: nodir/x: No such file or directory\n");
    assert_eq!(mc.read("kept.txt").as_deref(), Some("data\n"));
    assert!(mc.host_untouched());
}

#[test]
fn globs_links_and_devices_resolve_against_the_vfs() {
    let mc = MemCtx::new("diskless-glob");
    mc.write("x1.txt", "one\n");
    mc.write("x2.txt", "two\n");
    mc.write("y.log", "log\n");
    // the wildcard expands over the in-memory directory
    assert_eq!(ok(&mc, "cat", &["*.txt"], ""), "one\ntwo\n");

    mc.fs.symlink("x1.txt", mc.path("link")).unwrap();
    assert_eq!(run(&mc, "test", &["-L", "link"], "").0, 0);
    assert_eq!(run(&mc, "test", &["-f", "link"], "").0, 0);
    assert_eq!(run(&mc, "test", &["link", "-ef", "x1.txt"], "").0, 0);
    assert_eq!(run(&mc, "test", &["link", "-ef", "x2.txt"], "").0, 1);
    assert_eq!(ok(&mc, "cat", &["link"], ""), "one\n");

    // the synthesized devices live in process: they work under any VFS
    assert_eq!(ok(&mc, "head", &["-c", "3", "/dev/zero"], ""), "\0\0\0");
    assert_eq!(run(&mc, "test", &["-c", "/dev/zero"], "").0, 0);
    // host objects do not exist off the host: no DOS device, and a fifo
    // marker is just a file (no named-pipe rendezvous is attempted)
    assert_eq!(run(&mc, "test", &["-e", "NUL"], "").0, 1);
    mc.write("fifo", "!<fifo>payload");
    assert_eq!(run(&mc, "test", &["-p", "fifo"], "").0, 1);
    assert_eq!(ok(&mc, "cat", &["fifo"], ""), "!<fifo>payload");
    assert!(mc.host_untouched());
}
