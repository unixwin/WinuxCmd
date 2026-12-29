//! The Windows system behind lsof (WinuxCmd #1966): the process table,
//! each process's file handles and mapped files, and the TCP/UDP tables.
//!
//! Handle queries run on a worker thread with a deadline: a name or
//! metadata query on a synchronous file object waits for the object's
//! lock, so a pipe with a pending read would hang the caller forever. A
//! worker that misses its deadline is terminated and replaced; it only
//! ever writes preallocated memory, which is leaked with it.

use std::cell::{RefCell, UnsafeCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::ptr::null_mut;

use super::{path_key, Collector, Fd, Gather, Inet, LFile, LProc, PathInfo, ENOENT, UNKNOWN_UID};
use crate::fs_win::ByHandleFileInformation;
use crate::winproc::{sys, NameCache};
use winux_core::Ctx;

type Handle = sys::Handle;

// ---- temporary timing instrumentation (env-gated, LSOF_TRACE_TIMING=1) ------

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::time::Instant;

static TRACE: AtomicBool = AtomicBool::new(false);
static T_TABLE: AtomicU64 = AtomicU64::new(0);
static T_NET: AtomicU64 = AtomicU64::new(0);
static T_PROCS: AtomicU64 = AtomicU64::new(0);
static T_MAPPED: AtomicU64 = AtomicU64::new(0);
static T_DUP: AtomicU64 = AtomicU64::new(0);
static T_JOB_OK: AtomicU64 = AtomicU64::new(0);
static T_JOB_TOUT: AtomicU64 = AtomicU64::new(0);
static N_DUP: AtomicU64 = AtomicU64::new(0);
static N_DUP_FAIL: AtomicU64 = AtomicU64::new(0);
static N_JOB_OK: AtomicU64 = AtomicU64::new(0);
static N_JOB_TOUT: AtomicU64 = AtomicU64::new(0);
static N_MAPPED: AtomicU64 = AtomicU64::new(0);
static N_PROCS: AtomicU64 = AtomicU64::new(0);
static N_STAT: AtomicU64 = AtomicU64::new(0);
static T_STAT: AtomicU64 = AtomicU64::new(0);
static T_HOST: AtomicU64 = AtomicU64::new(0);
static N_HOST: AtomicU64 = AtomicU64::new(0);
static T_SERVICE: AtomicU64 = AtomicU64::new(0);
static N_SERVICE: AtomicU64 = AtomicU64::new(0);

fn trace_on() -> bool {
    let on = std::env::var_os("LSOF_TRACE_TIMING").is_some();
    if on {
        TRACE.store(true, AtomicOrdering::Relaxed);
    }
    TRACE.load(AtomicOrdering::Relaxed)
}

fn tick(counter: &AtomicU64, at: Instant) {
    if TRACE.load(AtomicOrdering::Relaxed) {
        counter.fetch_add(at.elapsed().as_micros() as u64, AtomicOrdering::Relaxed);
    }
}

fn trace_dump() {
    if !TRACE.load(AtomicOrdering::Relaxed) {
        return;
    }
    let g = |c: &AtomicU64| c.load(AtomicOrdering::Relaxed);
    eprintln!(
        "LSOF_TRACE us: procs={} table={} net_rows={} mapped={} dup={} job_ok={} job_timeout={}",
        g(&T_PROCS),
        g(&T_TABLE),
        g(&T_NET),
        g(&T_MAPPED),
        g(&T_DUP),
        g(&T_JOB_OK),
        g(&T_JOB_TOUT)
    );
    eprintln!(
        "LSOF_TRACE n: procs={} dup={} dup_fail={} job_ok={} job_timeout={} mapped={} stat={} stat_us={} host={} host_us={} service={} service_us={}",
        g(&N_PROCS),
        g(&N_DUP),
        g(&N_DUP_FAIL),
        g(&N_JOB_OK),
        g(&N_JOB_TOUT),
        g(&N_MAPPED),
        g(&N_STAT),
        g(&T_STAT),
        g(&N_HOST),
        g(&T_HOST),
        g(&N_SERVICE),
        g(&T_SERVICE)
    );
}

const INFINITE: u32 = 0xffff_ffff;
const WAIT_OBJECT_0: u32 = 0;
const STACK_SIZE_PARAM_IS_A_RESERVATION: u32 = 0x0001_0000;
const DUPLICATE_SAME_ACCESS: u32 = 0x2;
const FILE_TYPE_DISK: u32 = 1;
const FILE_TYPE_CHAR: u32 = 2;
const FILE_TYPE_PIPE: u32 = 3;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_SHARE_ALL: u32 = 7;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const INVALID_FILE_ATTRIBUTES: u32 = 0xffff_ffff;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const AF_UNIX: u16 = 1;
const AF_INET: u16 = 2;
const AF_INET6: u16 = 23;
const SOL_SOCKET: i32 = 0xffff;
const SO_TYPE: i32 = 0x1008;
const NI_NAMEREQD: i32 = 0x04;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

const JOB_HANDLE: u32 = 1;
const JOB_STAT: u32 = 2;
const JOB_QUIT: u32 = 3;
/// JOB_HANDLE: only pipe-type handles can be sockets; skip the rest.
const JOB_SOCKETS_ONLY: u32 = 1;
/// JOB_HANDLE: file metadata (size, links, index, volume, position).
const JOB_META: u32 = 2;
const JOB_PEER: u32 = 4;
const JOB_PROTOCOL: u32 = 8;

#[derive(Clone, Copy)]
struct PathStat {
    info: Option<ByHandleFileInformation>,
    protocol: u32,
}

impl JobResult {
    fn path_stat(&self) -> Option<PathStat> {
        // Providers can answer the protocol query even when ordinary
        // file attributes are unavailable. Never invent zero attributes.
        (self.stat_ok || self.protocol != 0).then_some(PathStat {
            info: self.stat_ok.then_some(self.stat),
            protocol: self.protocol,
        })
    }
}

// SAFETY: h must stay open for the query. The SDK structure is 116
// bytes, DWORD aligned, with Protocol after two USHORT fields.
unsafe fn remote_protocol(h: Handle) -> u32 {
    const FILE_REMOTE_PROTOCOL_INFO: i32 = 13;
    let mut info = [0u32; 29];
    if GetFileInformationByHandleEx(
        h,
        FILE_REMOTE_PROTOCOL_INFO,
        info.as_mut_ptr().cast(),
        std::mem::size_of_val(&info) as u32,
    ) != 0
    {
        info[1]
    } else {
        0
    }
}

/// OBJECT_NAME_INFORMATION output: a UNICODE_STRING and up to 64 KiB.
const NAME_WORDS: usize = (0x10000 + 64) / 8;
const PATH_CAP: usize = 32 * 1024 + 16;

fn invalid(h: Handle) -> bool {
    h.is_null() || h as isize == -1
}

#[link(name = "kernel32")]
extern "system" {
    fn GetNamedPipeInfo(
        h: Handle,
        flags: *mut u32,
        out: *mut u32,
        input: *mut u32,
        instances: *mut u32,
    ) -> i32;
    fn GetNamedPipeClientProcessId(h: Handle, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(h: Handle, pid: *mut u32) -> i32;
    fn CreateThread(
        attrs: *mut c_void,
        stack: usize,
        start: unsafe extern "system" fn(*mut c_void) -> u32,
        param: *mut c_void,
        flags: u32,
        id: *mut u32,
    ) -> Handle;
    fn TerminateThread(thread: Handle, code: u32) -> i32;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn CreateEventW(attrs: *mut c_void, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn SetEvent(h: Handle) -> i32;
    fn WaitForMultipleObjects(count: u32, handles: *const Handle, all: i32, ms: u32) -> u32;
    fn GetFileType(h: Handle) -> u32;
    fn GetFileInformationByHandle(h: Handle, info: *mut ByHandleFileInformation) -> i32;
    fn GetFileInformationByHandleEx(h: Handle, class: i32, info: *mut c_void, size: u32) -> i32;
    fn GetFileAttributesW(name: *const u16) -> u32;
    fn GetVolumePathNameW(name: *const u16, out: *mut u16, len: u32) -> i32;
    fn VirtualQueryEx(
        process: Handle,
        addr: *const c_void,
        info: *mut MemoryBasicInformation,
        len: usize,
    ) -> usize;
    fn K32GetMappedFileNameW(
        process: Handle,
        addr: *const c_void,
        name: *mut u16,
        size: u32,
    ) -> u32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryVolumeInformationFile(
        h: Handle,
        iosb: *mut [usize; 2],
        info: *mut c_void,
        len: u32,
        class: u32,
    ) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn LookupPrivilegeValueW(system: *const u16, name: *const u16, luid: *mut Luid) -> i32;
    fn AdjustTokenPrivileges(
        token: Handle,
        disable_all: i32,
        new_state: *const TokenPrivileges,
        len: u32,
        previous: *mut TokenPrivileges,
        returned: *mut u32,
    ) -> i32;
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        table: *mut c_void,
        size: *mut u32,
        order: i32,
        af: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
    fn GetExtendedUdpTable(
        table: *mut c_void,
        size: *mut u32,
        order: i32,
        af: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}

#[link(name = "ws2_32")]
extern "system" {
    fn WSAStartup(version: u16, data: *mut c_void) -> i32;
    fn WSACleanup() -> i32;
    fn getsockname(s: usize, name: *mut c_void, len: *mut i32) -> i32;
    fn WSAIoctl(
        socket: usize,
        code: u32,
        input: *mut c_void,
        n_in: u32,
        output: *mut c_void,
        n_out: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
        completion: *mut c_void,
    ) -> i32;
    fn getpeername(s: usize, name: *mut c_void, len: *mut i32) -> i32;
    fn getsockopt(s: usize, level: i32, name: i32, value: *mut c_void, len: *mut i32) -> i32;
    fn GetNameInfoW(
        addr: *const c_void,
        addr_len: i32,
        host: *mut u16,
        host_len: u32,
        serv: *mut u16,
        serv_len: u32,
        flags: i32,
    ) -> i32;
    fn getservbyport(port: i32, proto: *const u8) -> *const Servent;
    fn getservbyname(name: *const u8, proto: *const u8) -> *const Servent;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Luid {
    low: u32,
    high: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TokenPrivileges {
    count: u32,
    luid: Luid,
    attributes: u32,
}

/// servent (the 64-bit field order).
#[repr(C)]
#[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
struct Servent {
    name: *const u8,
    aliases: *const *const u8,
    proto: *const u8,
    port: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
struct MemoryBasicInformation {
    base: usize,
    alloc_base: usize,
    alloc_protect: u32,
    #[cfg(target_pointer_width = "64")]
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
struct HandleEntryRaw {
    object: usize,
    pid: usize,
    handle: usize,
    access: u32,
    backtrace: u16,
    type_index: u16,
    attributes: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
struct UnicodeStringRaw {
    length: u16,
    maximum_length: u16,
    buffer: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
struct FileStandardInfo {
    allocation: i64,
    end_of_file: i64,
    links: u32,
    delete_pending: u8,
    directory: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
struct FsVolumeInfo {
    creation: i64,
    serial: u32,
    label_len: u32,
    supports_objects: u8,
    label: [u16; 34],
}

fn read<T: Copy>(buf: &[u8], off: usize) -> Option<T> {
    let end = off.checked_add(std::mem::size_of::<T>())?;
    if end > buf.len() {
        return None;
    }
    // SAFETY: bounds checked above; read_unaligned tolerates any offset.
    Some(unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off) as *const T) })
}

// ---- the query worker -------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Job {
    kind: u32,
    handle: usize,
    flags: u32,
}

/// What one job found; all-zero is "nothing".
#[repr(C)]
#[derive(Clone, Copy)]
struct JobResult {
    ftype: u32,
    name_ok: bool,
    afd: bool,
    std_ok: bool,
    delete_pending: bool,
    directory: bool,
    index_ok: bool,
    serial_ok: bool,
    pos_ok: bool,
    sock_ok: bool,
    peer_ok: bool,
    peer_pid: u32,
    stat_ok: bool,
    protocol: u32,
    nlink: u32,
    serial: u32,
    so_type: i32,
    size: u64,
    index: u64,
    pos: u64,
    local: [u8; 128],
    peer: [u8; 128],
    stat: ByHandleFileInformation,
}

struct Shared {
    req: Handle,
    done: Handle,
    job: UnsafeCell<Job>,
    res: UnsafeCell<JobResult>,
    /// OBJECT_NAME_INFORMATION output (u64 words for alignment).
    name: UnsafeCell<Vec<u64>>,
    /// NUL-terminated path of a stat job.
    path: UnsafeCell<Vec<u16>>,
}

/// The Afd device: a socket.
const AFD: &[u8] = br"\Device\Afd";

/// Does the queried name start with `prefix` (ASCII, any case) followed
/// by a separator or its end? Reads only the worker's buffer.
///
/// SAFETY: `buf` holds an OBJECT_NAME_INFORMATION written by NtQueryObject.
unsafe fn name_starts_with(buf: &[u64], prefix: &[u8]) -> bool {
    let us: UnicodeStringRaw = std::ptr::read_unaligned(buf.as_ptr() as *const UnicodeStringRaw);
    let base = buf.as_ptr() as usize;
    let cap = buf.len() * 8;
    let n = us.length as usize / 2;
    if us.buffer < base || us.buffer + us.length as usize > base + cap || n < prefix.len() {
        return false;
    }
    let s = std::slice::from_raw_parts(us.buffer as *const u16, n);
    for (c, b) in s.iter().zip(prefix) {
        if *c > 0x7f || !(*c as u8).eq_ignore_ascii_case(b) {
            return false;
        }
    }
    n == prefix.len() || s[prefix.len()] == u16::from(b'\\')
}

/// Decode the queried name (main thread).
fn decode_name(buf: &[u64]) -> Option<String> {
    // SAFETY: the buffer is at least a UNICODE_STRING long.
    let us: UnicodeStringRaw =
        unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const UnicodeStringRaw) };
    if us.length == 0 {
        return Some(String::new());
    }
    let base = buf.as_ptr() as usize;
    let cap = buf.len() * 8;
    if us.buffer < base || us.buffer + us.length as usize > base + cap {
        return None;
    }
    // SAFETY: the range lies inside `buf`, checked above.
    let units =
        unsafe { std::slice::from_raw_parts(us.buffer as *const u16, us.length as usize / 2) };
    Some(String::from_utf16_lossy(units))
}

/// SAFETY: `s` is a socket handle duplicated into this process.
unsafe fn socket_queries(s: usize, res: &mut JobResult) {
    let mut len = res.local.len() as i32;
    res.sock_ok = getsockname(s, res.local.as_mut_ptr() as *mut c_void, &mut len) == 0;
    let mut plen = res.peer.len() as i32;
    res.peer_ok = getpeername(s, res.peer.as_mut_ptr() as *mut c_void, &mut plen) == 0;
    let mut ty = 0i32;
    let mut tlen = 4i32;
    if getsockopt(
        s,
        SOL_SOCKET,
        SO_TYPE,
        &mut ty as *mut i32 as *mut c_void,
        &mut tlen,
    ) == 0
    {
        res.so_type = ty;
    }
}

/// SAFETY: runs on the worker thread; `job.handle` is a duplicated handle.
unsafe fn handle_job(s: &Shared, job: Job, res: &mut JobResult) {
    let h = job.handle as Handle;
    res.ftype = GetFileType(h);
    if job.flags & JOB_SOCKETS_ONLY != 0 && res.ftype != FILE_TYPE_PIPE {
        return;
    }
    let name = &mut *s.name.get();
    let mut ret = 0u32;
    let st = sys::NtQueryObject(
        h,
        1,
        name.as_mut_ptr() as *mut c_void,
        (name.len() * 8) as u32,
        &mut ret,
    );
    if st >= 0 {
        res.name_ok = true;
        res.afd = name_starts_with(name, AFD);
    }
    if res.afd {
        socket_queries(job.handle, res);
    }
    // Keep these queries on the existing timeout-bounded worker. A
    // named pipe can have several instances, so a path match is insufficient.
    if job.flags & JOB_PEER != 0 && res.ftype == FILE_TYPE_PIPE {
        let mut pid = 0u32;
        let null = std::ptr::null_mut();
        if res.afd && res.sock_ok && u16::from_ne_bytes([res.local[0], res.local[1]]) == AF_UNIX {
            const SIO_AF_UNIX_GETPEERPID: u32 = 0x58000100;
            let mut bytes = 0;
            if WSAIoctl(
                job.handle,
                SIO_AF_UNIX_GETPEERPID,
                null,
                0,
                (&mut pid as *mut u32).cast(),
                4,
                &mut bytes,
                null,
                null,
            ) == 0
                && bytes == 4
            {
                res.peer_pid = pid;
            }
        } else if !res.afd {
            let mut flags = 0;
            if GetNamedPipeInfo(h, &mut flags, null.cast(), null.cast(), null.cast()) != 0 {
                let ok = if flags & 1 != 0 {
                    GetNamedPipeClientProcessId(h, &mut pid)
                } else {
                    GetNamedPipeServerProcessId(h, &mut pid)
                };
                if ok != 0 {
                    res.peer_pid = pid;
                }
            }
        }
    }
    if job.flags & JOB_META == 0 {
        return;
    }
    let mut iosb = [0usize; 2];
    if res.ftype == FILE_TYPE_DISK && !res.afd {
        if job.flags & JOB_PROTOCOL != 0 {
            res.protocol = remote_protocol(h);
        }
        let mut std_info = FileStandardInfo::default();
        if sys::NtQueryInformationFile(
            h,
            &mut iosb,
            &mut std_info as *mut FileStandardInfo as *mut c_void,
            std::mem::size_of::<FileStandardInfo>() as u32,
            5,
        ) >= 0
        {
            res.std_ok = true;
            res.size = std_info.end_of_file.max(0) as u64;
            res.nlink = std_info.links;
            res.delete_pending = std_info.delete_pending != 0;
            res.directory = std_info.directory != 0;
        }
        let mut index = 0i64;
        if sys::NtQueryInformationFile(h, &mut iosb, &mut index as *mut i64 as *mut c_void, 8, 6)
            >= 0
        {
            res.index_ok = true;
            res.index = index as u64;
        }
        let mut vol = FsVolumeInfo {
            creation: 0,
            serial: 0,
            label_len: 0,
            supports_objects: 0,
            label: [0; 34],
        };
        let st = NtQueryVolumeInformationFile(
            h,
            &mut iosb,
            &mut vol as *mut FsVolumeInfo as *mut c_void,
            std::mem::size_of::<FsVolumeInfo>() as u32,
            1,
        );
        if st >= 0 || st == STATUS_BUFFER_OVERFLOW {
            res.serial_ok = true;
            res.serial = vol.serial;
        }
    }
    let mut pos = 0i64;
    if sys::NtQueryInformationFile(h, &mut iosb, &mut pos as *mut i64 as *mut c_void, 8, 14) >= 0 {
        res.pos_ok = true;
        res.pos = pos.max(0) as u64;
    }
}

/// SAFETY: the path buffer must be NUL-terminated.
unsafe fn stat_job(path: &[u16], query_protocol: bool, res: &mut JobResult) {
    let h = sys::CreateFileW(
        path.as_ptr(),
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_ALL,
        null_mut(),
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS,
        null_mut(),
    );
    if invalid(h) {
        return;
    }
    if query_protocol {
        res.protocol = remote_protocol(h);
    }
    res.stat_ok = GetFileInformationByHandle(h, &mut res.stat) != 0;
    sys::CloseHandle(h);
}

/// The worker loop: no allocation, no unwinding.
unsafe extern "system" fn worker_main(param: *mut c_void) -> u32 {
    let s = &*(param as *const Shared);
    loop {
        WaitForSingleObject(s.req, INFINITE);
        let job = *s.job.get();
        if job.kind == JOB_QUIT {
            SetEvent(s.done);
            return 0;
        }
        let res = &mut *s.res.get();
        *res = std::mem::zeroed();
        if job.kind == JOB_HANDLE {
            handle_job(s, job, res);
        } else if job.kind == JOB_STAT {
            stat_job(&*s.path.get(), job.flags & JOB_PROTOCOL != 0, res);
        }
        SetEvent(s.done);
    }
}

struct WorkerInner {
    shared: *mut Shared,
    thread: Handle,
}

impl WorkerInner {
    fn spawn() -> Option<WorkerInner> {
        // SAFETY: plain Win32 object creation; failures are checked.
        unsafe {
            let req = CreateEventW(null_mut(), 0, 0, std::ptr::null());
            let done = CreateEventW(null_mut(), 0, 0, std::ptr::null());
            if invalid(req) || invalid(done) {
                if !invalid(req) {
                    sys::CloseHandle(req);
                }
                if !invalid(done) {
                    sys::CloseHandle(done);
                }
                return None;
            }
            let shared = Box::into_raw(Box::new(Shared {
                req,
                done,
                job: UnsafeCell::new(Job::default()),
                res: UnsafeCell::new(std::mem::zeroed()),
                name: UnsafeCell::new(vec![0u64; NAME_WORDS]),
                path: UnsafeCell::new(Vec::with_capacity(PATH_CAP)),
            }));
            let thread = CreateThread(
                null_mut(),
                256 * 1024,
                worker_main,
                shared as *mut c_void,
                STACK_SIZE_PARAM_IS_A_RESERVATION,
                null_mut(),
            );
            if invalid(thread) {
                drop(Box::from_raw(shared));
                sys::CloseHandle(req);
                sys::CloseHandle(done);
                return None;
            }
            Some(WorkerInner { shared, thread })
        }
    }

    /// The worker missed its deadline inside a kernel call: kill it and
    /// leak everything it may still touch.
    fn abandon(self) {
        // SAFETY: the thread handle is ours; the shared block is leaked.
        unsafe {
            TerminateThread(self.thread, 1);
            sys::CloseHandle(self.thread);
        }
    }

    fn quit(self) {
        // SAFETY: the worker is idle between jobs; it exits on JOB_QUIT,
        // after which the shared block is no longer referenced.
        unsafe {
            *(*self.shared).job.get() = Job {
                kind: JOB_QUIT,
                ..Job::default()
            };
            SetEvent((*self.shared).req);
            if WaitForSingleObject((*self.shared).done, 1000) != WAIT_OBJECT_0
                || WaitForSingleObject(self.thread, 1000) != WAIT_OBJECT_0
            {
                self.abandon();
                return;
            }
            sys::CloseHandle(self.thread);
            sys::CloseHandle((*self.shared).req);
            sys::CloseHandle((*self.shared).done);
            drop(Box::from_raw(self.shared));
        }
    }
}

/// A query worker that survives a hung query.
struct Worker {
    inner: Option<WorkerInner>,
}

impl Worker {
    fn new() -> Self {
        Worker {
            inner: WorkerInner::spawn(),
        }
    }

    /// Run a job; None when no worker exists or the deadline passed.
    fn run(&mut self, job: Job, timeout_ms: u32) -> Option<(JobResult, Option<String>)> {
        if !self.begin(job) {
            return None;
        }
        let shared = self.inner.as_ref()?.shared;
        // SAFETY: the job was signalled in begin(); waiting for completion.
        unsafe {
            if WaitForSingleObject((*shared).done, timeout_ms.max(1)) != WAIT_OBJECT_0 {
                if let Some(stuck) = self.inner.take() {
                    stuck.abandon();
                }
                return None;
            }
            let res = *(*shared).res.get();
            let name = if res.name_ok {
                decode_name(&*(*shared).name.get())
            } else {
                None
            };
            Some((res, name))
        }
    }

    /// Hand a job to the worker without waiting; false when no worker
    /// thread could be started. The caller must collect with `harvest`
    /// or discard with `kill`.
    fn begin(&mut self, job: Job) -> bool {
        if self.inner.is_none() {
            self.inner = WorkerInner::spawn();
        }
        let Some(inner) = &self.inner else {
            return false;
        };
        // SAFETY: the worker is idle (it finished or was replaced), so the
        // job slot is ours to write until the request is signalled.
        unsafe {
            *(*inner.shared).job.get() = job;
            SetEvent((*inner.shared).req) != 0
        }
    }

    /// The completion event of the running worker, for WaitForMultipleObjects.
    fn done_event(&self) -> Option<Handle> {
        self.inner.as_ref().map(|i| unsafe { (*i.shared).done })
    }

    /// The worker missed its deadline: kill it and leak the shared block.
    /// Returns the partial result memory for diagnostics.
    fn kill(&mut self) -> Option<JobResult> {
        let stuck = self.inner.take()?;
        // SAFETY: the thread is about to be terminated; the block is
        // leaked, so reading it once more does not race anything new.
        let res = unsafe { *(*stuck.shared).res.get() };
        stuck.abandon();
        Some(res)
    }

    /// stat(2) of a path; None when the deadline passed, Some(None) when
    /// the path could not be opened.
    fn stat(
        &mut self,
        path: &str,
        timeout_ms: u32,
        query_protocol: bool,
    ) -> Option<Option<PathStat>> {
        if self.inner.is_none() {
            self.inner = WorkerInner::spawn();
        }
        let shared = self.inner.as_ref()?.shared;
        // SAFETY: as in run(): the worker is idle while the path is set.
        unsafe {
            let buf = &mut *(*shared).path.get();
            buf.clear();
            buf.extend(path.encode_utf16().take(PATH_CAP - 1));
            buf.push(0);
        }
        let job = Job {
            kind: JOB_STAT,
            flags: if query_protocol { JOB_PROTOCOL } else { 0 },
            ..Job::default()
        };
        let (res, _) = self.run(job, timeout_ms)?;
        Some(res.path_stat())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            inner.quit();
        }
    }
}

// ---- privileges -----------------------------------------------------------------

/// SeDebugPrivilege for the duration of the command (it only exists in an
/// elevated token); the previous state is restored on drop, so the host
/// process keeps its token as it was.
struct DebugPrivilege {
    token: Handle,
    previous: TokenPrivileges,
}

impl DebugPrivilege {
    fn enable() -> Option<DebugPrivilege> {
        const TOKEN_ADJUST_PRIVILEGES: u32 = 0x0020;
        const TOKEN_QUERY: u32 = 0x0008;
        const SE_PRIVILEGE_ENABLED: u32 = 0x2;
        // SAFETY: plain token calls on this process; failures are checked.
        unsafe {
            let mut token: Handle = null_mut();
            if OpenProcessToken(
                sys::GetCurrentProcess(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                &mut token,
            ) == 0
            {
                return None;
            }
            let name = sys::wide("SeDebugPrivilege");
            let mut luid = Luid::default();
            if LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) == 0 {
                sys::CloseHandle(token);
                return None;
            }
            let state = TokenPrivileges {
                count: 1,
                luid,
                attributes: SE_PRIVILEGE_ENABLED,
            };
            let mut previous = TokenPrivileges::default();
            let mut len = 0u32;
            let ok = AdjustTokenPrivileges(
                token,
                0,
                &state,
                std::mem::size_of::<TokenPrivileges>() as u32,
                &mut previous,
                &mut len,
            ) != 0;
            // ERROR_NOT_ALL_ASSIGNED: the token does not hold it.
            if !ok || sys::GetLastError() != 0 || previous.count == 0 {
                sys::CloseHandle(token);
                return None;
            }
            Some(DebugPrivilege { token, previous })
        }
    }
}

impl Drop for DebugPrivilege {
    fn drop(&mut self) {
        // SAFETY: restores the state AdjustTokenPrivileges reported.
        unsafe {
            AdjustTokenPrivileges(
                self.token,
                0,
                &self.previous,
                std::mem::size_of::<TokenPrivileges>() as u32,
                null_mut(),
                null_mut(),
            );
            sys::CloseHandle(self.token);
        }
    }
}

// ---- handles and network tables -----------------------------------------------

struct HandleEntry {
    object: usize,
    pid: u32,
    handle: usize,
    access: u32,
    attributes: u32,
    type_index: u16,
}

/// SystemExtendedHandleInformation.
fn handle_table() -> Vec<HandleEntry> {
    let Some(buf) = sys::query_system(64, 1 << 22) else {
        return Vec::new();
    };
    let word = std::mem::size_of::<usize>();
    let Some(count) = read::<usize>(&buf, 0) else {
        return Vec::new();
    };
    let size = std::mem::size_of::<HandleEntryRaw>();
    let mut out = Vec::with_capacity(count.min(buf.len() / size));
    for i in 0..count {
        let Some(e) = read::<HandleEntryRaw>(&buf, 2 * word + i * size) else {
            break;
        };
        out.push(HandleEntry {
            object: e.object,
            pid: e.pid as u32,
            handle: e.handle,
            access: e.access,
            attributes: e.attributes,
            type_index: e.type_index,
        });
    }
    out
}

/// r, w or u from a file object's granted access (FILE_READ_DATA,
/// FILE_WRITE_DATA | FILE_APPEND_DATA).
fn access_char(granted: u32) -> char {
    match (granted & 0x1 != 0, granted & 0x6 != 0) {
        (true, true) => 'u',
        (true, false) => 'r',
        (false, true) => 'w',
        (false, false) => ' ',
    }
}

struct NetRow {
    pid: u32,
    v6: bool,
    tcp: bool,
    laddr: IpAddr,
    lport: u16,
    raddr: IpAddr,
    rport: u16,
    state: Option<&'static str>,
}

/// MIB_TCP_STATE in the Linux lsof spelling.
fn mib_state(s: u32) -> Option<&'static str> {
    Some(match s {
        1 | 12 => "CLOSE",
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
        _ => return None,
    })
}

fn port_at(b: &[u8], off: usize) -> u16 {
    match (b.get(off), b.get(off + 1)) {
        (Some(&hi), Some(&lo)) => u16::from_be_bytes([hi, lo]),
        _ => 0,
    }
}

fn v4_at(b: &[u8], off: usize) -> IpAddr {
    match b.get(off..off + 4) {
        Some(a) => IpAddr::V4(Ipv4Addr::new(a[0], a[1], a[2], a[3])),
        None => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
    }
}

fn v6_at(b: &[u8], off: usize) -> IpAddr {
    let mut a = [0u8; 16];
    if let Some(s) = b.get(off..off + 16) {
        a.copy_from_slice(s);
    }
    IpAddr::V6(Ipv6Addr::from(a))
}

/// GetExtendedTcpTable(TCP_TABLE_OWNER_PID_ALL) /
/// GetExtendedUdpTable(UDP_TABLE_OWNER_PID) for one family.
fn ip_table(tcp: bool, af: u32) -> Option<Vec<u8>> {
    let call = |buf: *mut c_void, size: &mut u32| unsafe {
        if tcp {
            GetExtendedTcpTable(buf, size, 0, af, 5, 0)
        } else {
            GetExtendedUdpTable(buf, size, 0, af, 1, 0)
        }
    };
    let mut size = 0u32;
    let mut rc = call(null_mut(), &mut size);
    for _ in 0..4 {
        if rc != ERROR_INSUFFICIENT_BUFFER {
            break;
        }
        size = size.saturating_add(4096);
        let mut buf = vec![0u8; size as usize];
        rc = call(buf.as_mut_ptr() as *mut c_void, &mut size);
        if rc == 0 {
            return Some(buf);
        }
    }
    None
}

fn net_rows() -> Vec<NetRow> {
    let mut rows = Vec::new();
    let tables: [(bool, u16, usize); 4] = [
        (true, AF_INET, 24),
        (true, AF_INET6, 56),
        (false, AF_INET, 12),
        (false, AF_INET6, 28),
    ];
    for (tcp, af, size) in tables {
        let Some(buf) = ip_table(tcp, u32::from(af)) else {
            continue;
        };
        let count = read::<u32>(&buf, 0).unwrap_or(0) as usize;
        for i in 0..count {
            let off = 4 + i * size;
            let Some(b) = buf.get(off..off + size) else {
                break;
            };
            let u32_at = |o: usize| read::<u32>(b, o).unwrap_or(0);
            let row = match (tcp, af) {
                (true, AF_INET) => NetRow {
                    pid: u32_at(20),
                    v6: false,
                    tcp,
                    laddr: v4_at(b, 4),
                    lport: port_at(b, 8),
                    raddr: v4_at(b, 12),
                    rport: port_at(b, 16),
                    state: mib_state(u32_at(0)),
                },
                (true, _) => NetRow {
                    pid: u32_at(52),
                    v6: true,
                    tcp,
                    laddr: v6_at(b, 0),
                    lport: port_at(b, 20),
                    raddr: v6_at(b, 24),
                    rport: port_at(b, 44),
                    state: mib_state(u32_at(48)),
                },
                (false, AF_INET) => NetRow {
                    pid: u32_at(8),
                    v6: false,
                    tcp,
                    laddr: v4_at(b, 0),
                    lport: port_at(b, 4),
                    raddr: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                    rport: 0,
                    state: None,
                },
                (false, _) => NetRow {
                    pid: u32_at(24),
                    v6: true,
                    tcp,
                    laddr: v6_at(b, 0),
                    lport: port_at(b, 20),
                    raddr: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
                    rport: 0,
                    state: None,
                },
            };
            rows.push(row);
        }
    }
    rows
}

/// An IPv4-mapped IPv6 address compares as its IPv4 address.
fn unmap(a: IpAddr) -> IpAddr {
    match a {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(a),
        v4 => v4,
    }
}

/// The table row of a socket: same endpoints, the owner's row first.
fn find_row(rows: &[NetRow], used: &[bool], pid: u32, i: &Inet) -> Option<usize> {
    let la = unmap(i.laddr);
    let ra = i.remote.map(|(a, p)| (unmap(a), p));
    rows.iter()
        .enumerate()
        .filter(|(_, r)| {
            r.tcp == i.tcp
                && unmap(r.laddr) == la
                && r.lport == i.lport
                && (!i.tcp
                    || match ra {
                        Some((a, p)) => unmap(r.raddr) == a && r.rport == p,
                        None => r.rport == 0,
                    })
        })
        .min_by_key(|(k, r)| (r.pid != pid, used[*k]))
        .map(|(k, _)| k)
}

fn row_file(r: &NetRow) -> LFile {
    let remote =
        (r.tcp && !(r.raddr.is_unspecified() && r.rport == 0)).then_some((r.raddr, r.rport));
    LFile {
        fd: Fd::Unk,
        ftype: if r.v6 { "IPv6" } else { "IPv4" }.to_string(),
        inet: Some(Inet {
            v6: r.v6,
            tcp: r.tcp,
            laddr: r.laddr,
            lport: r.lport,
            remote,
            state: r.state,
        }),
        ..LFile::default()
    }
}

/// An IPv4/IPv6 sockaddr.
fn sockaddr_ip(b: &[u8; 128]) -> Option<(IpAddr, u16)> {
    let port = port_at(b, 2);
    match u16::from_le_bytes([b[0], b[1]]) {
        AF_INET => Some((v4_at(b, 4), port)),
        AF_INET6 => Some((v6_at(b, 8), port)),
        _ => None,
    }
}

// ---- names -----------------------------------------------------------------------

/// `rest` of `nt` after a device prefix that ends at a separator or the
/// end of the name (ASCII case-insensitive).
fn after_device<'n>(nt: &'n str, dev: &str) -> Option<&'n str> {
    let head = nt.get(..dev.len())?;
    if !head.eq_ignore_ascii_case(dev) {
        return None;
    }
    let rest = &nt[dev.len()..];
    (rest.is_empty() || rest.starts_with('\\')).then_some(rest)
}

/// NT device prefix -> drive spelling, longest prefix first.
struct DosMap(Vec<(String, String)>);

impl DosMap {
    fn new() -> Self {
        let mut map = sys::dos_device_map();
        map.sort_by_key(|(dev, _)| std::cmp::Reverse(dev.len()));
        DosMap(map)
    }

    /// A Win32 spelling of an NT path, and whether it is on a network
    /// share.
    fn win32(&self, nt: &str) -> Option<(String, bool)> {
        for redirector in [
            r"\Device\Mup",
            r"\Device\LanmanRedirector",
            r"\Device\WebDavRedirector",
        ] {
            if let Some(rest) = after_device(nt, redirector) {
                let parts: Vec<&str> = rest
                    .split('\\')
                    .filter(|c| !c.is_empty())
                    .skip_while(|c| c.starts_with(';'))
                    .collect();
                return Some((format!(r"\\{}", parts.join("\\")), true));
            }
        }
        for (dev, drive) in &self.0 {
            if let Some(rest) = after_device(nt, dev) {
                let rest = if rest.is_empty() { "\\" } else { rest };
                return Some((format!("{drive}{rest}"), false));
            }
        }
        None
    }
}

/// The \\?\ spelling of a Win32 path.
fn extended(path: &str) -> String {
    if path.starts_with(r"\\?\") {
        path.to_string()
    } else if let Some(rest) = path.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{rest}")
    } else {
        format!(r"\\?\{path}")
    }
}

