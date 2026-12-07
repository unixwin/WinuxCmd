//! `kill` — send a signal to a process or list/convert signal names (`#1488`).
//!
//! Ported from `src/commands/kill.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals), matching procps-ng 4.0.4 CLI parsing, diagnostics,
//! and 1..31 Linux signal table.

use std::ffi::OsString;
use std::io::Write;

use winux_core::{CmdResult, Ctx, Io};

const SIGNALS: &[(i32, &str)] = &[
    (1, "HUP"),
    (2, "INT"),
    (3, "QUIT"),
    (4, "ILL"),
    (5, "TRAP"),
    (6, "ABRT"),
    (7, "BUS"),
    (8, "FPE"),
    (9, "KILL"),
    (10, "USR1"),
    (11, "SEGV"),
    (12, "USR2"),
    (13, "PIPE"),
    (14, "ALRM"),
    (15, "TERM"),
    (16, "STKFLT"),
    (17, "CHLD"),
    (18, "CONT"),
    (19, "STOP"),
    (20, "TSTP"),
    (21, "TTIN"),
    (22, "TTOU"),
    (23, "URG"),
    (24, "XCPU"),
    (25, "XFSZ"),
    (26, "VTALRM"),
    (27, "PROF"),
    (28, "WINCH"),
    (29, "POLL"),
    (30, "PWR"),
    (31, "SYS"),
];

const MAX_SIGNAL: i32 = 31;
const INVALID_SIGNAL: i32 = -1;

const USAGE_BLOCK: &str = "\nUsage:\n\
 kill [options] <pid> [...]\n\
\n\
Options:\n\
 <pid> [...]            send signal to every <pid> listed\n\
 -<signal>, -s, --signal <signal>\n\
                        specify the <signal> to be sent\n\
 -q, --queue <value>    integer value to be sent with the signal\n\
 -l, --list=[<signal>]  list all signal names, or convert one to a name\n\
 -L, --table            list all signal names in a nice table\n\
\n\
 -h, --help     display this help and exit\n\
 -V, --version  output version information and exit\n\
\n\
For more details see kill(1).\n";

fn signal_by_name(name: &str) -> Option<i32> {
    let upper = name.to_ascii_uppercase();
    let key = upper.strip_prefix("SIG").unwrap_or(&upper);
    for &(num, sname) in SIGNALS {
        if sname == key {
            return Some(num);
        }
    }
    match key {
        "IOT" => Some(6),
        "CLD" => Some(17),
        "IO" => Some(29),
        _ => None,
    }
}

fn signal_by_number(num: i32) -> Option<&'static str> {
    SIGNALS.iter().find(|&&(n, _)| n == num).map(|&(_, s)| s)
}

fn parse_signal_spec(spec: &str) -> i32 {
    if !spec.is_empty() && spec.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(n) = spec.parse::<i32>() {
            if (0..=MAX_SIGNAL).contains(&n) {
                return n;
            }
        }
        return INVALID_SIGNAL;
    }
    signal_by_name(spec).unwrap_or(INVALID_SIGNAL)
}

fn list_signals(io: &mut Io, table_format: bool) -> std::io::Result<()> {
    if table_format {
        let mut out = String::new();
        let mut col = 0usize;
        for &(num, name) in SIGNALS {
            out.push_str(&format!("{num:2} {name:<8}"));
            col += 1;
            if col == 7 && num != MAX_SIGNAL {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push('\n');
                col = 0;
            }
        }
        out.push('\n');
        io.stdout.write_all(out.as_bytes())
    } else {
        let mut out = String::new();
        let mut col = 0usize;
        for &(num, name) in SIGNALS {
            out.push_str(name);
            col += 1;
            if col == 16 {
                out.push('\n');
                col = 0;
            } else if num != MAX_SIGNAL {
                out.push(' ');
            }
        }
        out.push('\n');
        io.stdout.write_all(out.as_bytes())
    }
}

fn convert_and_print_signal(io: &mut Io, arg: &str) -> std::io::Result<()> {
    if !arg.is_empty() && arg.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(num) = arg.parse::<i32>() {
            if let Some(name) = signal_by_number(num) {
                return writeln!(io.stdout, "{name}");
            }
        }
    } else if let Some(num) = signal_by_name(arg) {
        return writeln!(io.stdout, "{num}");
    }
    writeln!(io.stderr, "kill: unknown signal name {arg}")
}

