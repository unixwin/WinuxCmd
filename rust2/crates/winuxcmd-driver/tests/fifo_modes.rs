#![cfg(unix)]

use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::process::Command;
use winux_core::test_support::ScratchCtx;

fn check_fifo(mask: &str, args: &[&str], expected: u32) {
    let sc = ScratchCtx::new("fifo-mode");
    // Change only the child's umask so parallel tests keep their own defaults.
    let output = Command::new("sh")
        .args(["-c", r#"umask "$1" && shift && exec "$@""#, "sh", mask])
        .arg(env!("CARGO_BIN_EXE_winuxcmd-driver"))
        .args(args)
        .current_dir(&sc.dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?} umask {mask}: {output:?}");
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    let meta = sc.path("name").symlink_metadata().unwrap();
    assert!(meta.file_type().is_fifo());
    let actual = meta.permissions().mode() & 0o7777;
    assert_eq!(actual, expected, "{args:?} umask {mask}: {actual:04o}");
}

#[test]
fn mkfifo_explicit_mode_ignores_umask() {
    check_fifo("022", &["mkfifo", "-m", "660", "name"], 0o660);
    check_fifo("022", &["mkfifo", "-m", "777", "name"], 0o777);
    check_fifo("077", &["mkfifo", "-m", "600", "name"], 0o600);
    check_fifo("077", &["mkfifo", "-m", "a=rw", "name"], 0o666);
}

#[test]
fn mknod_fifo_explicit_mode_ignores_umask() {
    check_fifo("022", &["mknod", "-m", "660", "name", "p"], 0o660);
    check_fifo("022", &["mknod", "-m", "777", "name", "p"], 0o777);
    check_fifo("077", &["mknod", "-m", "600", "name", "p"], 0o600);
    check_fifo("077", &["mknod", "-m", "a=rw", "name", "p"], 0o666);
}

#[test]
fn default_fifo_modes_honor_umask() {
    for (mask, expected) in [("022", 0o644), ("077", 0o600)] {
        check_fifo(mask, &["mkfifo", "name"], expected);
        check_fifo(mask, &["mknod", "name", "p"], expected);
    }
}
