//! In-process ABI tests: exercise winuxcmd_run / winuxcmd_free_buf /
//! winuxcmd_has_command exactly as a foreign (non-Rust) host would — C
//! strings, raw pointers, explicit buffers, the contained boundary — and
//! prove the shell is thin: every run answers byte-for-byte what the
//! canonical `winux_cmds::run` answers for the same inputs (#1998).

use std::ffi::{c_char, c_int, CString};
use std::path::PathBuf;

use winux_core::test_support::os;
use winux_core::{Ctx, Io, MapEnv};

use crate::{winuxcmd_abi_version, winuxcmd_free_buf, winuxcmd_has_command, winuxcmd_run, CBuf};

struct Argv {
    ptrs: Vec<*const c_char>,
    #[allow(dead_code)]
    owned: Vec<CString>,
}

impl Argv {
    fn new(args: &[&str]) -> Self {
        let owned: Vec<CString> = args
            .iter()
            .map(|a| CString::new(a.replace('\0', "")).unwrap())
            .collect();
        let ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        Argv { ptrs, owned }
    }
}

/// NULL-terminated `name=value` block.
struct Envp {
    ptrs: Vec<*const c_char>,
    #[allow(dead_code)]
    owned: Vec<CString>,
}

impl Envp {
    fn new(env: &[&str]) -> Self {
        let owned: Vec<CString> = env
            .iter()
            .map(|e| CString::new(e.replace('\0', "")).unwrap())
            .collect();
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
        winuxcmd_free_buf(buf);
        v
    }
}

fn temp_cwd() -> String {
    std::env::temp_dir().to_string_lossy().replace('\\', "/")
}

/// One ABI v1 run as a C host drives it.
fn run_abi(
    name: &str,
    args: &[&str],
    env: &[&str],
    cwd: &str,
    stdin: &[u8],
) -> (i32, Vec<u8>, Vec<u8>) {
    let cname = CString::new(name).unwrap();
    let c_cwd = CString::new(cwd).unwrap();
    let argv = Argv::new(args);
    let envp = Envp::new(env);
    let mut out = CBuf::empty();
    let mut err = CBuf::empty();
    let status = unsafe {
        winuxcmd_run(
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
            &mut out,
            &mut err,
        )
    };
    (status, drain(&mut out), drain(&mut err))
}

fn run_case(name: &str, args: &[&str], env: &[&str], cwd: &str) -> (i32, Vec<u8>, Vec<u8>) {
    run_abi(name, args, env, cwd, &[])
}

/// The same run through the canonical Rust API (what a Rust host calls).
fn run_canonical(
    name: &str,
    args: &[&str],
    env: &[&str],
    cwd: &str,
    stdin: &[u8],
) -> Option<(i32, Vec<u8>, Vec<u8>)> {
    let mut map = MapEnv::new();
    for kv in env {
        let (k, v) = kv.split_once('=').unwrap();
        map.set(k, v);
    }
    let ctx = Ctx::new(PathBuf::from(cwd), &map);
    let mut input = stdin;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let outcome = winux_cmds::run(
        name,
        &os(args),
        &mut Io::new(&mut input, &mut out, &mut err),
        &ctx,
    )?;
    Some((outcome.status() as i32, out, err))
}

#[test]
fn abi_version_is_four() {
    // 4 since the additive winuxcmd_run_v4 entry and HostV4 facts table
    // (#2127); v1/v2/v3 symbols and semantics stay, so the surface is
    // still additive — the bridge adopts the new entry and bumps with
    // the library.
    assert_eq!(winuxcmd_abi_version(), 4);
}

#[test]
fn registry_lookup() {
    let n = CString::new("basename").unwrap();
    assert_eq!(unsafe { winuxcmd_has_command(n.as_ptr()) }, 1);
    let n = CString::new("nosuchcmd").unwrap();
    assert_eq!(unsafe { winuxcmd_has_command(n.as_ptr()) }, 0);
    assert_eq!(unsafe { winuxcmd_has_command(std::ptr::null()) }, 0);
    // Membership is the canonical registry, row for row.
    for (name, _) in winux_cmds::registry() {
        let n = CString::new(*name).unwrap();
        assert_eq!(unsafe { winuxcmd_has_command(n.as_ptr()) }, 1, "{name}");
    }
}