/// `\\server\share` or `c:\`: what a hung stat writes off.
fn stat_root(key: &str) -> String {
    if let Some(rest) = key.strip_prefix(r"\\") {
        let mut parts = rest.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        format!(r"\\{server}\{share}")
    } else {
        key.chars().take(3).collect()
    }
}

#[derive(Default)]
struct StatCache {
    map: HashMap<String, Option<PathStat>>,
    dead: Vec<String>,
}

fn path_file(fd: Fd, name: String, dir: bool, network: bool, info: Option<PathStat>) -> LFile {
    let mut f = LFile {
        fd,
        ftype: if dir { "DIR" } else { "REG" }.to_string(),
        name,
        network,
        ..LFile::default()
    };
    if let Some(stat) = info {
        f.remote_protocol = stat.protocol;
        let Some(i) = stat.info else { return f };
        if i.attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            f.ftype = "DIR".to_string();
        }
        f.dev = Some(i.volume_serial);
        f.size = Some(u64::from(i.size_high) << 32 | u64::from(i.size_low));
        f.inode = Some(u64::from(i.index_high) << 32 | u64::from(i.index_low));
        f.nlink = Some(u64::from(i.links));
    }
    f
}

/// Image and data files mapped into a process (the Linux `mem` entries).
#[cfg(target_pointer_width = "64")]
fn mapped_files(pid: u32) -> Vec<String> {
    let Some(p) = sys::Proc::open(pid, PROCESS_QUERY_INFORMATION | sys::PROCESS_VM_READ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen_bases = HashSet::new();
    let mut seen_names = HashSet::new();
    let mut name = vec![0u16; 1024];
    let mut addr = 0usize;
    loop {
        // SAFETY: an all-zero MEMORY_BASIC_INFORMATION is valid.
        let mut mbi: MemoryBasicInformation = unsafe { std::mem::zeroed() };
        let got = unsafe {
            VirtualQueryEx(
                p.raw(),
                addr as *const c_void,
                &mut mbi,
                std::mem::size_of::<MemoryBasicInformation>(),
            )
        };
        if got == 0 {
            break;
        }
        const MEM_FREE: u32 = 0x10000;
        const MEM_IMAGE: u32 = 0x100_0000;
        const MEM_MAPPED: u32 = 0x40000;
        if mbi.state != MEM_FREE
            && (mbi.kind == MEM_IMAGE || mbi.kind == MEM_MAPPED)
            && seen_bases.insert(mbi.alloc_base)
        {
            let n = unsafe {
                K32GetMappedFileNameW(
                    p.raw(),
                    mbi.base as *const c_void,
                    name.as_mut_ptr(),
                    name.len() as u32,
                )
            } as usize;
            if n > 0 && n < name.len() {
                let nt = String::from_utf16_lossy(&name[..n]);
                if seen_names.insert(nt.clone()) {
                    out.push(nt);
                }
            }
        }
        match mbi.base.checked_add(mbi.region_size) {
            Some(next) if next > addr => addr = next,
            _ => break,
        }
    }
    out
}

#[cfg(not(target_pointer_width = "64"))]
fn mapped_files(_pid: u32) -> Vec<String> {
    Vec::new()
}

/// Reverse-DNS of one address through the system resolver. A lookup the
/// resolver cannot answer (no PTR, no DNS server) costs its full timeout -
/// seconds each - so callers that need many answers must overlap them.
fn reverse_lookup(ip: &IpAddr) -> Option<String> {
    let mut sa = [0u8; 28];
    let len = match ip {
        IpAddr::V4(v4) => {
            sa[..2].copy_from_slice(&AF_INET.to_le_bytes());
            sa[4..8].copy_from_slice(&v4.octets());
            16
        }
        IpAddr::V6(v6) => {
            sa[..2].copy_from_slice(&AF_INET6.to_le_bytes());
            sa[8..24].copy_from_slice(&v6.octets());
            28
        }
    };
    let mut host = vec![0u16; 1025];
    // SAFETY: the sockaddr and the output buffer are sized above.
    let rc = unsafe {
        GetNameInfoW(
            sa.as_ptr() as *const c_void,
            len,
            host.as_mut_ptr(),
            host.len() as u32,
            null_mut(),
            0,
            NI_NAMEREQD,
        )
    };
    (rc == 0)
        .then(|| sys::from_wide(&host))
        .filter(|n| !n.is_empty())
}

// ---- the collector --------------------------------------------------------------

/// The live system.
pub struct Live<'a> {
    ctx: &'a Ctx<'a>,
    hosts: RefCell<HashMap<IpAddr, Option<String>>>,
    services: RefCell<HashMap<(u16, bool), Option<String>>>,
    _debug: Option<DebugPrivilege>,
    wsa: bool,
}