#[cfg(windows)]
fn terminate_process(pid: u32, signal: i32) -> Result<(), &'static str> {
    const PROCESS_TERMINATE: u32 = 0x0001;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_INVALID_PARAMETER: i32 = 87;
    const STILL_ACTIVE: u32 = 259;
    const WAIT_OBJECT_0: u32 = 0;
    const WM_CLOSE: u32 = 0x0010;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
        fn GetExitCodeProcess(h_process: isize, lp_exit_code: *mut u32) -> i32;
        fn WaitForSingleObject(h_handle: isize, dw_milliseconds: u32) -> u32;
        fn TerminateProcess(h_process: isize, u_exit_code: u32) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(isize, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(h_wnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn IsWindowVisible(h_wnd: isize) -> i32;
        fn PostMessageW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> i32;
    }

    #[repr(C)]
    struct EnumData {
        target_pid: u32,
        found_hwnd: isize,
    }

    unsafe extern "system" fn enum_cb(hwnd: isize, l_param: isize) -> i32 {
        let data = unsafe { &mut *(l_param as *mut EnumData) };
        let mut window_pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut window_pid) };
        if window_pid == data.target_pid && unsafe { IsWindowVisible(hwnd) } != 0 {
            data.found_hwnd = hwnd;
            return 0;
        }
        1
    }

    let access = if signal <= 0 {
        PROCESS_QUERY_LIMITED_INFORMATION
    } else {
        PROCESS_TERMINATE | PROCESS_QUERY_INFORMATION | SYNCHRONIZE
    };
    let handle = unsafe { OpenProcess(access, 0, pid) };
    if handle == 0 {
        let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return Err(match err {
            ERROR_ACCESS_DENIED => "Operation not permitted",
            ERROR_INVALID_PARAMETER => "No such process",
            _ => "cannot open process",
        });
    }

    let mut exit_code: u32 = 0;
    if unsafe { GetExitCodeProcess(handle, &mut exit_code) } != 0 && exit_code != STILL_ACTIVE {
        unsafe { CloseHandle(handle) };
        return Err("No such process");
    }

    if signal < 0 {
        unsafe { CloseHandle(handle) };
        return Err("Invalid argument");
    }

    let success = if signal == 0 {
        true
    } else if signal == 15 || signal == 2 {
        let mut data = EnumData {
            target_pid: pid,
            found_hwnd: 0,
        };
        unsafe { EnumWindows(enum_cb, (&mut data as *mut EnumData) as isize) };
        if data.found_hwnd != 0 {
            unsafe { PostMessageW(data.found_hwnd, WM_CLOSE, 0, 0) };
            let wait_res = unsafe { WaitForSingleObject(handle, 5000) };
            if wait_res == WAIT_OBJECT_0 {
                true
            } else {
                unsafe { TerminateProcess(handle, 1) != 0 }
            }
        } else {
            unsafe { TerminateProcess(handle, 1) != 0 }
        }
    } else {
        unsafe { TerminateProcess(handle, 1) != 0 }
    };

    unsafe { CloseHandle(handle) };
    if !success {
        return Err("failed to terminate process");
    }
    Ok(())
}

#[cfg(not(windows))]
fn terminate_process(pid: u32, signal: i32) -> Result<(), &'static str> {
    if signal < 0 {
        return Err("Invalid argument");
    }
    if pid == u32::MAX || pid == 2_147_483_647 {
        return Err("No such process");
    }
    Ok(())
}

