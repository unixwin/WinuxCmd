//! `lsof` — list open files and internet sockets for running processes (#1488).
//!
//! `std`-only + Win32 FFI on Windows, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::io::Write;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('p'), long: "pid", takes_value: true },
    OptSpec { short: Some('a'), long: "all", takes_value: false },
    OptSpec { short: Some('d'), long: "descriptor", takes_value: true },
    OptSpec { short: Some('i'), long: "internet", takes_value: true },
    OptSpec { short: Some('F'), long: "field", takes_value: false },
    OptSpec { short: Some('n'), long: "numeric", takes_value: false },
    OptSpec { short: None, long: "no-headers", takes_value: false },
    OptSpec { short: Some('P'), long: "no-port-translation", takes_value: false },
    OptSpec { short: Some('t'), long: "timeout-ms", takes_value: true },
    OptSpec { short: Some('u'), long: "user", takes_value: true },
];

const LSOF_HELP: &str = "\
Usage: lsof [options]

List open files for running processes on Windows.

  -p, --pid=PID               list files opened by process id
  -a, --all                   include non-file handles and unnamed entries
  -d, --descriptor=FD         filter by file descriptor number
  -i, --internet[=SPEC]       show internet connections (':PORT', 'PROTO', 'PROTO:PORT')
  -F, --field                 machine-readable field output
  -n, --numeric               do not convert native paths to DOS paths
      --no-headers            print no header line
  -P, --no-port-translation   do not translate port numbers
  -t, --timeout-ms=MS         NtQueryObject timeout in milliseconds
  -u, --user=USER             filter by user (UID or name)
      --help                  display this help and exit
      --version               output version information and exit
";

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LsofEntry {
    pid: u32,
    command: String,
    kind: String,
    name: String,
}

#[derive(Clone, Default)]
struct InternetFilter {
    port: Option<u16>,
    protocol: Option<String>,
}

struct Config {
    pid_filter: Option<u32>,
    descriptor_filter: Option<i32>,
    user_filter: Option<String>,
    show_all: bool,
    internet_only: bool,
    field_mode: bool,
    numeric: bool,
    no_headers: bool,
    timeout_ms: u32,
    inet_filter: Option<InternetFilter>,
}

fn parse_port_str(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v = text.parse::<u32>().ok()?;
    if v == 0 || v > 65535 {
        None
    } else {
        Some(v as u16)
    }
}

fn parse_inet_spec(spec: &str) -> InternetFilter {
    let up = spec.to_ascii_uppercase();
    if let Some(port_str) = up.strip_prefix(':') {
        return InternetFilter {
            port: parse_port_str(port_str),
            protocol: None,
        };
    }
    if let Some(colon) = up.find(':') {
        let proto = up[..colon].to_string();
        let port_str = &up[up.rfind(':').unwrap() + 1..];
        InternetFilter {
            port: parse_port_str(port_str),
            protocol: Some(proto),
        }
    } else {
        InternetFilter {
            port: None,
            protocol: Some(up),
        }
    }
}

fn be_port(v: u32) -> u16 {
    (((v & 0xff) << 8) | ((v >> 8) & 0xff)) as u16
}

fn format_ipv4(addr: u32) -> String {
    if addr == 0 {
        return "*".to_string();
    }
    format!(
        "{}.{}.{}.{}",
        addr & 0xff,
        (addr >> 8) & 0xff,
        (addr >> 16) & 0xff,
        (addr >> 24) & 0xff
    )
}

fn format_ipv6(addr: &[u8; 16], scope_id: u32) -> String {
    if addr.iter().all(|&b| b == 0) {
        return "*".to_string();
    }
    let mut parts = Vec::with_capacity(8);
    for i in 0..8 {
        let g = ((addr[i * 2] as u16) << 8) | (addr[i * 2 + 1] as u16);
        parts.push(format!("{g:04x}"));
    }
    let mut s = parts.join(":");
    if scope_id != 0 {
        s.push('%');
        s.push_str(&scope_id.to_string());
    }
    s
}

