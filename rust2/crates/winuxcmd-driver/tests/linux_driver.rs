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

#[test]
fn native_children_preserve_path_and_argument_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    let sc = ScratchCtx::new("native-bytes");
    let first = sc.dir.join(OsStr::from_bytes(b"first-\xff"));
    let fallback = sc.dir.join("fallback");
    let program = OsStr::from_bytes(b"tool-\xfe");
    for (dir, body) in [
        (&first, "#!/bin/sh\nprintf 'first:%s' \"$1\"\n"),
        (&fallback, "#!/bin/sh\nprintf 'wrong'\n"),
    ] {
        std::fs::create_dir(dir).unwrap();
        let script = dir.join(program);
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = std::env::join_paths([first, fallback]).unwrap();
    for app in ["nice", "nohup", "xargs"] {
        let r = driver(&sc.dir)
            .env("PATH", &path)
            .arg(app)
            .arg(program)
            .arg(OsStr::from_bytes(b"x\xff"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(r.status.success(), "{app}: {:?}", r.stderr);
        assert_eq!(r.stdout, b"first:x\xff", "{app}");
    }
}

#[test]
fn xargs_external_argv_preserves_nul_delimited_bytes() {
    let sc = ScratchCtx::new("xargs-bytes");
    let r = run(
        &sc.dir,
        &["xargs", "-0", "/usr/bin/printf", "<%s>"],
        b"x\xff\0x\xef\xbf\xbd\0",
    );
    assert!(r.status.success());
    assert_eq!(r.stdout, b"<x\xff><x\xef\xbf\xbd>");
}

#[test]
fn find_runs_relative_shebang_scripts_after_chdir() {
    use std::os::unix::fs::PermissionsExt;
    let sc = ScratchCtx::new("find-relative-script");
    let dir = sc.dir.join("sub");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("input"), b"ok\n").unwrap();
    let script = dir.join("read-input");
    std::fs::write(&script, b"#!/bin/sh\ncat -- \"$1\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    for (action, executable) in [("-exec", "./sub/read-input"), ("-execdir", "./read-input")] {
        for end in [";", "+"] {
            let r = run(
                &sc.dir,
                &[
                    "find", "sub", "-name", "input", action, executable, "{}", end,
                ],
                b"",
            );
            assert!(r.status.success(), "{action} {end}: {:?}", r.stderr);
            assert_eq!(r.stdout, b"ok\n", "{action} {end}");
            assert!(r.stderr.is_empty());
        }
    }
}

#[test]
fn find_rejects_only_the_bad_entry_and_visits_its_siblings() {
    use std::os::unix::ffi::OsStrExt;
    let sc = ScratchCtx::new("find-siblings");
    let mut want = Vec::new();
    for i in 0..12 {
        let valid = format!("valid-{i}");
        std::fs::write(sc.dir.join(&valid), b"").unwrap();
        want.push(format!("./{valid}"));
        let invalid = [format!("bad-{i}-").as_bytes(), b"\xff"].concat();
        std::fs::write(sc.dir.join(std::ffi::OsStr::from_bytes(&invalid)), b"").unwrap();
    }
    let r = run(
        &sc.dir,
        &["find", ".", "-depth", "-type", "f", "-print"],
        b"",
    );
    assert_eq!(r.status.code(), Some(1));
    let diagnostics = String::from_utf8(r.stderr).unwrap();
    for i in 0..12 {
        assert!(
            diagnostics.contains(&format!("'./bad-{i}-\\xff'")),
            "{diagnostics}"
        );
    }
    let out = String::from_utf8(r.stdout).unwrap();
    let mut got: Vec<_> = out.lines().collect();
    got.sort();
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn env_preserves_requested_child_order() {
    let sc = ScratchCtx::new("env-order");
    let r = run(&sc.dir, &["env", "-i", "B=2", "A=1", "/usr/bin/env"], b"");
    assert!(r.status.success(), "{:?}", r.stderr);
    assert_eq!(r.stdout, b"B=2\nA=1\n");
}

#[test]
fn env_restores_default_sigpipe_in_child() {
    let sc = ScratchCtx::new("env-sigpipe");
    let r = run(
        &sc.dir,
        &["env", "/bin/sh", "-c", "kill -PIPE $$; echo survived"],
        b"",
    );
    assert_eq!(r.status.code(), Some(141));
    assert!(r.stdout.is_empty());
}