impl<'a> Live<'a> {
    pub fn new(ctx: &'a Ctx<'a>) -> Self {
        let mut data = [0u8; 512];
        // SAFETY: WSADATA fits the buffer; balanced by WSACleanup in drop.
        let wsa = unsafe { WSAStartup(0x0202, data.as_mut_ptr() as *mut c_void) } == 0;
        Live {
            ctx,
            hosts: RefCell::new(HashMap::new()),
            services: RefCell::new(HashMap::new()),
            _debug: DebugPrivilege::enable(),
            wsa,
        }
    }

    fn stat_path(
        &self,
        w: &mut Worker,
        path: &str,
        g: &Gather,
        cache: &mut StatCache,
    ) -> Option<PathStat> {
        if g.avoid_stat {
            return None;
        }
        let key = path_key(path);
        if g.exempt
            .iter()
            .chain(&cache.dead)
            .any(|e| key.starts_with(e.as_str()))
        {
            return None;
        }
        if let Some(v) = cache.map.get(&key) {
            return *v;
        }
        let ts = Instant::now();
        let path = extended(path);
        let r = if g.direct_stat {
            // -O opts out of stat timeout protection only. Handle queries
            // still run on bounded workers, including endpoint lookups.
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            // SAFETY: JobResult has an all-zero initial state. The terminated
            // path stays alive for the entire synchronous call.
            unsafe {
                let mut res: JobResult = std::mem::zeroed();
                stat_job(&wide, g.query_protocol, &mut res);
                Some(res.path_stat())
            }
        } else {
            w.stat(&path, g.stat_timeout_ms, g.query_protocol)
        };
        if TRACE.load(AtomicOrdering::Relaxed) {
            tick(&T_STAT, ts);
            N_STAT.fetch_add(1, AtomicOrdering::Relaxed);
        }
        match r {
            Some(info) => {
                cache.map.insert(key, info);
                info
            }
            None => {
                cache.dead.push(stat_root(&key));
                None
            }
        }
    }

