//! `pldd` — list dynamic shared objects / DLLs loaded into a process,
//! ported for WinuxCmd 2.0 (#1488).
//!
//! Uses `CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)`,
//! `Module32FirstW`, and `Module32NextW` on Windows, with explicit `Io`/`Ctx`.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

// GNU pldd is an argp program in glibc: its own table is only -?, --help,
// --usage and -V, --version, and `-n`/`--name` is predecessor WinuxCmd
// surface (upstream glibc has no -n; probed distro pldd 2.39 answers
// "invalid option -- 'n'" rc 64), kept because the C++ applet shipped it.
// The table therefore holds -n/--name and -V/--version; argopt supplies
// getopt_long's long-option abbreviation rule (--vers, --nam) and the
// help/version short-circuit, and its bare `-h` -> help mapping carries
// the predecessor's -h spelling without registering an -h spec.
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('n'),
        long: "name",
        takes_value: false,
    },
    // Short-only: --help/--version are argopt's virtual entries (registering
    // a spec whose long name repeats them would list the candidate twice in
    // the ambiguity diagnostic), and the bare `-h` -> help mapping is
    // argopt's own, so `-h` needs no spec either.
    OptSpec {
        short: Some('V'),
        long: "",
        takes_value: false,
    },
];

const PLDD_HELP: &str = "\
Usage: pldd [OPTION]... PID
List DLLs and executable modules loaded by a process.

  -n, --name     print module basenames instead of paths
  -h, --help     display this help and exit
  -V, --version  output version information and exit

Examples:
  pldd 1234
  pldd --name 1234

See also: lsof(1), ps(1), pgrep(1)
";

#[cfg(windows)]
fn enumerate_modules(pid: u32) -> Result<Vec<(String, String)>, String> {
    const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
    const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct ModuleEntry32W {
        dw_size: u32,
        th32_module_id: u32,
        th32_process_id: u32,
        glblcnt_usage: u32,
        proccnt_usage: u32,
        mod_base_addr: *mut u8,
        mod_base_size: u32,
        h_module: isize,
        sz_module: [u16; 256],
        sz_exe_path: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Module32FirstW(h_snapshot: isize, lpme: *mut ModuleEntry32W) -> i32;
        fn Module32NextW(h_snapshot: isize, lpme: *mut ModuleEntry32W) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    fn utf16_z(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    const ERROR_BAD_LENGTH: i32 = 24;
    const ERROR_NO_MORE_FILES: i32 = 18;

    let mut snap = INVALID_HANDLE_VALUE;
    let mut entry = ModuleEntry32W {
        dw_size: std::mem::size_of::<ModuleEntry32W>() as u32,
        th32_module_id: 0,
        th32_process_id: 0,
        glblcnt_usage: 0,
        proccnt_usage: 0,
        mod_base_addr: std::ptr::null_mut(),
        mod_base_size: 0,
        h_module: 0,
        sz_module: [0; 256],
        sz_exe_path: [0; 260],
    };
    let mut last_err = None;

    // A live process always has at least its own image, so a snapshot that
    // walks to zero modules was taken before the loader had populated the
    // module list — not an empty answer. Two transient codes mark that race on
    // a process that is still starting: CreateToolhelp32Snapshot reports
    // ERROR_BAD_LENGTH, and the snapshot it does hand out can then answer
    // ERROR_NO_MORE_FILES on the first Module32FirstW. That second one is what
    // made `pldd -n <fresh pid>` read as a spurious rc 1 (the row's
    // `r_rc=1 c_rc=0`), because the predecessor's retry covered only the
    // snapshot call. Retry the whole snapshot+first pair so a live PID always
    // lists (rc 0) the way GNU does. A genuine failure is not retried and keeps
    // the rc 1 the predecessor reported for it: a protected target fails the
    // snapshot with ERROR_ACCESS_DENIED, a dead PID with
    // ERROR_INVALID_PARAMETER, and neither is in the retryable set.
    let mut first_ok = false;
    for attempt in 0..20 {
        let handle =
            unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
        if handle == INVALID_HANDLE_VALUE || handle == 0 {
            let err = std::io::Error::last_os_error();
            let retryable = err.raw_os_error() == Some(ERROR_BAD_LENGTH);
            last_err = Some(err);
            if !retryable || attempt == 19 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            continue;
        }
        if unsafe { Module32FirstW(handle, &mut entry) } != 0 {
            snap = handle;
            first_ok = true;
            break;
        }
        let err = std::io::Error::last_os_error();
        unsafe {
            CloseHandle(handle);
        }
        let retryable = matches!(
            err.raw_os_error(),
            Some(ERROR_NO_MORE_FILES) | Some(ERROR_BAD_LENGTH)
        );
        last_err = Some(err);
        if !retryable || attempt == 19 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if !first_ok {
        let err = last_err.unwrap_or_else(std::io::Error::last_os_error);
        return Err(err.to_string());
    }
    // Only exhaustion of the walk (Module32NextW false) ends the loop normally;
    // there ERROR_NO_MORE_FILES is the success terminator, not a failure.
    let mut out = Vec::new();
    loop {
        let name = utf16_z(&entry.sz_module);
        let path = utf16_z(&entry.sz_exe_path);
        out.push((name, path));
        if unsafe { Module32NextW(snap, &mut entry) } == 0 {
            break;
        }
    }
    unsafe {
        CloseHandle(snap);
    }
    Ok(out)
}

#[cfg(not(windows))]
fn enumerate_modules(pid: u32) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/maps")).map_err(|e| e.to_string())?;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(path) = line.split_whitespace().nth(5) {
            if path.starts_with('/') && seen.insert(path.to_owned()) {
                let name = path.rsplit('/').next().unwrap_or(path).to_owned();
                out.push((name, path.to_owned()));
            }
        }
    }
    Ok(out)
}

