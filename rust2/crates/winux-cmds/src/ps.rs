//! `ps` — report a snapshot of the current processes (#1488).
//!
//! `std`-only + Win32 FFI on Windows, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::io::Write;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('e'), long: "", takes_value: false },
    OptSpec { short: Some('A'), long: "", takes_value: false },
    OptSpec { short: Some('a'), long: "", takes_value: false },
    OptSpec { short: Some('f'), long: "", takes_value: false },
    OptSpec { short: Some('l'), long: "", takes_value: false },
    OptSpec { short: Some('u'), long: "", takes_value: false },
    OptSpec { short: Some('p'), long: "pid", takes_value: true },
    OptSpec { short: Some('o'), long: "format", takes_value: true },
    OptSpec { short: None, long: "user", takes_value: true },
    OptSpec { short: Some('x'), long: "", takes_value: false },
    OptSpec { short: Some('w'), long: "", takes_value: false },
    OptSpec { short: None, long: "no-headers", takes_value: false },
    OptSpec { short: Some('W'), long: "windows", takes_value: false },
    OptSpec { short: None, long: "sort", takes_value: true },
    OptSpec { short: Some('V'), long: "version", takes_value: false },
];

const PS_HELP: &str = "\
Usage: ps [options]

Report a snapshot of the current processes.

  -e, -A                select all processes
  -a                    select all processes with a session
  -f                    do full-format listing
  -l                    long format
  -u                    display user-oriented format
  -p, --pid=PIDLIST     select processes by process ID
  -o, --format=FORMAT   select output fields
      --user=USER       filter processes by user name
  -x                    lift the tty restriction
  -w                    wide output
      --no-headers      print no header line
  -W, --windows         show Windows processes
      --sort=SPEC       sort by column (pid, rss, mem, name)
  -V, --version         output version information and exit
      --help            display this help and exit
";