#[test]
fn abi3_page_source_survives_the_canonical_shell() {
    use std::ffi::c_void;
    unsafe extern "C" fn page(
        _ud: *mut c_void,
        name: *const u8,
        out: *mut *const u8,
        len: *mut usize,
    ) -> i32 {
        assert_eq!(
            std::ffi::CStr::from_ptr(name.cast()).to_bytes(),
            b"only-host-page"
        );
        let text = b"host page body\n";
        *out = text.as_ptr();
        *len = text.len();
        1
    }
    unsafe extern "C" fn names(_ud: *mut c_void, out: *mut *const u8, len: *mut usize) -> i32 {
        let text = b"only-host-page\n";
        *out = text.as_ptr();
        *len = text.len();
        1
    }
    let name = CString::new("man").unwrap();
    let args = Argv::new(&["only-host-page"]);
    let cwd = CString::new(temp_cwd()).unwrap();
    let mut out = CBuf::empty();
    let mut err = CBuf::empty();
    let status = unsafe {
        crate::winuxcmd_run_stream(
            name.as_ptr(),
            1,
            args.ptrs.as_ptr(),
            std::ptr::null(),
            cwd.as_ptr(),
            None,
            std::ptr::null_mut(),
            &mut out,
            &mut err,
            Some(page),
            Some(names),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(status, 0);
    assert_eq!(drain(&mut out), b"host page body\n");
    assert!(drain(&mut err).is_empty());
}

#[test]
fn command_names_export_matches_the_canonical_registry() {
    let mut out = CBuf::empty();
    assert_eq!(unsafe { crate::winuxcmd_command_names(&mut out) }, 1);
    let bytes = drain(&mut out);
    let names = String::from_utf8(bytes).unwrap();
    let mut expected: Vec<&str> = winux_cmds::registry().iter().map(|&(n, _)| n).collect();
    expected.sort_unstable();
    assert_eq!(names, format!("{}\n", expected.join("\n")));
    assert_eq!(
        unsafe { crate::winuxcmd_command_names(std::ptr::null_mut()) },
        0
    );
}

#[test]
fn basename_through_abi() {
    let (status, out, err) = run_case("basename", &["a/b/c"], &[], &temp_cwd());
    assert_eq!(status, 0);
    assert_eq!(out, b"c\n");
    assert!(err.is_empty());
}

#[test]
fn test_builtin_status_through_abi() {
    let cwd = temp_cwd();
    let (status, _, _) = run_case("test", &["1", "-eq", "2"], &[], &cwd);
    assert_eq!(status, 1);
    let (status, _, _) = run_case("[", &["1", "-eq", "2", "]"], &[], &cwd);
    assert_eq!(status, 1);
    // missing `]` is a syntax error (rc 2)
    let (status, _, _) = run_case("[", &["1", "-eq", "2"], &[], &cwd);
    assert_eq!(status, 2);
}

#[test]
fn printenv_explicit_env_through_abi() {
    let (status, out, _) = run_case("printenv", &["GFoo"], &["GFoo=bar"], &temp_cwd());
    assert_eq!(status, 0);
    assert_eq!(out, b"bar\n");
}

#[test]
fn v1_stdin_buffer_reaches_the_command() {
    let (status, out, err) = run_abi("sort", &[], &[], &temp_cwd(), b"b\na\n");
    assert_eq!(
        (status, out.as_slice(), err.as_slice()),
        (0, &b"a\nb\n"[..], &b""[..])
    );
}

#[test]
fn unknown_command_is_abi_failure() {
    let (status, out, err) = run_case("no-such-command", &[], &[], &temp_cwd());
    assert_eq!(status, 125); // ABI_FAILURE_STATUS
    assert!(out.is_empty() && err.is_empty());
}

#[test]
fn invalid_host_input_is_abi_failure_and_leaves_the_slots_alone() {
    let name = CString::new("basename").unwrap();
    let cwd = CString::new(temp_cwd()).unwrap();
    let argv = Argv::new(&["a/b"]);
    let null_slot: [*const c_char; 1] = [std::ptr::null()];
    let call = |name: *const c_char,
                argc: c_int,
                argv: *const *const c_char,
                cwd: *const c_char,
                out: *mut CBuf,
                err: *mut CBuf| unsafe {
        winuxcmd_run(
            name,
            argc,
            argv,
            std::ptr::null(),
            cwd,
            std::ptr::null(),
            0,
            out,
            err,
        )
    };
    let mut out = CBuf::empty();
    let mut err = CBuf::empty();
    let cases: [(&str, i32); 5] = [
        (
            "NULL name",
            call(
                std::ptr::null(),
                1,
                argv.ptrs.as_ptr(),
                cwd.as_ptr(),
                &mut out,
                &mut err,
            ),
        ),
        (
            "NULL cwd",
            call(
                name.as_ptr(),
                1,
                argv.ptrs.as_ptr(),
                std::ptr::null(),
                &mut out,
                &mut err,
            ),
        ),
        (
            "NULL argv with argc 1",
            call(
                name.as_ptr(),
                1,
                std::ptr::null(),
                cwd.as_ptr(),
                &mut out,
                &mut err,
            ),
        ),
        (
            "NULL argv slot",
            call(
                name.as_ptr(),
                1,
                null_slot.as_ptr(),
                cwd.as_ptr(),
                &mut out,
                &mut err,
            ),
        ),
        (
            "NULL stdout slot",
            call(
                name.as_ptr(),
                1,
                argv.ptrs.as_ptr(),
                cwd.as_ptr(),
                std::ptr::null_mut(),
                &mut err,
            ),
        ),
    ];
    for (label, status) in cases {
        assert_eq!(status, 125, "{label}");
    }
    assert!(out.ptr.is_null() && out.len == 0, "stdout slot written");
    assert!(err.ptr.is_null() && err.len == 0, "stderr slot written");
    // NULL argv is fine when there are no arguments.
    let status = call(
        name.as_ptr(),
        0,
        std::ptr::null(),
        cwd.as_ptr(),
        &mut out,
        &mut err,
    );
    assert_eq!(status, 1); // basename: missing operand
    assert!(!drain(&mut err).is_empty());
    let _ = drain(&mut out);
}

#[test]
fn free_buf_accepts_null_and_empty_buffers() {
    unsafe {
        winuxcmd_free_buf(std::ptr::null_mut());
        let mut b = CBuf::empty();
        winuxcmd_free_buf(&mut b);
        winuxcmd_free_buf(&mut b); // idempotent on an emptied slot
        assert!(b.ptr.is_null() && b.len == 0 && b.cap == 0);
    }
}

/// (name, args, envp entries, stdin bytes)
type Case<'a> = (&'a str, &'a [&'a str], &'a [&'a str], &'a [u8]);