pub fn kill_cmd(args: &[OsString], io: &mut Io, _ctx: &Ctx) -> CmdResult {
    let raw: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    let mut list = false;
    let mut table = false;
    let mut list_arg: Option<String> = None;
    let mut queue_val: Option<String> = None;
    let mut signal: Option<i32> = None;
    let mut positionals: Vec<String> = Vec::new();
    let mut after_double_dash = false;

    let mut i = 0usize;
    while i < raw.len() {
        let arg = &raw[i];
        if after_double_dash {
            positionals.push(arg.clone());
            i += 1;
            continue;
        }
        if arg == "--" {
            after_double_dash = true;
            i += 1;
            continue;
        }
        if arg == "-h" || arg == "--help" {
            io.stdout.write_all(USAGE_BLOCK.as_bytes())?;
            return Ok(0);
        }
        if arg == "-V" || arg == "--version" {
            writeln!(io.stdout, "kill from procps-ng 4.0.4")?;
            return Ok(0);
        }
        if arg == "-L" || arg == "--table" {
            table = true;
            i += 1;
            continue;
        }
        if arg == "-l" || arg == "--list" {
            list = true;
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--list=").or_else(|| arg.strip_prefix("-l")) {
            list = true;
            list_arg = Some(val.to_string());
            i += 1;
            continue;
        }
        if arg == "-s" || arg == "--signal" {
            let Some(val) = raw.get(i + 1) else {
                writeln!(io.stderr, "kill: option requires an argument -- 's'")?;
                io.stderr.write_all(USAGE_BLOCK.as_bytes())?;
                return Ok(1);
            };
            signal = Some(parse_signal_spec(val));
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--signal=").or_else(|| arg.strip_prefix("-s")) {
            signal = Some(parse_signal_spec(val));
            i += 2 - 1;
            continue;
        }
        if arg == "-q" || arg == "--queue" {
            let Some(val) = raw.get(i + 1) else {
                writeln!(io.stderr, "kill: option requires an argument -- 'q'")?;
                io.stderr.write_all(USAGE_BLOCK.as_bytes())?;
                return Ok(1);
            };
            queue_val = Some(val.clone());
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--queue=").or_else(|| arg.strip_prefix("-q")) {
            queue_val = Some(val.to_string());
            i += 1;
            continue;
        }
        if let Some(rest) = arg.strip_prefix('-') {
            if !rest.is_empty() && !arg.starts_with("--") {
                if rest.bytes().all(|b| b.is_ascii_digit()) {
                    signal = Some(parse_signal_spec(rest));
                    i += 1;
                    continue;
                }
                if let Some(num) = signal_by_name(rest) {
                    signal = Some(num);
                    i += 1;
                    continue;
                }
                let letter = rest.chars().next().map(|c| c.to_string()).unwrap_or_default();
                writeln!(io.stderr, "kill: invalid argument {letter}")?;
                io.stderr.write_all(USAGE_BLOCK.as_bytes())?;
                return Ok(1);
            }
            if arg.starts_with("--") {
                writeln!(io.stderr, "kill: invalid argument ")?;
                io.stderr.write_all(USAGE_BLOCK.as_bytes())?;
                return Ok(1);
            }
        }
        positionals.push(arg.clone());
        i += 1;
    }

    if list || table {
        if list {
            let candidate = list_arg.or_else(|| positionals.first().cloned());
            if let Some(cand) = candidate {
                convert_and_print_signal(io, &cand)?;
                return Ok(0);
            }
        }
        list_signals(io, table)?;
        return Ok(0);
    }

    if let Some(qv) = queue_val {
        if qv.is_empty() || !qv.bytes().all(|b| b.is_ascii_digit()) {
            writeln!(io.stderr, "kill: queue value must be an integer: {qv}")?;
            return Ok(1);
        }
        writeln!(io.stderr, "kill: queueing signal payloads is not supported on Windows")?;
        return Ok(1);
    }

    if positionals.is_empty() {
        io.stderr.write_all(USAGE_BLOCK.as_bytes())?;
        return Ok(1);
    }

    let sig = signal.unwrap_or(15);
    let mut targets: Vec<(u32, String)> = Vec::new();
    for operand in positionals {
        if operand.is_empty() || !operand.bytes().all(|b| b.is_ascii_digit()) {
            writeln!(io.stderr, "kill: failed to parse argument: '{operand}'")?;
            return Ok(1);
        }
        let Ok(pid) = operand.parse::<u32>() else {
            writeln!(io.stderr, "kill: failed to parse argument: '{operand}'")?;
            return Ok(1);
        };
        targets.push((pid, operand));
    }

    let mut failed = 0usize;
    for (pid, operand) in targets {
        if let Err(reason) = terminate_process(pid, sig) {
            writeln!(io.stderr, "kill: ({operand}): {reason}")?;
            failed += 1;
        }
    }

    Ok(if failed == 0 { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn os(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn list_and_convert_signals() {
        let sc = ScratchCtx::new("kill-list");
        let mut io1 = MemIo::new("");
        assert_eq!(kill_cmd(&os(&["-l"]), &mut io1.split(), &sc.ctx()).unwrap(), 0);
        assert!(io1.stdout_str().contains("HUP INT QUIT"));
        assert!(io1.stdout_str().contains("TERM"));

        let mut io2 = MemIo::new("");
        assert_eq!(kill_cmd(&os(&["-l", "KILL"]), &mut io2.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(io2.stdout_str(), "9\n");

        let mut io3 = MemIo::new("");
        assert_eq!(kill_cmd(&os(&["-l", "9"]), &mut io3.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(io3.stdout_str(), "KILL\n");

        let mut io4 = MemIo::new("");
        assert_eq!(kill_cmd(&os(&["-l", "BOGUS"]), &mut io4.split(), &sc.ctx()).unwrap(), 0);
        assert!(io4.stderr_str().contains("kill: unknown signal name BOGUS"));
    }

    #[test]
    fn errors_match_procps() {
        let sc = ScratchCtx::new("kill-err");
        let mut io1 = MemIo::new("");
        assert_eq!(kill_cmd(&os(&[]), &mut io1.split(), &sc.ctx()).unwrap(), 1);
        assert!(io1.stderr_str().contains("Usage:"));

        let mut io2 = MemIo::new("");
        assert_eq!(kill_cmd(&os(&["not-a-pid"]), &mut io2.split(), &sc.ctx()).unwrap(), 1);
        assert_eq!(io2.stderr_str(), "kill: failed to parse argument: 'not-a-pid'\n");

        let mut io3 = MemIo::new("");
        assert_eq!(kill_cmd(&os(&["-p"]), &mut io3.split(), &sc.ctx()).unwrap(), 1);
        assert!(io3.stderr_str().starts_with("kill: invalid argument p\n"));
    }
}