    /// One handle of a process, as lsof shows it.
    #[allow(clippy::too_many_arguments)]
    fn handle_file(
        &self,
        e: &HandleEntry,
        res: &JobResult,
        name: Option<String>,
        dos: &DosMap,
        rows: &[NetRow],
        used: &mut [bool],
        pid: u32,
    ) -> LFile {
        let mut f = LFile {
            fd: Fd::Num(e.handle as u32),
            access: access_char(e.access),
            flags: Some((e.access, e.attributes)),
            offset: res.pos_ok.then_some(res.pos),
            peer_pid: (res.peer_pid != 0).then_some(res.peer_pid),
            ..LFile::default()
        };
        let kaddr = (e.object != 0).then(|| format!("0x{:08x}", e.object));
        let disk = |f: &mut LFile, name: String, network: bool| {
            f.ftype = if res.std_ok && res.directory {
                "DIR"
            } else {
                "REG"
            }
            .to_string();
            f.name = name;
            f.network = network;
            f.remote_protocol = res.protocol;
            if res.std_ok {
                f.size = Some(res.size);
                f.nlink = Some(u64::from(res.nlink));
                if res.delete_pending {
                    f.name.push_str(" (deleted)");
                }
            }
            if res.index_ok {
                f.inode = Some(res.index);
            }
            if res.serial_ok {
                f.dev = Some(res.serial);
            }
        };
        match name {
            Some(_) if res.afd => {
                f.dev_ch = kaddr;
                self.socket_file(&mut f, res, rows, used, pid);
            }
            Some(n) => {
                if let Some(rest) = after_device(&n, r"\Device\NamedPipe") {
                    f.ftype = "FIFO".to_string();
                    f.name = format!(r"\\.\pipe{}", if rest.is_empty() { "\\" } else { rest });
                    f.dev_ch = kaddr;
                } else if let Some(rest) = after_device(&n, r"\Device\Mailslot") {
                    f.ftype = "FIFO".to_string();
                    f.name = format!(r"\\.\mailslot{}", if rest.is_empty() { "\\" } else { rest });
                    f.dev_ch = kaddr;
                } else if let Some((path, network)) = dos.win32(&n) {
                    disk(&mut f, path, network);
                } else if res.ftype == FILE_TYPE_DISK {
                    disk(&mut f, n, false);
                } else {
                    f.ftype = "CHR".to_string();
                    f.name = n;
                    f.dev_ch = kaddr;
                }
            }
            None => {
                match res.ftype {
                    FILE_TYPE_DISK => disk(&mut f, String::new(), false),
                    FILE_TYPE_CHAR => f.ftype = "CHR".to_string(),
                    FILE_TYPE_PIPE => f.ftype = "FIFO".to_string(),
                    _ => f.ftype = "unknown".to_string(),
                }
                if res.ftype != FILE_TYPE_DISK {
                    f.dev_ch = kaddr;
                }
            }
        }
        f
    }