#[test]
fn abi_is_a_thin_shell_over_the_canonical_api() {
    // For the same explicit inputs the C ABI must answer exactly what the
    // Rust API answers: status, stdout and stderr bytes. Unknown names are
    // the one place the two surfaces differ by design (the Rust API says
    // "not mine", the ABI reports 125).
    let dir = std::env::temp_dir().join(format!("winuxcmd-ffi-thin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("f.txt"), "one\ntwo\n").unwrap();
    let cwd = dir.to_string_lossy().into_owned();
    let cases: &[Case] = &[
        ("basename", &["a/b/c.txt", ".txt"], &[], b""),
        ("printenv", &["GFoo"], &["GFoo=bar", "gfoo=low"], b""),
        ("printenv", &["missing"], &["GFoo=bar"], b""),
        ("sort", &["-r"], &[], b"a\nc\nb\n"),
        ("tac", &[], &[], "中文\n🎉\nlast".as_bytes()),
        ("base64", &[], &[], b"\x00\x01binary\xff"),
        ("cat", &["f.txt", "-"], &[], b"stdin\n"),
        ("head", &["-n", "1", "f.txt"], &[], b""),
        ("seq", &["3"], &[], b""),
        ("false", &[], &[], b""),
        ("test", &["-t", "0"], &[], b""),
        ("tty", &[], &[], b""),
        ("touch", &["-"], &[], b""),
        ("basename", &[], &[], b""),
        ("cat", &["no-such-file"], &[], b""),
        ("sort", &["--bogus"], &[], b""),
    ];
    for &(name, args, env, stdin) in cases {
        let abi = run_abi(name, args, env, &cwd, stdin);
        let rust = run_canonical(name, args, env, &cwd, stdin).expect("registered");
        assert_eq!(abi, rust, "{name} {args:?}");
    }
    assert_eq!(run_canonical("no-such-command", &[], &[], &cwd, b""), None);
    let _ = std::fs::remove_dir_all(&dir);
}