fn tcp_state_name(state: u32) -> &'static str {
    match state {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN_SENT",
        4 => "SYN_RECV",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT1",
        7 => "FIN_WAIT2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::{c_void, OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    #[repr(C)]
    struct SystemHandleEntryEx {
        object: *const c_void,
        unique_process_id: usize,
        handle_value: usize,
        granted_access: u32,
        creator_back_trace_index: u16,
        object_type_index: u16,
        handle_attributes: u32,
        reserved: u32,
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
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }

    #[repr(C)]
    struct Luid {
        low_part: u32,
        high_part: i32,
    }

    #[repr(C)]
    struct LuidAndAttributes {
        luid: Luid,
        attributes: u32,
    }

    #[repr(C)]
    struct TokenPrivileges {
        privilege_count: u32,
        privileges: [LuidAndAttributes; 1],
    }

    #[repr(C)]
    struct MibTcpRowOwnerPid {
        dw_state: u32,
        dw_local_addr: u32,
        dw_local_port: u32,
        dw_remote_addr: u32,
        dw_remote_port: u32,
        dw_owning_pid: u32,
    }

    #[repr(C)]
    struct MibUdpRowOwnerPid {
        dw_local_addr: u32,
        dw_local_port: u32,
        dw_owning_pid: u32,
    }

    #[repr(C)]
    struct MibTcp6RowOwnerPid {
        uc_local_addr: [u8; 16],
        dw_local_scope_id: u32,
        dw_local_port: u32,
        uc_remote_addr: [u8; 16],
        dw_remote_scope_id: u32,
        dw_remote_port: u32,
        dw_state: u32,
        dw_owning_pid: u32,
    }

    #[repr(C)]
    struct MibUdp6RowOwnerPid {
        uc_local_addr: [u8; 16],
        dw_local_scope_id: u32,
        dw_local_port: u32,
        dw_owning_pid: u32,
    }

    struct QueryCtx {
        dup_handle: isize,
        query_fn: NtQueryObjectFn,
        info_class: u32,
        text: String,
        success: bool,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
        fn LoadLibraryW(lpLibFileName: *const u16) -> isize;
        fn GetProcAddress(hModule: isize, lpProcName: *const u8) -> *const c_void;
        fn GetCurrentProcess() -> isize;
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn DuplicateHandle(
            hSourceProcessHandle: isize,
            hSourceHandle: isize,
            hTargetProcessHandle: isize,
            lpTargetHandle: *mut isize,
            dwDesiredAccess: u32,
            bInheritHandle: i32,
            dwOptions: u32,
        ) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
        fn GetLastError() -> u32;
        fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
        fn Process32FirstW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn QueryDosDeviceW(lpDeviceName: *const u16, lpTargetPath: *mut u16, ucchMax: u32) -> u32;
        fn CreateThread(
            lpThreadAttributes: *const c_void,
            dwStackSize: usize,
            lpStartAddress: unsafe extern "system" fn(*mut c_void) -> u32,
            lpParameter: *mut c_void,
            dwCreationFlags: u32,
            lpThreadId: *mut u32,
        ) -> isize;
        fn WaitForSingleObject(hHandle: isize, dwMilliseconds: u32) -> u32;
        fn TerminateThread(hThread: isize, dwExitCode: u32) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(ProcessHandle: isize, DesiredAccess: u32, TokenHandle: *mut isize) -> i32;
        fn LookupPrivilegeValueW(
            lpSystemName: *const u16,
            lpName: *const u16,
            lpLuid: *mut Luid,
        ) -> i32;
        fn AdjustTokenPrivileges(
            TokenHandle: isize,
            DisableAllPrivileges: i32,
            NewState: *const TokenPrivileges,
            BufferLength: u32,
            PreviousState: *mut c_void,
            ReturnLength: *mut u32,
        ) -> i32;
    }

    type NtQuerySystemInformationFn =
        unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
    type NtQueryObjectFn =
        unsafe extern "system" fn(isize, u32, *mut c_void, u32, *mut u32) -> i32;
    type GetExtendedTcpTableFn =
        unsafe extern "system" fn(*mut c_void, *mut u32, i32, u32, u32, u32) -> u32;
    type GetExtendedUdpTableFn =
        unsafe extern "system" fn(*mut c_void, *mut u32, i32, u32, u32, u32) -> u32;

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn from_wide_z(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..len])
            .to_string_lossy()
            .into_owned()
    }

    fn enable_debug_privilege() -> bool {
        let mut tok = 0isize;
        if unsafe { OpenProcessToken(GetCurrentProcess(), 0x0028, &mut tok) } == 0 {
            return false;
        }
        let wpriv = to_wide("SeDebugPrivilege");
        let mut luid = Luid {
            low_part: 0,
            high_part: 0,
        };
        if unsafe { LookupPrivilegeValueW(std::ptr::null(), wpriv.as_ptr(), &mut luid) } == 0 {
            unsafe { CloseHandle(tok) };
            return false;
        }
        let tp = TokenPrivileges {
            privilege_count: 1,
            privileges: [LuidAndAttributes {
                luid,
                attributes: 0x00000002,
            }],
        };
        let ok = unsafe {
            AdjustTokenPrivileges(tok, 0, &tp, std::mem::size_of::<TokenPrivileges>() as u32, std::ptr::null_mut(), std::ptr::null_mut())
        };
        let err = unsafe { GetLastError() };
        unsafe { CloseHandle(tok) };
        ok != 0 && err == 0
    }

    fn build_process_name_map() -> HashMap<u32, String> {
        let mut map = HashMap::new();
        let snap = unsafe { CreateToolhelp32Snapshot(0x00000002, 0) };
        if snap == -1 {
            return map;
        }
        let mut pe = unsafe { std::mem::zeroed::<ProcessEntry32W>() };
        pe.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if unsafe { Process32FirstW(snap, &mut pe) } != 0 {
            loop {
                map.insert(pe.th32_process_id, from_wide_z(&pe.sz_exe_file));
                if unsafe { Process32NextW(snap, &mut pe) } == 0 {
                    break;
                }
            }
        }
        unsafe { CloseHandle(snap) };
        map
    }

    fn build_dos_device_map() -> Vec<(String, String)> {
        let mut map = Vec::new();
        let mut target = [0u16; 2048];
        for drive in b'A'..=b'Z' {
            let dstr = format!("{}:", drive as char);
            let wd = to_wide(&dstr);
            let len = unsafe { QueryDosDeviceW(wd.as_ptr(), target.as_mut_ptr(), target.len() as u32) };
            if len == 0 {
                continue;
            }
            map.push((from_wide_z(&target), dstr));
        }
        map
    }

    fn normalize_path(mut path: String, numeric: bool, dos_map: &[(String, String)]) -> String {
        if numeric {
            return path;
        }
        if let Some(rest) = path.strip_prefix(r"\??\") {
            path = rest.to_string();
        }
        for (nt_prefix, dos_prefix) in dos_map {
            if let Some(rest) = path.strip_prefix(nt_prefix.as_str()) {
                return format!("{dos_prefix}{rest}");
            }
        }
        if let Some(rest) = path.strip_prefix(r"\Device\Mup\") {
            return format!(r"\\{rest}");
        }
        path
    }

    unsafe extern "system" fn query_worker(param: *mut c_void) -> u32 {
        let ctx = &mut *(param as *mut QueryCtx);
        let mut size = 2048u32;
        let mut buf = vec![0u8; size as usize];
        let mut need = 0u32;
        for _ in 0..8 {
            let st = (ctx.query_fn)(
                ctx.dup_handle,
                ctx.info_class,
                buf.as_mut_ptr() as *mut c_void,
                size,
                &mut need,
            );
            if st == 0xC0000004u32 as i32 || st == 0x80000005u32 as i32 {
                size = if need > 0 { need + 512 } else { size * 2 };
                buf.resize(size as usize, 0);
                continue;
            }
            if st < 0 {
                ctx.success = false;
                return 2;
            }
            let u = &*(buf.as_ptr() as *const UnicodeString);
            if !u.buffer.is_null() && u.length > 0 {
                let chars = (u.length as usize) / 2;
                let slice = std::slice::from_raw_parts(u.buffer, chars);
                ctx.text = OsString::from_wide(slice).to_string_lossy().into_owned();
            } else {
                ctx.text.clear();
            }
            ctx.success = true;
            return 0;
        }
        ctx.success = false;
        4
    }

    fn query_object_timeout(
        dup_handle: isize,
        query_fn: NtQueryObjectFn,
        info_class: u32,
        timeout_ms: u32,
    ) -> Result<String, bool> {
        let mut ctx = Box::new(QueryCtx {
            dup_handle,
            query_fn,
            info_class,
            text: String::new(),
            success: false,
        });
        let raw_ptr = (&mut *ctx) as *mut QueryCtx as *mut c_void;
        let thread = unsafe {
            CreateThread(std::ptr::null(), 0, query_worker, raw_ptr, 0, std::ptr::null_mut())
        };
        if thread == 0 {
            return Err(false);
        }
        let wait_rc = unsafe { WaitForSingleObject(thread, timeout_ms) };
        if wait_rc == 0x00000102 {
            unsafe {
                TerminateThread(thread, 1);
                CloseHandle(thread);
            }
            std::mem::forget(ctx);
            return Err(true);
        }
        unsafe { CloseHandle(thread) };
        if ctx.success {
            Ok(ctx.text)
        } else {
            Err(false)
        }
    }

    fn collect_internet_entries(
        cfg: &Config,
        proc_names: &HashMap<u32, String>,
    ) -> Vec<LsofEntry> {
        let mut rows = Vec::new();
        let wiphl = to_wide("iphlpapi.dll");
        let iphl = unsafe { LoadLibraryW(wiphl.as_ptr()) };
        if iphl == 0 {
            return rows;
        }
        let tcp_ptr = unsafe { GetProcAddress(iphl, b"GetExtendedTcpTable\0".as_ptr()) };
        let udp_ptr = unsafe { GetProcAddress(iphl, b"GetExtendedUdpTable\0".as_ptr()) };

        if !tcp_ptr.is_null() {
            let get_tcp: GetExtendedTcpTableFn = unsafe { std::mem::transmute(tcp_ptr) };
            for family in [2u32, 23u32] {
                let mut size = 0u32;
                let rc = unsafe { get_tcp(std::ptr::null_mut(), &mut size, 1, family, 5, 0) };
                if rc == 122 && size > 0 {
                    let mut buf = vec![0u8; size as usize];
                    if unsafe { get_tcp(buf.as_mut_ptr() as *mut c_void, &mut size, 1, family, 5, 0) } == 0 {
                        let count = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
                        let proto = if family == 2 { "TCP" } else { "TCP6" };
                        if family == 2 {
                            let rsz = std::mem::size_of::<MibTcpRowOwnerPid>();
                            for i in 0..count {
                                if 4 + (i + 1) * rsz > buf.len() { break; }
                                let r = unsafe { &*(buf.as_ptr().add(4 + i * rsz) as *const MibTcpRowOwnerPid) };
                                if cfg.pid_filter.is_some_and(|p| p != r.dw_owning_pid) { continue; }
                                let lp = be_port(r.dw_local_port);
                                let rp = be_port(r.dw_remote_port);
                                if let Some(ref f) = cfg.inet_filter {
                                    if f.protocol.as_deref().is_some_and(|p| p != proto) { continue; }
                                    if f.port.is_some_and(|pt| pt != lp && pt != rp) { continue; }
                                }
                                let cmd = proc_names.get(&r.dw_owning_pid).cloned().unwrap_or_else(|| "?".to_string());
                                let name = format!(
                                    "{}:{}->{}:{} ({})",
                                    format_ipv4(r.dw_local_addr),
                                    lp,
                                    format_ipv4(r.dw_remote_addr),
                                    rp,
                                    tcp_state_name(r.dw_state)
                                );
                                rows.push(LsofEntry { pid: r.dw_owning_pid, command: cmd, kind: proto.to_string(), name });
                            }
                        } else {
                            let rsz = std::mem::size_of::<MibTcp6RowOwnerPid>();
                            for i in 0..count {
                                if 4 + (i + 1) * rsz > buf.len() { break; }
                                let r = unsafe { &*(buf.as_ptr().add(4 + i * rsz) as *const MibTcp6RowOwnerPid) };
                                if cfg.pid_filter.is_some_and(|p| p != r.dw_owning_pid) { continue; }
                                let lp = be_port(r.dw_local_port);
                                let rp = be_port(r.dw_remote_port);
                                if let Some(ref f) = cfg.inet_filter {
                                    if f.protocol.as_deref().is_some_and(|p| p != proto) { continue; }
                                    if f.port.is_some_and(|pt| pt != lp && pt != rp) { continue; }
                                }
                                let cmd = proc_names.get(&r.dw_owning_pid).cloned().unwrap_or_else(|| "?".to_string());
                                let name = format!(
                                    "{}:{}->{}:{} ({})",
                                    format_ipv6(&r.uc_local_addr, r.dw_local_scope_id),
                                    lp,
                                    format_ipv6(&r.uc_remote_addr, r.dw_remote_scope_id),
                                    rp,
                                    tcp_state_name(r.dw_state)
                                );
                                rows.push(LsofEntry { pid: r.dw_owning_pid, command: cmd, kind: proto.to_string(), name });
                            }
                        }
                    }
                }
            }
        }

        if !udp_ptr.is_null() {
            let get_udp: GetExtendedUdpTableFn = unsafe { std::mem::transmute(udp_ptr) };
            for family in [2u32, 23u32] {
                let mut size = 0u32;
                let rc = unsafe { get_udp(std::ptr::null_mut(), &mut size, 1, family, 1, 0) };
                if rc == 122 && size > 0 {
                    let mut buf = vec![0u8; size as usize];
                    if unsafe { get_udp(buf.as_mut_ptr() as *mut c_void, &mut size, 1, family, 1, 0) } == 0 {
                        let count = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
                        let proto = if family == 2 { "UDP" } else { "UDP6" };
                        if family == 2 {
                            let rsz = std::mem::size_of::<MibUdpRowOwnerPid>();
                            for i in 0..count {
                                if 4 + (i + 1) * rsz > buf.len() { break; }
                                let r = unsafe { &*(buf.as_ptr().add(4 + i * rsz) as *const MibUdpRowOwnerPid) };
                                if cfg.pid_filter.is_some_and(|p| p != r.dw_owning_pid) { continue; }
                                let lp = be_port(r.dw_local_port);
                                if let Some(ref f) = cfg.inet_filter {
                                    if f.protocol.as_deref().is_some_and(|p| p != proto) { continue; }
                                    if f.port.is_some_and(|pt| pt != lp) { continue; }
                                }
                                let cmd = proc_names.get(&r.dw_owning_pid).cloned().unwrap_or_else(|| "?".to_string());
                                let name = format!("{}:{}", format_ipv4(r.dw_local_addr), lp);
                                rows.push(LsofEntry { pid: r.dw_owning_pid, command: cmd, kind: proto.to_string(), name });
                            }
                        } else {
                            let rsz = std::mem::size_of::<MibUdp6RowOwnerPid>();
                            for i in 0..count {
                                if 4 + (i + 1) * rsz > buf.len() { break; }
                                let r = unsafe { &*(buf.as_ptr().add(4 + i * rsz) as *const MibUdp6RowOwnerPid) };
                                if cfg.pid_filter.is_some_and(|p| p != r.dw_owning_pid) { continue; }
                                let lp = be_port(r.dw_local_port);
                                if let Some(ref f) = cfg.inet_filter {
                                    if f.protocol.as_deref().is_some_and(|p| p != proto) { continue; }
                                    if f.port.is_some_and(|pt| pt != lp) { continue; }
                                }
                                let cmd = proc_names.get(&r.dw_owning_pid).cloned().unwrap_or_else(|| "?".to_string());
                                let name = format!("{}:{}", format_ipv6(&r.uc_local_addr, r.dw_local_scope_id), lp);
                                rows.push(LsofEntry { pid: r.dw_owning_pid, command: cmd, kind: proto.to_string(), name });
                            }
                        }
                    }
                }
            }
        }
        rows
    }

    pub fn run(cfg: &Config, io: &mut Io) -> CmdResult {
        let wntdll = to_wide("ntdll.dll");
        let ntdll = unsafe { GetModuleHandleW(wntdll.as_ptr()) };
        if ntdll == 0 {
            writeln!(io.stderr, "lsof: cannot load required ntdll routines")?;
            return Ok(1);
        }
        let sys_ptr = unsafe { GetProcAddress(ntdll, b"NtQuerySystemInformation\0".as_ptr()) };
        let obj_ptr = unsafe { GetProcAddress(ntdll, b"NtQueryObject\0".as_ptr()) };
        if sys_ptr.is_null() || obj_ptr.is_null() {
            writeln!(io.stderr, "lsof: cannot load required ntdll routines")?;
            return Ok(1);
        }
        let query_sys: NtQuerySystemInformationFn = unsafe { std::mem::transmute(sys_ptr) };
        let query_obj: NtQueryObjectFn = unsafe { std::mem::transmute(obj_ptr) };

        if cfg.user_filter.is_some() {
            writeln!(io.stderr, "lsof: warning: -u/--user filter is not fully supported on Windows")?;
            writeln!(io.stderr, "lsof:         filtering by user is not implemented; showing all processes")?;
        }
        if cfg.descriptor_filter.is_some() {
            writeln!(io.stderr, "lsof: warning: -d/--descriptor filter is not fully supported on Windows")?;
            writeln!(io.stderr, "lsof:         Windows handles do not map to POSIX file descriptors")?;
        }

        let debug_enabled = enable_debug_privilege();
        let mut buf_size = 1u32 << 20;
        let mut blob = Vec::new();
        let mut ok_sys = false;
        for _ in 0..10 {
            blob.resize(buf_size as usize, 0);
            let mut ret_len = 0u32;
            let st = unsafe { query_sys(64, blob.as_mut_ptr() as *mut c_void, buf_size, &mut ret_len) };
            if st >= 0 {
                ok_sys = true;
                break;
            }
            if st != 0xC0000004u32 as i32 && st != 0x80000005u32 as i32 {
                break;
            }
            buf_size = if ret_len > 0 { ret_len + (1 << 16) } else { buf_size * 2 };
        }
        if !ok_sys || blob.len() < 16 {
            writeln!(io.stderr, "lsof: failed to query system handle table")?;
            return Ok(1);
        }

        let count = usize::from_ne_bytes(blob[0..std::mem::size_of::<usize>()].try_into().unwrap());
        let header_off = std::mem::size_of::<usize>() * 2;
        let entry_sz = std::mem::size_of::<SystemHandleEntryEx>();
        let proc_names = build_process_name_map();
        let dos_map = build_dos_device_map();

        let mut proc_handles: HashMap<u32, isize> = HashMap::new();
        let mut type_cache: HashMap<u16, String> = HashMap::new();
        let mut rows: Vec<LsofEntry> = Vec::new();
        let mut access_denied = 0usize;
        let mut dup_failed = 0usize;
        let mut timeouts = 0usize;

        for i in 0..count {
            if header_off + (i + 1) * entry_sz > blob.len() {
                break;
            }
            let h = unsafe { &*(blob.as_ptr().add(header_off + i * entry_sz) as *const SystemHandleEntryEx) };
            let pid = h.unique_process_id as u32;
            if cfg.pid_filter.is_some_and(|p| p != pid) {
                continue;
            }
            let src_proc = *proc_handles.entry(pid).or_insert_with(|| unsafe {
                OpenProcess(0x0040, 0, pid)
            });
            if src_proc == 0 {
                access_denied += 1;
                continue;
            }
            let mut dup = 0isize;
            if unsafe {
                DuplicateHandle(
                    src_proc,
                    h.handle_value as isize,
                    GetCurrentProcess(),
                    &mut dup,
                    0,
                    0,
                    0x00000002,
                )
            } == 0
            {
                dup_failed += 1;
                continue;
            }

            let type_name = if let Some(t) = type_cache.get(&h.object_type_index) {
                t.clone()
            } else {
                match query_object_timeout(dup, query_obj, 2, cfg.timeout_ms) {
                    Ok(t) if !t.is_empty() => {
                        type_cache.insert(h.object_type_index, t.clone());
                        t
                    }
                    Err(true) => {
                        timeouts += 1;
                        unsafe { CloseHandle(dup) };
                        continue;
                    }
                    _ => {
                        unsafe { CloseHandle(dup) };
                        continue;
                    }
                }
            };

            let is_file = type_name == "File";
            if !is_file && !cfg.show_all {
                unsafe { CloseHandle(dup) };
                continue;
            }

            let obj_name = match query_object_timeout(dup, query_obj, 1, cfg.timeout_ms) {
                Ok(n) => n,
                Err(true) => {
                    timeouts += 1;
                    unsafe { CloseHandle(dup) };
                    continue;
                }
                Err(false) => String::new(),
            };
            unsafe { CloseHandle(dup) };

            let mut name = if obj_name.is_empty() {
                if !cfg.show_all {
                    continue;
                }
                "(unnamed)".to_string()
            } else {
                obj_name
            };

            if cfg.internet_only {
                let is_inet = [
                    r"\Device\Afd",
                    r"\Device\Tcp",
                    r"\Device\Udp",
                    r"\Device\RawIp",
                    r"\Device\Ip",
                ]
                .iter()
                .any(|p| name.starts_with(p));
                if !is_inet {
                    continue;
                }
                if cfg.inet_filter.as_ref().is_some_and(|f| f.port.is_some()) {
                    continue;
                }
            } else if is_file {
                name = normalize_path(name, cfg.numeric, &dos_map);
            }

            let cmd = proc_names.get(&pid).cloned().unwrap_or_else(|| "?".to_string());
            rows.push(LsofEntry { pid, command: cmd, kind: type_name, name });
        }

        for &ph in proc_handles.values() {
            if ph != 0 {
                unsafe { CloseHandle(ph) };
            }
        }

        if cfg.internet_only {
            rows.extend(collect_internet_entries(cfg, &proc_names));
        }
        rows.sort();

        if !cfg.field_mode {
            if !cfg.no_headers {
                writeln!(io.stdout, "COMMAND                     PID TYPE     NAME")?;
            }
            for r in &rows {
                let cmd: String = r.command.chars().take(24).collect();
                let kind: String = r.kind.chars().take(8).collect();
                writeln!(io.stdout, "{:<24}{:>8} {:<8} {}", cmd, r.pid, kind, r.name)?;
            }
        } else {
            for r in &rows {
                writeln!(io.stdout, "p{}", r.pid)?;
                writeln!(io.stdout, "c{}", r.command)?;
                writeln!(io.stdout, "t{}", r.kind)?;
                writeln!(io.stdout, "n{}", r.name)?;
                writeln!(io.stdout)?;
            }
        }

        if !debug_enabled {
            writeln!(io.stderr, "lsof: warning: SeDebugPrivilege not enabled; output may be partial")?;
        }
        if access_denied > 0 {
            writeln!(io.stderr, "lsof: warning: access denied on {access_denied} process handle sets")?;
        }
        if dup_failed > 0 {
            writeln!(io.stderr, "lsof: warning: failed to duplicate {dup_failed} handles")?;
        }
        if timeouts > 0 {
            writeln!(io.stderr, "lsof: warning: NtQueryObject timed out on {timeouts} handles")?;
        }
        Ok(0)
    }
}