pub fn pldd_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // argopt owns the getopt_long shape: --help/--version (and their
    // unambiguous abbreviations, `--hel`/`--vers`), permutation of options
    // past operands, `--` termination, clustered shorts, and the GNU
    // diagnostics. pldd's PID operand is never a negative number in the
    // accepted grammar, so `-1` reads as a short cluster and reports
    // "invalid option -- '1'" like glibc. The usage status passed here is
    // the predecessor's 1 (the C++ applet's status, and what round 1 signed
    // off); glibc's argp exits 64, which no row asserts.
    let p = match argopt::parse("pldd", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(status) => return Ok(status),
    };
    // First of help/version in argv order wins (GNU getopt hands the option
    // to main, which exits immediately; argopt stops the scan there). `-V`
    // is registered short-only so it records under its character, the same
    // key shape pinky's short-only table uses.
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION || f.as_str() == "V")
    {
        return Ok(match which.as_str() {
            "help" => {
                io.stdout.write_all(PLDD_HELP.as_bytes())?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("pldd", "WinuxCmd")
                )?;
                0
            }
        });
    }
    let names_only = p.has("name");

    if p.positionals.len() != 1 {
        writeln!(io.stderr, "pldd: exactly one PID is required")?;
        writeln!(io.stderr, "Try 'pldd --help' for more information.")?;
        return Ok(1);
    }

    let pid_str = p.positionals[0].to_string_lossy().into_owned();
    let Ok(pid) = pid_str.parse::<u32>() else {
        writeln!(io.stderr, "pldd: invalid process ID '{pid_str}'")?;
        return Ok(1);
    };
    if pid == 0 {
        writeln!(io.stderr, "pldd: invalid process ID '{pid_str}'")?;
        return Ok(1);
    }

    match enumerate_modules(pid) {
        Ok(mods) => {
            for (name, path) in mods {
                writeln!(io.stdout, "{}", if names_only { name } else { path })?;
            }
            Ok(0)
        }
        Err(e) => {
            writeln!(io.stderr, "pldd: {pid}: {e}")?;
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn validation_and_self_pid() {
        let sc = ScratchCtx::new("pldd-test");
        let ctx = sc.ctx();

        let mut io = MemIo::new("");
        let rc = pldd_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(io.err().contains("exactly one PID is required"));

        let mut io_bad = MemIo::new("");
        let rc_bad = pldd_cmd(&[OsString::from("abc")], &mut io_bad.split(), &ctx).unwrap();
        assert_eq!(rc_bad, 1);
        assert!(io_bad.err().contains("invalid process ID 'abc'"));

        let self_pid = std::process::id().to_string();
        let mut io_self = MemIo::new("");
        let rc_self = pldd_cmd(&[OsString::from(self_pid)], &mut io_self.split(), &ctx).unwrap();
        assert_eq!(rc_self, 0);
        assert!(!io_self.out().is_empty());
    }

    fn run(args: &[&str]) -> (u32, String, String) {
        let sc = ScratchCtx::new("pldd-args");
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = pldd_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn help_carries_the_registration_metadata() {
        // R3(a): the rust body answers --help itself, so this constant is the
        // live help text; the examples and see_also the C++ REGISTER_COMMAND
        // metadata carried must appear here too.
        let (rc, out, _) = run(&["--help"]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("Usage: pldd [OPTION]... PID\n"), "{out}");
        assert!(out.contains("  pldd 1234\n"), "{out}");
        assert!(out.contains("  pldd --name 1234\n"), "{out}");
        assert!(
            out.contains("See also: lsof(1), ps(1), pgrep(1)\n"),
            "{out}"
        );
    }

    #[test]
    fn long_option_abbreviations_resolve() {
        // N3: glibc's argp accepts unambiguous long-option abbreviations.
        let (rc, out, err) = run(&["--vers"]);
        assert_eq!(rc, 0, "{err}");
        assert!(out.starts_with("pldd (GNU coreutils) 9.4\n"), "{out}");
        let (rc, out, _) = run(&["--hel"]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("Usage: pldd [OPTION]... PID\n"), "{out}");
        // --nam is --name, not an error: it reaches PID validation.
        let (rc, _, err) = run(&["--nam", "not-a-pid"]);
        assert_eq!(rc, 1);
        assert!(err.contains("invalid process ID 'not-a-pid'"), "{err}");
        // Unknown longs keep the GNU diagnostic.
        let (rc, _, err) = run(&["--bogus"]);
        assert_eq!(rc, 1);
        assert!(err.contains("unrecognized option '--bogus'"), "{err}");
    }

    #[test]
    fn option_parsing_matches_the_getopt_shape() {
        // Options permute past the operand; `--` ends option processing; a
        // negative PID is a short-cluster option error, not a number.
        let self_pid = std::process::id().to_string();
        let (rc, out, err) = run(&[self_pid.as_str(), "--name"]);
        assert_eq!(rc, 0, "{err}");
        assert!(!out.is_empty());
        let (rc, out, _) = run(&["--", self_pid.as_str()]);
        assert_eq!(rc, 0);
        assert!(!out.is_empty());
        let (rc, _, err) = run(&["-1"]);
        assert_eq!(rc, 1);
        assert!(err.contains("invalid option -- '1'"), "{err}");
        // Two operands is the usage error, one PID is required.
        let (rc, _, err) = run(&[self_pid.as_str(), "2"]);
        assert_eq!(rc, 1);
        assert!(err.contains("exactly one PID is required"), "{err}");
    }

    #[test]
    fn enumeration_failure_is_an_error_not_empty_output() {
        // R3(b): the predecessor returned an error (rc 1) when the module
        // walk could not start. PID 4 (System) is a live process Windows
        // refuses to snapshot for an unelevated caller, so it exercises the
        // failure arm on the platform this test runs on; on a host that can
        // read it, the assertion is simply skipped.
        #[cfg(windows)]
        {
            let sc = ScratchCtx::new("pldd-denied");
            let mut io = MemIo::new("");
            let rc = pldd_cmd(&[OsString::from("4")], &mut io.split(), &sc.ctx()).unwrap();
            if rc == 0 {
                return; // elevated: the walk succeeded, nothing to assert.
            }
            assert_eq!(rc, 1);
            assert!(io.err().starts_with("pldd: 4: "), "{}", io.err());
            assert!(io.out().is_empty(), "{}", io.out());
        }
    }
}