    fn socket_file(
        &self,
        f: &mut LFile,
        res: &JobResult,
        rows: &[NetRow],
        used: &mut [bool],
        pid: u32,
    ) {
        f.ftype = "sock".to_string();
        if !res.sock_ok {
            return;
        }
        match u16::from_le_bytes([res.local[0], res.local[1]]) {
            AF_INET | AF_INET6 => {
                let tcp = match res.so_type {
                    1 => true,
                    2 => false,
                    _ => return,
                };
                let Some((laddr, lport)) = sockaddr_ip(&res.local) else {
                    return;
                };
                let remote = if res.peer_ok {
                    sockaddr_ip(&res.peer)
                } else {
                    None
                };
                let mut inet = Inet {
                    v6: u16::from_le_bytes([res.local[0], res.local[1]]) == AF_INET6,
                    tcp,
                    laddr,
                    lport,
                    remote,
                    state: None,
                };
                if let Some(k) = find_row(rows, used, pid, &inet) {
                    used[k] = true;
                    inet.state = rows[k].state;
                }
                f.ftype = if inet.v6 { "IPv6" } else { "IPv4" }.to_string();
                f.inet = Some(inet);
            }
            AF_UNIX => {
                let path_bytes = &res.local[2..];
                let end = path_bytes
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap_or(path_bytes.len());
                let path = String::from_utf8_lossy(&path_bytes[..end]).into_owned();
                let ty = match res.so_type {
                    1 => Some("STREAM"),
                    2 => Some("DGRAM"),
                    3 => Some("RAW"),
                    5 => Some("SEQPACKET"),
                    _ => None,
                };
                f.ftype = "unix".to_string();
                f.unix = true;
                f.name = match (path.is_empty(), ty) {
                    (true, Some(t)) => format!("type={t}"),
                    (false, Some(t)) => format!("{path} type={t}"),
                    (_, None) => path,
                };
            }
            _ => {}
        }
    }
}

