#![cfg(unix)]

use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

fn check_closed_reader(args: &[&str], prefix: &[u8]) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_winuxcmd-driver"))
        .arg("yes")
        .args(args)
        .env_remove("WINUXCMD_YES_REPEAT_LIMIT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = child.stdout.take().unwrap();
    let mut bytes = vec![0; prefix.len()];
    reader.read_exact(&mut bytes).unwrap();
    drop(reader);

    let output = child.wait_with_output().unwrap();
    assert_eq!(bytes, prefix);
    assert!(output.stderr.is_empty());
    // A normal exit(141) has the same shell status, but no signal.
    assert_eq!(output.status.signal(), Some(13), "{}", output.status);
}

#[test]
fn yes_dies_by_sigpipe_when_reader_closes_immediately() {
    check_closed_reader(&[], b"");
}

#[test]
fn yes_dies_by_sigpipe_after_repeated_lines() {
    check_closed_reader(&[], b"y\ny\n");
    check_closed_reader(&["hello", "world"], b"hello world\nhello world\n");
}