#[cfg(not(windows))]
mod win32 {
    use super::*;

    pub fn run(cfg: &Config, io: &mut Io) -> CmdResult {
        if !cfg.field_mode && !cfg.no_headers {
            writeln!(io.stdout, "COMMAND                     PID TYPE     NAME")?;
        }
        Ok(0)
    }
}

pub fn lsof_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("lsof", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{LSOF_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) {
        write!(io.stdout, "{}", gnuhelp::coreutils_version("lsof", "WinuxCmd"))?;
        return Ok(0);
    }

    let pid_filter = match p.value_of("pid") {
        Some(v) => match v.parse::<u32>() {
            Ok(n) => Some(n),
            Err(_) => {
                writeln!(io.stderr, "lsof: invalid options")?;
                return Ok(1);
            }
        },
        None => None,
    };
    let descriptor_filter = p.value_of("descriptor").and_then(|v| v.parse::<i32>().ok());
    let timeout_ms = p
        .value_of("timeout-ms")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(80);
    let internet_only = p.has("internet");
    let inet_filter = if internet_only {
        let spec = p
            .value_of("internet")
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| p.positionals.first().map(|s| s.to_string_lossy().into_owned()));
        spec.and_then(|s| {
            let b = s.as_bytes();
            if !b.is_empty() && (b[0] == b':' || b[0].is_ascii_alphabetic()) {
                Some(parse_inet_spec(&s))
            } else {
                None
            }
        })
    } else {
        None
    };

    let cfg = Config {
        pid_filter,
        descriptor_filter,
        user_filter: p.value_of("user").filter(|s| !s.is_empty()).map(|s| s.to_string()),
        show_all: p.has("all"),
        internet_only,
        field_mode: p.has("field"),
        numeric: p.has("numeric"),
        no_headers: p.has("no-headers"),
        timeout_ms,
        inet_filter,
    };

    win32::run(&cfg, io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn lsof_inet_spec_and_help() {
        let f = parse_inet_spec("tcp:8080");
        assert_eq!(f.protocol.as_deref(), Some("TCP"));
        assert_eq!(f.port, Some(8080));

        let sb = ScratchCtx::new("lsof");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = lsof_cmd(&os(&["--help"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(h.out().contains("List open files"));
    }
}