impl Drop for Live<'_> {
    fn drop(&mut self) {
        trace_dump();
        if self.wsa {
            // SAFETY: balances the WSAStartup in new().
            unsafe { WSACleanup() };
        }
    }
}

impl Collector for Live<'_> {
    fn rpc_names(&self) -> HashMap<u16, String> {
        local_rpc_names()
    }
    fn gather(&self, g: &Gather, want: &dyn Fn(&LProc) -> bool) -> Vec<LProc> {
        let _trace = trace_on();
        let mut t0 = Instant::now();
        let Some(snap) = sys::snapshot() else {
            return Vec::new();
        };
        let mut accounts = NameCache::default();
        let mut wanted = Vec::new();
        for s in snap.iter().filter(|s| s.pid != 0) {
            let proc_q = sys::Proc::open(
                s.pid,
                sys::PROCESS_QUERY_LIMITED_INFORMATION | sys::PROCESS_VM_READ,
            )
            .or_else(|| sys::Proc::open(s.pid, sys::PROCESS_QUERY_LIMITED_INFORMATION));
            let mut lp = LProc {
                tasks: s.threads.iter().map(|t| t.tid).collect(),
                pid: s.pid,
                ppid: s.ppid,
                pgid: s.pid,
                uid: UNKNOWN_UID,
                login: None,
                cmd: crate::ps::model::comm_of_image(&s.image),
                files: Vec::new(),
            };
            let mut params = None;
            if let Some(p) = &proc_q {
                if let Some(acc) = sys::token_user(p, &mut accounts) {
                    lp.uid = acc.id;
                    lp.login = (!acc.name.is_empty()).then_some(acc.name);
                }
                params = sys::process_parameters(p, false);
                if let Some(pg) = params
                    .as_ref()
                    .map(|pp| pp.process_group)
                    .filter(|&g| g != 0)
                {
                    lp.pgid = pg;
                }
            }
            if want(&lp) {
                wanted.push((lp, proc_q, params));
            }
        }
        tick(&T_PROCS, t0);
        N_PROCS.fetch_add(wanted.len() as u64, AtomicOrdering::Relaxed);
        t0 = Instant::now();
        if wanted.is_empty() {
            trace_dump();
            return Vec::new();
        }

        // The File object type index: the one of a handle we own.
        let nul = sys::wide("NUL");
        // SAFETY: opening the null device; closed below.
        let probe = unsafe {
            sys::CreateFileW(
                nul.as_ptr(),
                0,
                FILE_SHARE_ALL,
                null_mut(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        let table = handle_table();
        let me = sys::current_pid();
        let file_type = (!invalid(probe))
            .then(|| {
                table
                    .iter()
                    .find(|e| e.pid == me && e.handle == probe as usize)
                    .map(|e| e.type_index)
            })
            .flatten();
        if !invalid(probe) {
            // SAFETY: the probe handle is ours.
            unsafe { sys::CloseHandle(probe) };
        }
        let mut by_pid: HashMap<u32, Vec<&HandleEntry>> = HashMap::new();
        if let Some(ft) = file_type {
            for e in table.iter().filter(|e| e.type_index == ft) {
                if e.pid == me && e.handle == probe as usize {
                    continue;
                }
                by_pid.entry(e.pid).or_default().push(e);
            }
        }
        tick(&T_TABLE, t0);
        t0 = Instant::now();
        let rows = net_rows();
        tick(&T_NET, t0);
        let mut used = vec![false; rows.len()];
        let dos = DosMap::new();
        let mut worker = Worker::new();
        let mut stats = StatCache::default();
        let mut flags = if g.endpoints && !g.avoid_stat {
            JOB_PEER
        } else {
            0
        };
        if g.sockets_only {
            flags |= JOB_SOCKETS_ONLY;
        }
        if !g.avoid_stat {
            flags |= JOB_META;
            if g.query_protocol {
                flags |= JOB_PROTOCOL;
            }
        }
        // SAFETY: a pseudo handle; never closed.
        let current = unsafe { sys::GetCurrentProcess() };

        // The mapped-file scan walks every memory region of every process
        // one VirtualQueryEx at a time - a few milliseconds per process,
        // serially over hundreds of them. It never blocks on another
        // process's I/O, so overlap it on a few lanes up front.
        let mut mapped_of: Vec<Vec<String>> = Vec::with_capacity(wanted.len());
        if g.sockets_only {
            for _ in &wanted {
                mapped_of.push(Vec::new());
            }
        } else {
            let tm = Instant::now();
            let pids: Vec<u32> = wanted.iter().map(|(lp, _, _)| lp.pid).collect();
            let (mtx, mrx) = std::sync::mpsc::channel::<(usize, Vec<String>)>();
            const MLANES: usize = 6;
            let chunk_len = pids.len().div_ceil(MLANES).max(1);
            let mut mexpected = 0usize;
            for chunk in pids.chunks(chunk_len) {
                let chunk = chunk.to_vec();
                let base = mexpected;
                let txc = mtx.clone();
                mexpected += chunk.len();
                let lane: Vec<(usize, u32)> = chunk
                    .iter()
                    .enumerate()
                    .map(|(i, pid)| (base + i, *pid))
                    .collect();
                if std::thread::Builder::new()
                    .stack_size(256 * 1024)
                    .spawn(move || {
                        for (i, pid) in lane {
                            let _ = txc.send((i, mapped_files(pid)));
                        }
                    })
                    .is_err()
                {
                    for (i, _) in chunk.iter().enumerate().map(|(i, p)| (base + i, *p)) {
                        let _ = mtx.send((i, Vec::new()));
                    }
                }
            }
            drop(mtx);
            mapped_of.resize_with(wanted.len(), Vec::new);
            let mut got = 0usize;
            while let Ok((i, v)) = mrx.recv() {
                mapped_of[i] = v;
                got += 1;
                if got >= mexpected {
                    break;
                }
            }
            if TRACE.load(AtomicOrdering::Relaxed) {
                tick(&T_MAPPED, tm);
                N_MAPPED.fetch_add(wanted.len() as u64, AtomicOrdering::Relaxed);
            }
        }

        // Phase A: cwd/txt/mem rows, and one duplicate per enumerated
        // handle. Handle queries then run as a pool (phase B) so the
        // inevitable few wedged synchronous pipes overlap instead of
        // costing one full timeout each in series.
        let mut jobs: Vec<(usize, usize, Handle)> = Vec::new();
        let mut pres: Vec<(LProc, Vec<LFile>)> = Vec::with_capacity(wanted.len());
        for (pi, (lp, proc_q, params)) in wanted.into_iter().enumerate() {
            let mut files = Vec::new();
            if !g.sockets_only {
                if let Some(cwd) = params.as_ref().map(|pp| pp.current_directory.as_str()) {
                    if !cwd.is_empty() {
                        let mut path = cwd.to_string();
                        while path.len() > 3 && path.ends_with('\\') {
                            path.pop();
                        }
                        let info = self.stat_path(&mut worker, &path, g, &mut stats);
                        let network = path.starts_with(r"\\");
                        files.push(path_file(Fd::Cwd, path, true, network, info));
                    }
                }
                let image = proc_q.as_ref().and_then(sys::image_path);
                if let Some(img) = &image {
                    let info = self.stat_path(&mut worker, img, g, &mut stats);
                    files.push(path_file(
                        Fd::Txt,
                        img.clone(),
                        false,
                        img.starts_with(r"\\"),
                        info,
                    ));
                }
                let image_key = image.as_deref().map(path_key);
                let mapped = std::mem::take(&mut mapped_of[pi]);
                for nt in mapped {
                    let Some((path, network)) = dos.win32(&nt) else {
                        continue;
                    };
                    if image_key.as_deref() == Some(path_key(&path).as_str()) {
                        continue;
                    }
                    let info = self.stat_path(&mut worker, &path, g, &mut stats);
                    files.push(path_file(Fd::Mem, path, false, network, info));
                }
            }
            let entries = by_pid.get(&lp.pid).map(Vec::as_slice).unwrap_or(&[]);
            let source = if entries.is_empty() {
                None
            } else {
                sys::Proc::open(lp.pid, sys::PROCESS_DUP_HANDLE)
            };
            if let Some(src) = &source {
                for (ei, e) in entries.iter().enumerate() {
                    let _ = e;
                    let mut dup: Handle = null_mut();
                    // SAFETY: duplicating a handle value of the source
                    // process into ours; failures are skipped.
                    let td = Instant::now();
                    let ok = unsafe {
                        sys::DuplicateHandle(
                            src.raw(),
                            e.handle as Handle,
                            current,
                            &mut dup,
                            0,
                            0,
                            DUPLICATE_SAME_ACCESS,
                        )
                    } != 0;
                    if TRACE.load(AtomicOrdering::Relaxed) {
                        tick(&T_DUP, td);
                        N_DUP.fetch_add(1, AtomicOrdering::Relaxed);
                        if !ok {
                            N_DUP_FAIL.fetch_add(1, AtomicOrdering::Relaxed);
                        }
                    }
                    if ok {
                        jobs.push((pi, ei, dup));
                    }
                }
            }
            pres.push((lp, files));
        }

        // Phase B: the handle queries, at most POOL in flight.
        const POOL: usize = 16;
        let njobs = jobs.len();
        let mut results: Vec<Option<(JobResult, Option<String>)>> = Vec::with_capacity(njobs);
        results.resize_with(njobs, || None);
        let mut timeouts: Vec<Option<JobResult>> = Vec::with_capacity(njobs);
        timeouts.resize_with(njobs, || None);
        if njobs > 0 {
            let mut pool: Vec<Worker> = (0..POOL).map(|_| Worker::new()).collect();
            // slot -> job index, and its start time.
            let mut slot_job: Vec<Option<(usize, Instant)>> = vec![None; POOL];
            let mut next = 0usize;
            let mut finished = 0usize;
            while finished < njobs {
                // Fill idle slots.
                for (si, slot) in slot_job.iter_mut().enumerate() {
                    if next >= njobs {
                        break;
                    }
                    if slot.is_some() {
                        continue;
                    }
                    let job = Job {
                        kind: JOB_HANDLE,
                        handle: jobs[next].2 as usize,
                        flags,
                    };
                    if pool[si].begin(job) {
                        *slot = Some((next, Instant::now()));
                        next += 1;
                    } else {
                        // a slot that cannot start a worker counts this job
                        // failed and is retried with the next one.
                        results[next] = None;
                        finished += 1;
                        next += 1;
                    }
                }
                if finished >= njobs {
                    break;
                }
                // Wait on the busy workers' completion events. The wait
                // consumes the auto-reset signal, so a reported slot is
                // harvested directly, without re-probing.
                let mut evs: Vec<Handle> = Vec::with_capacity(POOL);
                let mut slot_of: Vec<usize> = Vec::with_capacity(POOL);
                for (si, slot) in slot_job.iter().enumerate() {
                    if slot.is_some() {
                        if let Some(ev) = pool[si].done_event() {
                            evs.push(ev);
                            slot_of.push(si);
                        }
                    }
                }
                if evs.is_empty() {
                    break;
                }
                // SAFETY: evs borrows the pool's event handles, all alive.
                let r = unsafe { WaitForMultipleObjects(evs.len() as u32, evs.as_ptr(), 0, 2) };
                let idx = r.wrapping_sub(WAIT_OBJECT_0) as usize;
                if idx < evs.len() {
                    let si = slot_of[idx];
                    if let Some((ji, started)) = slot_job[si].take() {
                        // SAFETY: the worker signalled completion, so the
                        // result block is stable to read.
                        let inner = pool[si].inner.as_ref();
                        let done = inner.map(|i| unsafe {
                            let res = *(*i.shared).res.get();
                            let name = if res.name_ok {
                                decode_name(&*(*i.shared).name.get())
                            } else {
                                None
                            };
                            (res, name)
                        });
                        results[ji] = done;
                        if TRACE.load(AtomicOrdering::Relaxed) {
                            T_JOB_OK.fetch_add(
                                started.elapsed().as_micros() as u64,
                                AtomicOrdering::Relaxed,
                            );
                            N_JOB_OK.fetch_add(1, AtomicOrdering::Relaxed);
                        }
                        finished += 1;
                    }
                }
                // Deadlines.
                for (si, slot) in slot_job.iter_mut().enumerate() {
                    let Some((ji, started)) = *slot else {
                        continue;
                    };
                    if started.elapsed().as_millis() as u32 > g.name_timeout_ms {
                        let partial = pool[si].kill();
                        results[ji] = None;
                        timeouts[ji] = partial;
                        if TRACE.load(AtomicOrdering::Relaxed) {
                            T_JOB_TOUT.fetch_add(
                                started.elapsed().as_micros() as u64,
                                AtomicOrdering::Relaxed,
                            );
                            N_JOB_TOUT.fetch_add(1, AtomicOrdering::Relaxed);
                        }
                        finished += 1;
                        *slot = None;
                    }
                }
            }
        }
        for (_, _, dup) in &jobs {
            // SAFETY: every duplicate is ours; the queries that referenced
            // it are done or dead.
            unsafe { sys::CloseHandle(*dup) };
        }

        // Phase C: build the file rows.
        let mut out = Vec::with_capacity(pres.len());
        let mut job_by_key: HashMap<(usize, usize), usize> = HashMap::with_capacity(njobs);
        for (ji, (pi, ei, _)) in jobs.iter().enumerate() {
            job_by_key.insert((*pi, *ei), ji);
        }
        for (pi, (mut lp, mut files)) in pres.into_iter().enumerate() {
            let entries = by_pid.get(&lp.pid).map(Vec::as_slice).unwrap_or(&[]);
            for (ei, e) in entries.iter().enumerate() {
                let Some(&ji) = job_by_key.get(&(pi, ei)) else {
                    continue;
                };
                let file = match &results[ji] {
                    Some((res, name)) => {
                        if g.sockets_only && !res.afd {
                            continue;
                        }
                        self.handle_file(e, res, name.clone(), &dos, &rows, &mut used, lp.pid)
                    }
                    None if g.sockets_only => continue,
                    None => {
                        // the query hung: the type is all that is known
                        let mut res: JobResult = unsafe { std::mem::zeroed() };
                        if let Some(partial) = &timeouts[ji] {
                            res.ftype = partial.ftype;
                            if TRACE.load(AtomicOrdering::Relaxed) {
                                eprintln!(
                                    "LSOF_TRACE timeout: pid={} handle={:#x} access={:#x} ftype={}",
                                    lp.pid, e.handle, e.access, partial.ftype
                                );
                            }
                        } else {
                            res.ftype = u32::MAX;
                        }
                        self.handle_file(e, &res, None, &dos, &rows, &mut used, lp.pid)
                    }
                };
                files.push(file);
            }
            // Endpoints of this process no handle accounted for.
            for (k, r) in rows.iter().enumerate() {
                if r.pid == lp.pid && !used[k] {
                    used[k] = true;
                    files.push(row_file(r));
                }
            }
            lp.files = files;
            out.push(lp);
        }
        trace_dump();
        out
    }

    fn host_name(&self, ip: &IpAddr) -> Option<String> {
        if let Some(v) = self.hosts.borrow().get(ip) {
            return v.clone();
        }
        let th = Instant::now();
        let r = reverse_lookup(ip);
        if TRACE.load(AtomicOrdering::Relaxed) {
            tick(&T_HOST, th);
            N_HOST.fetch_add(1, AtomicOrdering::Relaxed);
        }
        self.hosts.borrow_mut().insert(*ip, r.clone());
        r
    }

    /// Reverse-DNS answers are wanted for every address at once, and each
    /// unanswered query costs the resolver timeout in series (over a
    /// minute for a typical table). Overlap them: one thread per address
    /// batch, same resolver, same answers, bounded by the slowest query.
    fn prefetch_hosts(&self, ips: &[IpAddr]) {
        let mut missing: Vec<IpAddr> = ips
            .iter()
            .filter(|ip| !ip.is_unspecified() && !self.hosts.borrow().contains_key(*ip))
            .copied()
            .collect();
        missing.sort();
        missing.dedup();
        if missing.is_empty() {
            return;
        }
        // One lane per address (capped): a lane of one query answers in
        // the resolver's single-query latency, so the batch costs the
        // slowest answer instead of the sum of all of them. The batch is
        // NOT time-capped: every answer the serial walk would have
        // printed must still print, even when the resolver is slow.
        let lanes = missing.len().clamp(1, 32);
        let tp = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel::<(IpAddr, Option<String>)>();
        let chunk_len = missing.len().div_ceil(lanes).max(1);
        let mut expected = 0usize;
        for chunk in missing.chunks(chunk_len) {
            let chunk: Vec<IpAddr> = chunk.to_vec();
            let txc = tx.clone();
            let n = chunk.len();
            let lane = chunk.clone();
            let spawned = std::thread::Builder::new()
                .stack_size(256 * 1024)
                .spawn(move || {
                    for ip in lane {
                        let _ = txc.send((ip, reverse_lookup(&ip)));
                    }
                })
                .is_ok();
            if spawned {
                expected += n;
            } else {
                for ip in chunk {
                    // a lane that never started counts as an instant
                    // negative answer; the cache must not fall through to
                    // a serial re-query per address in the print pass.
                    self.hosts.borrow_mut().insert(ip, None);
                }
            }
        }
        drop(tx);
        // Bound the batch: one unanswerable query costs the resolver's
        // full retry path (past ten seconds on a host without a reachable
        // DNS server), and lanes answer in series. Whatever has not
        // answered within the deadline counts as the same negative answer
        // the print pass would have printed after the full timeout; the
        // straggler lanes finish in the background and are dropped.
        const HOST_BATCH_DEADLINE: std::time::Duration = std::time::Duration::from_secs(4);
        let mut got = 0usize;
        let deadline = tp + HOST_BATCH_DEADLINE;
        while got < expected {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok((ip, name)) => {
                    self.hosts.borrow_mut().insert(ip, name);
                    got += 1;
                }
                Err(_) => break,
            }
        }
        if got < expected {
            let mut still = HashSet::new();
            for ip in &missing {
                if !self.hosts.borrow().contains_key(ip) {
                    still.insert(*ip);
                }
            }
            for ip in still {
                self.hosts.borrow_mut().insert(ip, None);
            }
        }
        if TRACE.load(AtomicOrdering::Relaxed) {
            T_HOST.fetch_add(tp.elapsed().as_micros() as u64, AtomicOrdering::Relaxed);
            N_HOST.fetch_add(expected as u64, AtomicOrdering::Relaxed);
        }
    }

    fn service_name(&self, port: u16, tcp: bool) -> Option<String> {
        if let Some(v) = self.services.borrow().get(&(port, tcp)) {
            return v.clone();
        }
        let ts = Instant::now();
        let proto: &[u8] = if tcp { b"tcp\0" } else { b"udp\0" };
        // SAFETY: getservbyport returns a per-thread entry or null; the
        // name is copied out at once.
        let name = unsafe {
            let se = getservbyport(i32::from(port.to_be() as i16), proto.as_ptr());
            if se.is_null() || (*se).name.is_null() {
                None
            } else {
                Some(
                    std::ffi::CStr::from_ptr((*se).name as *const std::ffi::c_char)
                        .to_string_lossy()
                        .into_owned(),
                )
            }
        };
        if TRACE.load(AtomicOrdering::Relaxed) {
            tick(&T_SERVICE, ts);
            N_SERVICE.fetch_add(1, AtomicOrdering::Relaxed);
        }
        self.services.borrow_mut().insert((port, tcp), name.clone());
        name
    }

    fn service_port(&self, name: &str, proto: &str) -> Option<u16> {
        let name = std::ffi::CString::new(name).ok()?;
        let proto = std::ffi::CString::new(proto).ok()?;
        // SAFETY: NUL-terminated inputs; the entry is read at once.
        unsafe {
            let se = getservbyname(name.as_ptr() as *const u8, proto.as_ptr() as *const u8);
            if se.is_null() {
                None
            } else {
                Some(u16::from_be((*se).port as u16))
            }
        }
    }

    fn host_addrs(&self, name: &str) -> Vec<IpAddr> {
        let mut out: Vec<IpAddr> = Vec::new();
        if let Ok(addrs) = (name, 0u16).to_socket_addrs() {
            for a in addrs {
                if !out.contains(&a.ip()) {
                    out.push(a.ip());
                }
            }
        }
        out
    }

    fn user_id(&self, login: &str) -> Option<u32> {
        crate::winsys::imp::account_id_from_name(login).and_then(|id| id.parse().ok())
    }

    fn path_info(&self, path: &str, follow: bool) -> Result<PathInfo, String> {
        let api = crate::fs_win::api_path(self.ctx, path);
        if api.is_empty() {
            return Err(ENOENT.to_string());
        }
        let w = sys::wide(&api);
        // SAFETY: NUL-terminated path.
        let attrs = unsafe { GetFileAttributesW(w.as_ptr()) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            let e = unsafe { sys::GetLastError() };
            return Err(crate::fs_win::win32_reason(e).to_string());
        }
        let reparse = attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        let mut info = PathInfo {
            key: path_key(&api),
            is_dir: attrs & FILE_ATTRIBUTE_DIRECTORY != 0,
            is_link: reparse && !follow,
            ..PathInfo::default()
        };
        let mut flags = FILE_FLAG_BACKUP_SEMANTICS;
        if reparse && !follow {
            flags |= FILE_FLAG_OPEN_REPARSE_POINT;
        }
        // SAFETY: attribute-only open, closed below.
        let h = unsafe {
            sys::CreateFileW(
                w.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_ALL,
                null_mut(),
                OPEN_EXISTING,
                flags,
                null_mut(),
            )
        };
        if !invalid(h) {
            let mut bh = ByHandleFileInformation::default();
            // SAFETY: valid handle and output struct.
            if unsafe { GetFileInformationByHandle(h, &mut bh) } != 0 {
                info.dev = Some(bh.volume_serial);
                info.inode = Some(u64::from(bh.index_high) << 32 | u64::from(bh.index_low));
                if follow {
                    info.is_dir = bh.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
                }
            }
            unsafe { sys::CloseHandle(h) };
        }
        let mut root = vec![0u16; 1024];
        // SAFETY: the output buffer length is passed.
        if unsafe { GetVolumePathNameW(w.as_ptr(), root.as_mut_ptr(), root.len() as u32) } != 0 {
            info.is_mount = path_key(&sys::from_wide(&root)) == info.key;
        }
        Ok(info)
    }

    fn read_dir(&self, path: &str) -> Result<Vec<String>, String> {
        let api = crate::fs_win::api_path(self.ctx, path);
        match std::fs::read_dir(&api) {
            Ok(entries) => Ok(entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()),
            Err(e) => Err(match e.raw_os_error() {
                Some(code) => crate::fs_win::win32_reason(code as u32).to_string(),
                None => ENOENT.to_string(),
            }),
        }
    }

    fn sleep(&self, secs: u64) {
        std::thread::sleep(std::time::Duration::from_secs(secs));
    }

    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

// +M uses only the local endpoint mapper (NULL binding). No remote
// requests or assumptions about which dynamic ports belong to RPC.
fn local_rpc_names() -> HashMap<u16, String> {
    type Binding = *mut c_void;
    #[link(name = "Rpcrt4")]
    unsafe extern "system" {
        fn RpcMgmtEpEltInqBegin(
            binding: Binding,
            kind: u32,
            id: Binding,
            vers: u32,
            object: Binding,
            ctx: *mut Binding,
        ) -> i32;
        fn RpcMgmtEpEltInqNextW(
            ctx: Binding,
            id: *mut [u32; 5],
            binding: *mut Binding,
            object: Binding,
            note: *mut *mut u16,
        ) -> i32;
        fn RpcMgmtEpEltInqDone(ctx: *mut Binding) -> i32;
        fn RpcBindingToStringBindingW(binding: Binding, out: *mut *mut u16) -> i32;
        fn RpcBindingFree(binding: *mut Binding) -> i32;
        fn RpcStringFreeW(s: *mut *mut u16) -> i32;
    }
    unsafe fn string(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut len = 0;
        // SAFETY: RPC returns a NUL-terminated string valid until RpcStringFreeW.
        unsafe {
            while *p.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
        }
    }
    let mut names = HashMap::new();
    let null = std::ptr::null_mut();
    let mut ctx = null;
    // SAFETY: RPC_IF_ID is a GUID and two USHORTs (20 bytes, alignment
    // four). Every successful inquiry, binding and string is released here.
    unsafe {
        if RpcMgmtEpEltInqBegin(null, 0, null, 1, null, &mut ctx) != 0 {
            return names;
        }
        loop {
            let mut binding = null;
            let mut note = std::ptr::null_mut();
            let mut id = [0; 5];
            if RpcMgmtEpEltInqNextW(ctx, &mut id, &mut binding, null, &mut note) != 0 {
                break;
            }
            let mut text = std::ptr::null_mut();
            if RpcBindingToStringBindingW(binding, &mut text) == 0 {
                let value = string(text);
                if let Some(port) = value
                    .split_once("ncacn_ip_tcp:")
                    .and_then(|(_, addr)| addr.rsplit_once('['))
                    .and_then(|(_, tail)| tail.strip_suffix(']'))
                    .and_then(|p| p.parse::<u16>().ok())
                {
                    let label = string(note);
                    names.entry(port).or_insert_with(|| {
                        if label.is_empty() {
                            format!("{:08x}", id[0])
                        } else {
                            label
                        }
                    });
                }
                RpcStringFreeW(&mut text);
            }
            if !note.is_null() {
                RpcStringFreeW(&mut note);
            }
            RpcBindingFree(&mut binding);
        }
        RpcMgmtEpEltInqDone(&mut ctx);
    }
    names
}

#[test]
fn mapped_path_keeps_protocol_without_file_attributes() {
    // SAFETY: JobResult uses all-zero for an unanswered query.
    let mut result: JobResult = unsafe { std::mem::zeroed() };
    assert!(result.path_stat().is_none());
    result.protocol = 0x0042_0000;
    let file = path_file(
        Fd::Mem,
        "Z:\\mapped".into(),
        false,
        false,
        result.path_stat(),
    );
    assert_eq!(file.remote_protocol, result.protocol);
    assert_eq!(
        (file.dev, file.size, file.inode, file.nlink),
        (None, None, None, None)
    );
}