#[derive(Clone, Default)]
struct ProcessInfo {
    pid: u32,
    ppid: u32,
    name: String,
    full_path: String,
    user: String,
    command_line: String,
    create_time_100ns: u64,
    cpu_time_100ns: u64,
    working_set_size: u64,
    private_bytes: u64,
    uid: u32,
    session_id: u32,
    has_console: bool,
    stime_str: String,
    start_hhmm: String,
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::ffi::{c_void, OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemTime {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessBasicInformation {
        reserved1: *const c_void,
        peb_base_address: *const c_void,
        reserved2: [*const c_void; 2],
        unique_process_id: usize,
        reserved3: *const c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
        fn Process32FirstW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn CloseHandle(hObject: isize) -> i32;
        fn ProcessIdToSessionId(dwProcessId: u32, pSessionId: *mut u32) -> i32;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentProcess() -> isize;
        fn QueryFullProcessImageNameW(
            hProcess: isize,
            dwFlags: u32,
            lpExeName: *mut u16,
            lpdwSize: *mut u32,
        ) -> i32;
        fn GetProcessTimes(
            hProcess: isize,
            lpCreationTime: *mut FileTime,
            lpExitTime: *mut FileTime,
            lpKernelTime: *mut FileTime,
            lpUserTime: *mut FileTime,
        ) -> i32;
        fn ReadProcessMemory(
            hProcess: isize,
            lpBaseAddress: *const c_void,
            lpBuffer: *mut c_void,
            nSize: usize,
            lpNumberOfBytesRead: *mut usize,
        ) -> i32;
        fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
        fn GetProcAddress(hModule: isize, lpProcName: *const u8) -> *const c_void;
        fn FileTimeToLocalFileTime(lpFileTime: *const FileTime, lpLocalFileTime: *mut FileTime) -> i32;
        fn FileTimeToSystemTime(lpFileTime: *const FileTime, lpSystemTime: *mut SystemTime) -> i32;
        fn GetLocalTime(lpSystemTime: *mut SystemTime);
        fn GetSystemTimeAsFileTime(lpSystemTimeAsFileTime: *mut FileTime);
        fn GlobalMemoryStatusEx(lpBuffer: *mut MemoryStatusEx) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(ProcessHandle: isize, DesiredAccess: u32, TokenHandle: *mut isize) -> i32;
        fn GetTokenInformation(
            TokenHandle: isize,
            TokenInformationClass: u32,
            TokenInformation: *mut c_void,
            TokenInformationLength: u32,
            ReturnLength: *mut u32,
        ) -> i32;
        fn GetSidSubAuthorityCount(pSid: *const c_void) -> *const u8;
        fn GetSidSubAuthority(pSid: *const c_void, nSubAuthority: u32) -> *const u32;
        fn LookupAccountSidW(
            lpSystemName: *const u16,
            Sid: *const c_void,
            Name: *mut u16,
            cchName: *mut u32,
            ReferencedDomainName: *mut u16,
            cchReferencedDomainName: *mut u32,
            peUse: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        #[link_name = "K32GetProcessMemoryInfo"]
        fn GetProcessMemoryInfo(
            Process: isize,
            ppsmemCounters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    type NtQueryInfoProcessFn =
        unsafe extern "system" fn(isize, u32, *mut c_void, u32, *mut u32) -> i32;

    fn from_wide_z(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..len])
            .to_string_lossy()
            .into_owned()
    }

    fn ft_to_u64(ft: FileTime) -> u64 {
        ((ft.high as u64) << 32) | (ft.low as u64)
    }

    pub fn current_pid() -> u32 {
        unsafe { GetCurrentProcessId() }
    }

    pub fn current_session_id() -> u32 {
        let mut sid = 0u32;
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut sid) };
        sid
    }

    pub fn current_user() -> String {
        get_process_user(unsafe { GetCurrentProcess() }).0
    }

    pub fn now_100ns() -> u64 {
        let mut ft = FileTime::default();
        unsafe { GetSystemTimeAsFileTime(&mut ft) };
        ft_to_u64(ft)
    }

    pub fn total_physical_memory() -> u64 {
        let mut mem = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 {
            mem.ull_total_phys
        } else {
            0
        }
    }

    fn get_process_user(h_proc: isize) -> (String, u32) {
        let mut h_tok = 0isize;
        if unsafe { OpenProcessToken(h_proc, 0x0008, &mut h_tok) } == 0 {
            return ("UNKNOWN".to_string(), 0);
        }
        let mut size = 0u32;
        unsafe { GetTokenInformation(h_tok, 1, std::ptr::null_mut(), 0, &mut size) };
        if size == 0 {
            unsafe { CloseHandle(h_tok) };
            return ("UNKNOWN".to_string(), 0);
        }
        let mut buf = vec![0u8; size as usize];
        if unsafe {
            GetTokenInformation(h_tok, 1, buf.as_mut_ptr() as *mut c_void, size, &mut size)
        } == 0
        {
            unsafe { CloseHandle(h_tok) };
            return ("UNKNOWN".to_string(), 0);
        }
        let sid_ptr = unsafe { *(buf.as_ptr() as *const *const c_void) };
        let mut rid = 0u32;
        let cnt_ptr = unsafe { GetSidSubAuthorityCount(sid_ptr) };
        if !cnt_ptr.is_null() {
            let cnt = unsafe { *cnt_ptr };
            if cnt > 0 {
                let sub = unsafe { GetSidSubAuthority(sid_ptr, (cnt - 1) as u32) };
                if !sub.is_null() {
                    rid = unsafe { *sub };
                }
            }
        }
        let mut name = [0u16; 256];
        let mut domain = [0u16; 256];
        let mut name_len = 256u32;
        let mut domain_len = 256u32;
        let mut use_type = 0u32;
        let ok = unsafe {
            LookupAccountSidW(
                std::ptr::null(),
                sid_ptr,
                name.as_mut_ptr(),
                &mut name_len,
                domain.as_mut_ptr(),
                &mut domain_len,
                &mut use_type,
            )
        };
        unsafe { CloseHandle(h_tok) };
        if ok != 0 {
            (
                OsString::from_wide(&name[..name_len as usize])
                    .to_string_lossy()
                    .into_owned(),
                rid,
            )
        } else {
            ("UNKNOWN".to_string(), rid)
        }
    }

    fn get_process_command_line(pid: u32) -> String {
        let h_proc = unsafe { OpenProcess(0x1010, 0, pid) };
        if h_proc == 0 || h_proc == -1 {
            return String::new();
        }
        let wname: Vec<u16> = OsStr::new("ntdll.dll").encode_wide().chain(Some(0)).collect();
        let ntdll = unsafe { GetModuleHandleW(wname.as_ptr()) };
        let mut out = String::new();
        if ntdll != 0 {
            let fn_ptr =
                unsafe { GetProcAddress(ntdll, b"NtQueryInformationProcess\0".as_ptr()) };
            if !fn_ptr.is_null() {
                let func: NtQueryInfoProcessFn = unsafe { std::mem::transmute(fn_ptr) };
                let mut pbi = ProcessBasicInformation::default();
                let mut len = 0u32;
                let st = unsafe {
                    func(
                        h_proc,
                        0,
                        &mut pbi as *mut ProcessBasicInformation as *mut c_void,
                        std::mem::size_of::<ProcessBasicInformation>() as u32,
                        &mut len,
                    )
                };
                if st == 0 && !pbi.peb_base_address.is_null() {
                    let mut pparams: *const c_void = std::ptr::null();
                    let mut read = 0usize;
                    let ok1 = unsafe {
                        ReadProcessMemory(
                            h_proc,
                            (pbi.peb_base_address as *const u8).add(0x20) as *const c_void,
                            &mut pparams as *mut *const c_void as *mut c_void,
                            std::mem::size_of::<*const c_void>(),
                            &mut read,
                        )
                    };
                    if ok1 != 0 && !pparams.is_null() {
                        let mut cmd = UnicodeString::default();
                        let ok2 = unsafe {
                            ReadProcessMemory(
                                h_proc,
                                (pparams as *const u8).add(0x70) as *const c_void,
                                &mut cmd as *mut UnicodeString as *mut c_void,
                                std::mem::size_of::<UnicodeString>(),
                                &mut read,
                            )
                        };
                        if ok2 != 0 && cmd.length > 0 && !cmd.buffer.is_null() && cmd.length <= 32768
                        {
                            let nchars = (cmd.length as usize) / 2;
                            let mut wbuf = vec![0u16; nchars];
                            if unsafe {
                                ReadProcessMemory(
                                    h_proc,
                                    cmd.buffer as *const c_void,
                                    wbuf.as_mut_ptr() as *mut c_void,
                                    cmd.length as usize,
                                    &mut read,
                                )
                            } != 0
                            {
                                out = OsString::from_wide(&wbuf)
                                    .to_string_lossy()
                                    .into_owned();
                            }
                        }
                    }
                }
            }
        }
        unsafe { CloseHandle(h_proc) };
        out
    }

    fn format_ft(ft: FileTime) -> (String, String) {
        if ft.low == 0 && ft.high == 0 {
            return (String::new(), "00:00".to_string());
        }
        let mut sys = SystemTime::default();
        let start_hhmm = if unsafe { FileTimeToSystemTime(&ft, &mut sys) } != 0 {
            format!("{:02}:{:02}", sys.w_hour, sys.w_minute)
        } else {
            "00:00".to_string()
        };
        let mut local_ft = FileTime::default();
        let mut st = SystemTime::default();
        if unsafe { FileTimeToLocalFileTime(&ft, &mut local_ft) } == 0
            || unsafe { FileTimeToSystemTime(&local_ft, &mut st) } == 0
        {
            return (String::new(), start_hhmm);
        }
        let mut now = SystemTime::default();
        unsafe { GetLocalTime(&mut now) };
        let stime = if st.w_year == now.w_year
            && st.w_month == now.w_month
            && st.w_day == now.w_day
        {
            format!("{:02}:{:02}:{:02}", st.w_hour, st.w_minute, st.w_second)
        } else {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let m = MONTHS
                .get((st.w_month.saturating_sub(1)) as usize)
                .unwrap_or(&"Jan");
            format!("{m} {:2}", st.w_day)
        };
        (stime, start_hhmm)
    }

    pub fn enumerate_processes() -> Result<Vec<ProcessInfo>, &'static str> {
        let snap = unsafe { CreateToolhelp32Snapshot(0x00000002, 0) };
        if snap == -1 {
            return Err("Failed to create process snapshot");
        }
        let mut pe = unsafe { std::mem::zeroed::<ProcessEntry32W>() };
        pe.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if unsafe { Process32FirstW(snap, &mut pe) } == 0 {
            unsafe { CloseHandle(snap) };
            return Err("Failed to get first process");
        }

        let mut list = Vec::new();
        loop {
            let pid = pe.th32_process_id;
            let name = from_wide_z(&pe.sz_exe_file);
            let mut session_id = 0u32;
            let has_console =
                unsafe { ProcessIdToSessionId(pid, &mut session_id) } != 0 && session_id != 0;

            let mut info = ProcessInfo {
                pid,
                ppid: pe.th32_parent_process_id,
                name: name.clone(),
                session_id,
                has_console,
                start_hhmm: "00:00".to_string(),
                ..Default::default()
            };

            let h_proc = unsafe { OpenProcess(0x1010, 0, pid) };
            if h_proc != 0 && h_proc != -1 {
                let (user, uid) = get_process_user(h_proc);
                info.user = user;
                info.uid = uid;

                let mut path_buf = [0u16; 520];
                let mut sz = path_buf.len() as u32;
                if unsafe {
                    QueryFullProcessImageNameW(h_proc, 0, path_buf.as_mut_ptr(), &mut sz)
                } != 0
                {
                    info.full_path = OsString::from_wide(&path_buf[..sz as usize])
                        .to_string_lossy()
                        .into_owned();
                }

                let mut ct = FileTime::default();
                let mut et = FileTime::default();
                let mut kt = FileTime::default();
                let mut ut = FileTime::default();
                if unsafe { GetProcessTimes(h_proc, &mut ct, &mut et, &mut kt, &mut ut) } != 0 {
                    info.create_time_100ns = ft_to_u64(ct);
                    info.cpu_time_100ns = ft_to_u64(kt) + ft_to_u64(ut);
                    let (stime, start_hhmm) = format_ft(ct);
                    info.stime_str = stime;
                    info.start_hhmm = start_hhmm;
                }

                let mut pmc = ProcessMemoryCountersEx {
                    cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
                    ..Default::default()
                };
                if unsafe {
                    GetProcessMemoryInfo(
                        h_proc,
                        &mut pmc,
                        std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
                    )
                } != 0
                {
                    info.working_set_size = pmc.working_set_size as u64;
                    info.private_bytes = pmc.private_usage as u64;
                }
                unsafe { CloseHandle(h_proc) };
            }

            if pid != 0 && pid != 4 {
                info.command_line = get_process_command_line(pid);
            }
            if info.command_line.is_empty() {
                info.command_line = info.name.clone();
            }

            list.push(info);
            if unsafe { Process32NextW(snap, &mut pe) } == 0 {
                break;
            }
        }
        unsafe { CloseHandle(snap) };
        Ok(list)
    }
}

