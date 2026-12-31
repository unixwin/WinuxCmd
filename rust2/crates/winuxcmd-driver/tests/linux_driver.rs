//! Black-box checks: invoke the real binary (and its canonical registry), not module bodies.
#![cfg(target_os = "linux")]
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use winux_core::test_support::ScratchCtx;

fn driver(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_winuxcmd-driver"));
    c.current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C");
    c
}

fn run(dir: &Path, args: &[&str], input: &[u8]) -> Output {
    let mut child = driver(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn every_registered_applet_dispatches() {
    let sc = ScratchCtx::new("linux-dispatch");
    // Iteration alone would still pass if the platform table were reduced to one command.
    assert!(winux_cmds::registry().len() >= 177, "Linux registry shrank");
    for &(name, _) in winux_cmds::registry() {
        // A broken --help branch (e.g. yes or watch) must not hang or fill RAM.
        let mut child = driver(&sc.dir)
            .args([name, "--help"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{name} did not return");
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let expected = match name {
            "false" => 1,
            "[" => 2,
            "hostname" => 255,
            _ => 0,
        };
        assert_eq!(status.code(), Some(expected), "{name}");
    }
    assert_eq!(run(&sc.dir, &["__absent__"], b"").status.code(), Some(127));
}

#[test]
fn direct_and_abi_streams_keep_bytes_and_status() {
    let sc = ScratchCtx::new("linux-streams");
    for args in [
        vec!["cat"],
        vec!["--abi", "cat"],
        vec!["--abi-stream", "--feed-chunk", "1", "cat"],
    ] {
        let r = run(&sc.dir, &args, b"b\0a\n");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"b\0a\n");
        assert!(r.stderr.is_empty());
    }
    assert_eq!(run(&sc.dir, &["false"], b"").status.code(), Some(1));
}

#[test]
fn native_children_use_argv_path_and_exit_status() {
    let sc = ScratchCtx::new("linux-child");
    let env = run(
        &sc.dir,
        &["env", "-i", "ANSWER=42", "/usr/bin/printenv", "ANSWER"],
        b"",
    );
    assert!(env.status.success());
    assert_eq!(env.stdout, b"42\n");
    let xargs = run(
        &sc.dir,
        &["xargs", "-P", "2", "-n", "1", "printf", "<%s>\n"],
        b"'two words'\n'&'\n",
    );
    assert!(xargs.status.success());
    let mut lines = xargs.stdout.split(|b| *b == b'\n').collect::<Vec<_>>();
    lines.sort();
    assert_eq!(lines, vec![b"".as_slice(), b"<&>", b"<two words>"]);
    use std::os::unix::fs::PermissionsExt;
    let script = sc.dir.join("child task");
    std::fs::write(&script, b"#!/bin/sh\nexit 7\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    for cmd in ["nice", "nohup"] {
        assert_eq!(
            run(&sc.dir, &[cmd, "./child task"], b"").status.code(),
            Some(7)
        );
        assert_eq!(
            run(&sc.dir, &[cmd, "__no_such_child__"], b"").status.code(),
            Some(127)
        );
    }
}

#[test]
fn native_filesystem_probes_do_not_require_win32() {
    let sc = ScratchCtx::new("linux-fs");
    std::fs::write(sc.dir.join("data"), b"0123456789").unwrap();
    let r = run(&sc.dir, &["du", "-b", "data"], b"");
    assert!(r.status.success());
    assert_eq!(r.stdout, b"10\tdata\n");
    assert!(run(&sc.dir, &["df", "--output=size", "data"], b"")
        .status
        .success());
    assert!(run(&sc.dir, &["truncate", "-s", "4", "data"], b"")
        .status
        .success());
    assert_eq!(std::fs::metadata(sc.dir.join("data")).unwrap().len(), 4);
    assert!(Command::new("mkfifo")
        .current_dir(&sc.dir)
        .arg("pipe")
        .status()
        .unwrap()
        .success());
    assert!(run(&sc.dir, &["test", "-p", "pipe"], b"").status.success());
}

#[test]
fn find_walks_and_acts_on_native_entries() {
    use std::os::unix::{ffi::OsStringExt, fs::symlink};
    let sc = ScratchCtx::new("linux-find");
    std::fs::create_dir_all(sc.dir.join("tree/child")).unwrap();
    std::fs::write(sc.dir.join("tree/child/input"), b"abc").unwrap();
    symlink("child/input", sc.dir.join("tree/link")).unwrap();
    let r = run(
        &sc.dir,
        &[
            "find", "tree", "-name", "input", "-type", "f", "-printf", "%p:%s\n",
        ],
        b"",
    );
    assert!(r.status.success());
    assert_eq!(r.stdout, b"tree/child/input:3\n");
    let r = run(
        &sc.dir,
        &["find", "tree", "-type", "l", "-printf", "%l\n"],
        b"",
    );
    assert!(r.status.success());
    assert_eq!(r.stdout, b"child/input\n");
    let r = run(
        &sc.dir,
        &["find", "-L", "tree/link", "-type", "f", "-print"],
        b"",
    );
    assert!(r.status.success());
    assert_eq!(r.stdout, b"tree/link\n");
    let r = run(
        &sc.dir,
        &["find", "tree", "-name", "input", "-execdir", "pwd", ";"],
        b"",
    );
    assert!(r.status.success());
    assert_eq!(
        String::from_utf8(r.stdout).unwrap().trim_end(),
        sc.dir.join("tree/child").to_str().unwrap()
    );
    let r = driver(&sc.dir)
        .env("PATH", ".:/usr/bin:/bin")
        .args(["find", "tree", "-execdir", "pwd", ";"])
        .output()
        .unwrap();
    assert!(!r.status.success());
    assert!(r.stdout.is_empty());
    let r = run(&sc.dir, &["find", "tree", "-type", "l", "-delete"], b"");
    assert!(r.status.success());
    assert!(sc.dir.join("tree/link").symlink_metadata().is_err());
    assert_eq!(
        std::fs::read(sc.dir.join("tree/child/input")).unwrap(),
        b"abc"
    );

    // The evaluator uses Unicode. An unrepresentable argument must not be
    // silently redirected to a filename containing the replacement character.
    std::fs::write(sc.dir.join("x�"), b"keep").unwrap();
    let bad = std::ffi::OsString::from_vec(vec![b'x', 0xff]);
    let r = driver(&sc.dir)
        .arg("find")
        .arg(bad)
        .arg("-delete")
        .output()
        .unwrap();
    assert!(!r.status.success());
    assert_eq!(std::fs::read(sc.dir.join("x�")).unwrap(), b"keep");
}
