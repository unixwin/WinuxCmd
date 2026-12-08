//! ABI v4 tests (#2127): the `HostV4` facts table and the live write
//! callbacks, driven exactly as a C host drives them. These prove the
//! plumbing the shipped binary was missing: commands that gate on
//! `isatty`/console size now see the host's real streams, and a pager's
//! screen reaches the live callback during the run.

use std::ffi::{c_char, c_int, c_void, CString};

use crate::{winuxcmd_run_v4, CBuf, HostV4, STDIN_CONSOLE};

struct Argv {
    ptrs: Vec<*const c_char>,
    #[allow(dead_code)]
    owned: Vec<CString>,
}

impl Argv {
    fn new(args: &[&str]) -> Self {
        let owned: Vec<CString> = args.iter().map(|a| CString::new(*a).unwrap()).collect();
        let ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        Argv { ptrs, owned }
    }
}

struct Envp {
    ptrs: Vec<*const c_char>,
    #[allow(dead_code)]
    owned: Vec<CString>,
}

impl Envp {
    fn new(env: &[&str]) -> Self {
        let owned: Vec<CString> = env.iter().map(|e| CString::new(*e).unwrap()).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        Envp { ptrs, owned }
    }
}

fn drain(buf: &mut CBuf) -> Vec<u8> {
    unsafe {
        let v = if buf.ptr.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(buf.ptr, buf.len).to_vec()
        };
        crate::winuxcmd_free_buf(buf);
        v
    }
}

fn temp_cwd() -> String {
    std::env::temp_dir().to_string_lossy().replace('\\', "/")
}

fn facts(stdio_tty: u32) -> HostV4 {
    HostV4 {
        size: std::mem::size_of::<HostV4>(),
        stdio_tty,
        console_width: 80,
        console_height: 10,
        stdin_kind: STDIN_CONSOLE,
        stdin_path: std::ptr::null(),
        stdin_path_len: 0,
        stdout_write: None,
        stdout_user_data: std::ptr::null_mut(),
        stderr_write: None,
        stderr_user_data: std::ptr::null_mut(),
    }
}

/// One ABI v4 run with a whole-buffer stdin (no pull callback).
fn run_v4(name: &str, args: &[&str], stdin: &[u8], host: *const HostV4) -> (i32, Vec<u8>, Vec<u8>) {
    let cname = CString::new(name).unwrap();
    let c_cwd = CString::new(temp_cwd()).unwrap();
    let argv = Argv::new(args);
    let envp = Envp::new(&[]);
    let mut out = CBuf::empty();
    let mut err = CBuf::empty();
    let status = unsafe {
        winuxcmd_run_v4(
            cname.as_ptr(),
            args.len() as c_int,
            argv.ptrs.as_ptr(),
            envp.ptrs.as_ptr(),
            c_cwd.as_ptr(),
            if stdin.is_empty() {
                std::ptr::null()
            } else {
                stdin.as_ptr()
            },
            stdin.len(),
            None,
            std::ptr::null_mut(),
            host,
            &mut out,
            &mut err,
            None,
            None,
            std::ptr::null_mut(),
        )
    };
    (status, drain(&mut out), drain(&mut err))
}

#[test]
fn tty_reports_console_when_the_host_says_so() {
    let host = facts(0b001);
    let (status, out, _) = run_v4("tty", &[], &[], &host);
    assert_eq!(status, 0);
    assert_eq!(out, b"con\n");
}

#[test]
fn tty_without_facts_stays_not_a_tty() {
    let (status, out, _) = run_v4("tty", &[], &[], std::ptr::null());
    assert_eq!(status, 1);
    assert_eq!(out, b"not a tty\n");
}

#[test]
fn test_t_follows_the_facts() {
    let host = facts(0b010);
    let (status, _, _) = run_v4("test", &["-t", "1"], &[], &host);
    assert_eq!(status, 0);
    let (status, _, _) = run_v4("test", &["-t", "1"], &[], std::ptr::null());
    assert_eq!(status, 1);
}

#[test]
fn grep_color_auto_colors_only_on_a_terminal() {
    let host = facts(0b010);
    let (status, out, _) = run_v4("grep", &["--color=auto", "foo"], b"foo bar\n", &host);
    assert_eq!(status, 0);
    assert!(
        out.windows(1).any(|w| w == [0x1b]),
        "expected ANSI color in {out:?}"
    );
    let (status, out, _) = run_v4(
        "grep",
        &["--color=auto", "foo"],
        b"foo bar\n",
        std::ptr::null(),
    );
    assert_eq!(status, 0);
    assert_eq!(out, b"foo bar\n");
}

unsafe extern "C" fn collect(user_data: *mut c_void, buf: *const u8, len: usize) -> i64 {
    let sink = unsafe { &mut *(user_data as *mut Vec<u8>) };
    sink.extend_from_slice(unsafe { std::slice::from_raw_parts(buf, len) });
    len as i64
}

#[test]
fn less_pages_through_the_live_writer() {
    // A 40-line file in a 10-row console: the pager must emit only the
    // first screen to the live callback, then take `q` from stdin.
    let dir = std::env::temp_dir().join(format!("winuxcmd-v4-less-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("long.txt");
    let mut text = String::new();
    for i in 1..=40 {
        text.push_str(&format!("line {i:02}\n"));
    }
    std::fs::write(&file, &text).unwrap();
    let file_arg = file.to_string_lossy().replace('\\', "/");

    let mut live: Vec<u8> = Vec::new();
    let mut host = facts(0b011);
    host.stdout_write = Some(collect);
    host.stdout_user_data = &mut live as *mut Vec<u8> as *mut c_void;
    let (status, out, _) = run_v4("less", &[&file_arg], b"q", &host);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(status, 0);
    // The screen went to the live callback, not the capture buffer.
    assert!(out.is_empty(), "live output leaked into capture: {out:?}");
    let live_text = String::from_utf8_lossy(&live);
    assert!(
        live_text.contains("line 01"),
        "first screen missing: {live_text:?}"
    );
    assert!(
        !live_text.contains("line 20"),
        "pager dumped past the first screen: {live_text:?}"
    );
}