#[cfg(not(windows))]
mod win32 {
    use super::*;

    pub fn current_pid() -> u32 {
        std::process::id()
    }

    pub fn current_session_id() -> u32 {
        1
    }

    pub fn current_user() -> String {
        "user".to_string()
    }

    pub fn now_100ns() -> u64 {
        0
    }

    pub fn total_physical_memory() -> u64 {
        1024 * 1024 * 1024
    }

    pub fn enumerate_processes() -> Result<Vec<ProcessInfo>, &'static str> {
        Ok(vec![ProcessInfo {
            pid: std::process::id(),
            ppid: 1,
            name: "winux".to_string(),
            full_path: "/usr/bin/winux".to_string(),
            user: "user".to_string(),
            command_line: "winux".to_string(),
            uid: 1000,
            session_id: 1,
            has_console: true,
            stime_str: "00:00:00".to_string(),
            start_hhmm: "00:00".to_string(),
            ..Default::default()
        }])
    }
}

fn split_ps_list(text: &str) -> Vec<&str> {
    text.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect()
}

fn format_etime(seconds: u64) -> String {
    let days = seconds / 86400;
    let rem = seconds % 86400;
    let hours = rem / 3600;
    let minutes = (rem % 3600) / 60;
    let secs = rem % 60;
    if days > 0 {
        format!("{days}-{hours:02}:{minutes:02}:{secs:02}")
    } else if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

fn ps_command_text(proc: &ProcessInfo, ctx: &Ctx) -> String {
    let raw = if proc.full_path.is_empty() {
        proc.name.as_str()
    } else {
        proc.full_path.as_str()
    };
    winux_core::path::shell_tree_display(ctx.env, raw, false).unwrap_or_else(|| raw.to_string())
}

pub fn ps_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("ps", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{PS_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) || p.has("version") {
        write!(io.stdout, "{}", gnuhelp::coreutils_version("ps", "WinuxCmd"))?;
        return Ok(0);
    }

    let mut all_processes = p.has("e") || p.has("A");
    let mut select_associated = p.has("a");
    let mut lift_tty = p.has("x");
    let windows_listing = p.has("windows");
    let mut full_format = p.has("f");
    let mut long_format = p.has("l");
    let mut user_format = p.has("u");
    let user_filter = p.value_of("user").unwrap_or("").to_string();
    let mut wide_output = p.has("w");
    let no_headers = p.has("no-headers");
    let sort_key = p.value_of("sort").unwrap_or("").to_string();

    let mut pid_filter: Vec<u32> = Vec::new();
    for (k, v) in &p.values {
        if k == "pid" {
            for tok in split_ps_list(v) {
                match tok.parse::<u32>() {
                    Ok(pid) => pid_filter.push(pid),
                    Err(_) => {
                        writeln!(io.stderr, "ps: invalid process ID: {tok}")?;
                        return Ok(1);
                    }
                }
            }
        }
    }

    let mut format_fields: Vec<String> = Vec::new();
    for (k, v) in &p.values {
        if k == "format" {
            for tok in split_ps_list(v) {
                let field = tok.to_ascii_lowercase();
                if !matches!(
                    field.as_str(),
                    "pid" | "ppid" | "comm" | "args" | "user" | "etime" | "rss" | "pmem" | "pcpu"
                ) {
                    writeln!(io.stderr, "ps: unsupported format field: {tok}")?;
                    return Ok(1);
                }
                format_fields.push(field);
            }
        }
    }

    for pos in &p.positionals {
        let tok = pos.to_string_lossy();
        if !tok.is_empty() && tok.bytes().all(|b| b.is_ascii_digit() || b == b',') {
            for item in split_ps_list(&tok) {
                match item.parse::<u32>() {
                    Ok(pid) => pid_filter.push(pid),
                    Err(_) => {
                        writeln!(io.stderr, "ps: invalid process ID: {item}")?;
                        return Ok(1);
                    }
                }
            }
            continue;
        }
        if tok.is_empty() || !tok.bytes().all(|b| b"aefluwxyj".contains(&b)) {
            writeln!(io.stderr, "ps: process ID list syntax error")?;
            return Ok(1);
        }
        for c in tok.bytes() {
            match c {
                b'a' => select_associated = true,
                b'e' => all_processes = true,
                b'f' => full_format = true,
                b'l' => long_format = true,
                b'u' => user_format = true,
                b'w' => wide_output = true,
                b'x' => lift_tty = true,
                _ => {}
            }
        }
    }

    let mut processes = match win32::enumerate_processes() {
        Ok(v) => v,
        Err(e) => {
            writeln!(io.stderr, "ps: {e}")?;
            return Ok(1);
        }
    };

    if !user_filter.is_empty() {
        processes.retain(|pr| pr.user == user_filter);
    }
    if !pid_filter.is_empty() {
        processes.retain(|pr| pid_filter.contains(&pr.pid));
    }

    if !all_processes && !windows_listing && pid_filter.is_empty() {
        let my_session = win32::current_session_id();
        let target_user = if !user_filter.is_empty() {
            user_filter.clone()
        } else if select_associated {
            String::new()
        } else {
            win32::current_user()
        };
        processes.retain(|pr| {
            if select_associated {
                return pr.has_console;
            }
            if !lift_tty && pr.session_id != my_session {
                return false;
            }
            if !target_user.is_empty() && pr.user != target_user {
                return false;
            }
            true
        });
    }

    match sort_key.as_str() {
        "-pid" => processes.sort_by(|a, b| b.pid.cmp(&a.pid)),
        "mem" | "+mem" | "rss" | "+rss" => {
            processes.sort_by(|a, b| a.working_set_size.cmp(&b.working_set_size))
        }
        "-mem" | "-rss" => {
            processes.sort_by(|a, b| b.working_set_size.cmp(&a.working_set_size))
        }
        "name" | "+name" => processes.sort_by(|a, b| a.name.cmp(&b.name)),
        "-name" => processes.sort_by(|a, b| b.name.cmp(&a.name)),
        _ => processes.sort_by(|a, b| a.pid.cmp(&b.pid)),
    }

    if !format_fields.is_empty() {
        if !no_headers {
            let hdrs: Vec<&str> = format_fields
                .iter()
                .map(|f| match f.as_str() {
                    "pid" => "PID",
                    "ppid" => "PPID",
                    "comm" | "args" => "COMMAND",
                    "user" => "USER",
                    "etime" => "ELAPSED",
                    "rss" => "RSS",
                    "pmem" => "%MEM",
                    "pcpu" => "%CPU",
                    other => other,
                })
                .collect();
            writeln!(io.stdout, "{}", hdrs.join(" "))?;
        }
        let total_mem = win32::total_physical_memory();
        let now = win32::now_100ns();
        for pr in &processes {
            let elapsed = if pr.create_time_100ns > 0 && now > pr.create_time_100ns {
                (now - pr.create_time_100ns) / 10_000_000
            } else {
                0
            };
            let vals: Vec<String> = format_fields
                .iter()
                .map(|f| match f.as_str() {
                    "pid" => pr.pid.to_string(),
                    "ppid" => pr.ppid.to_string(),
                    "comm" => pr.name.clone(),
                    "args" => pr.command_line.clone(),
                    "user" => pr.user.clone(),
                    "etime" => format_etime(elapsed),
                    "rss" => (pr.working_set_size / 1024).to_string(),
                    "pmem" => {
                        let pct = if total_mem == 0 {
                            0.0
                        } else {
                            (pr.working_set_size as f64) * 100.0 / (total_mem as f64)
                        };
                        format!("{pct:.1}")
                    }
                    "pcpu" => {
                        let pct = if elapsed == 0 {
                            0.0
                        } else {
                            ((pr.cpu_time_100ns as f64) / 10_000_000.0) * 100.0 / (elapsed as f64)
                        };
                        format!("{pct:.1}")
                    }
                    _ => String::new(),
                })
                .collect();
            writeln!(io.stdout, "{}", vals.join(" "))?;
        }
    } else if full_format {
        if !no_headers {
            writeln!(io.stdout, "UID        PID  PPID  C STIME TTY          TIME CMD")?;
        }
        for pr in &processes {
            let uid: String = pr.user.chars().take(10).collect();
            let total_sec = pr.cpu_time_100ns / 10_000_000;
            writeln!(
                io.stdout,
                "{:<11}{:5} {:5}  0 {} ?        {:02}:{:02}:{:02} {}",
                uid,
                pr.pid,
                pr.ppid,
                pr.start_hhmm,
                total_sec / 3600,
                (total_sec % 3600) / 60,
                total_sec % 60,
                pr.command_line
            )?;
        }
    } else if user_format || long_format {
        if !no_headers {
            writeln!(
                io.stdout,
                "USER       PID %CPU %MEM    VSZ   RSS TTY      STAT START   TIME COMMAND"
            )?;
        }
        for pr in &processes {
            let user: String = pr.user.chars().take(10).collect();
            let total_sec = pr.cpu_time_100ns / 10_000_000;
            writeln!(
                io.stdout,
                "{:<11}{:5}  0.0  0.0 {:6} {:5} ?        R    {} {:5}:{:02} {}",
                user,
                pr.pid,
                pr.private_bytes / 1024,
                pr.working_set_size / 1024,
                pr.start_hhmm,
                total_sec / 60,
                total_sec % 60,
                pr.command_line
            )?;
        }
    } else {
        if !no_headers {
            writeln!(
                io.stdout,
                "      PID    PPID    PGID     WINPID   TTY         UID    STIME COMMAND"
            )?;
        }
        for pr in &processes {
            let mut cmd = ps_command_text(pr, ctx);
            if !wide_output && cmd.len() > 80 {
                cmd = format!("{}...", &cmd[..77]);
            }
            writeln!(
                io.stdout,
                "{:9} {:7} {:7} {:10}  {:<8} {:7} {:>8} {}",
                pr.pid, pr.ppid, 0u32, pr.pid, "?", pr.uid, pr.stime_str, cmd
            )?;
        }
    }
    let _ = win32::current_pid();
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn ps_default_and_custom_format() {
        let sb = ScratchCtx::new("ps");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = ps_cmd(&os(&["-e"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(h.out().contains("PID"));

        let mut h2 = MemIo::new("");
        let mut io2 = h2.split();
        let rc2 = ps_cmd(&os(&["-e", "-o", "pid,comm", "--no-headers"]), &mut io2, &ctx).unwrap();
        assert_eq!(rc2, 0);
        assert!(!h2.out().is_empty());
    }
}
