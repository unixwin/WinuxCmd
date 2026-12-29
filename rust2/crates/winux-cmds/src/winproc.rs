//! Windows process-table, system-performance and disk queries shared by
//! the procps family (`ps`, `vmstat`) and `lsof` (WinuxCmd #1965, #1962,
//! #1966).
//!
//! Everything here is a read-only snapshot query. The command logic
//! (option parsing, selection, formatting, sorting) lives in the command
//! modules and works on the plain-data records defined below, so the unit
//! tests feed synthetic snapshots instead of the live process table.
//!
//! Data sources (all available to a non-elevated user unless noted):
//! * process/thread table: `NtQuerySystemInformation(SystemProcessInformation)`;
//!   one call yields every process with its threads, CPU times, memory
//!   counters, I/O counters, page-fault counts and the KTHREAD state/wait
//!   reason of every thread;
//! * per process (`PROCESS_QUERY_LIMITED_INFORMATION`): token user/group,
//!   command line (`ProcessCommandLineInformation`), image path, console
//!   host (`ProcessConsoleHostProcess`), priority class;
//! * per process with `PROCESS_VM_READ`: the RTL_USER_PROCESS_PARAMETERS
//!   console process-group id, environment block and current directory;
//! * system: performance counters (`SystemPerformanceInformation`), per-CPU
//!   times, `K32GetPerformanceInfo`, the boot time, the kernel's process
//!   creation sequence number, pool-tag allocator statistics;
//! * disks: `IOCTL_DISK_PERFORMANCE` on `\\.\PhysicalDriveN` and on volumes
//!   (opened with zero access rights, so no elevation is needed), drive
//!   layouts and volume disk extents.

/// FILETIME of the Unix epoch (100 ns ticks since 1601-01-01).
pub const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// 100 ns ticks per second.
pub const TICKS_PER_SEC: u64 = 10_000_000;

/// One thread of a [`ProcSnap`] (SYSTEM_THREAD_INFORMATION).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadSnap {
    pub tid: u32,
    /// 100 ns units.
    pub kernel_time: u64,
    pub user_time: u64,
    /// FILETIME.
    pub create_time: u64,
    pub priority: i32,
    pub base_priority: i32,
    pub context_switches: u32,
    /// KTHREAD_STATE.
    pub state: u32,
    /// KWAIT_REASON (meaningful while `state` is Waiting).
    pub wait_reason: u32,
}

/// One process of the system process table (SYSTEM_PROCESS_INFORMATION).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcSnap {
    pub pid: u32,
    pub ppid: u32,
    /// Terminal-services session id.
    pub session: u32,
    /// Image name ("bash.exe"); the pseudo processes have their bare
    /// names ("System", "Registry", "Memory Compression").
    pub image: String,
    /// FILETIME; 0 for the boot-time pseudo processes.
    pub create_time: u64,
    pub user_time: u64,
    pub kernel_time: u64,
    pub base_priority: i32,
    pub handle_count: u32,
    pub page_faults: u32,
    pub hard_faults: u32,
    pub virtual_size: u64,
    pub working_set: u64,
    pub private_working_set: u64,
    pub private_bytes: u64,
    pub read_ops: u64,
    pub write_ops: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub threads: Vec<ThreadSnap>,
}

// KTHREAD_STATE values.
const KSTATE_INITIALIZED: u32 = 0;
const KSTATE_READY: u32 = 1;
const KSTATE_RUNNING: u32 = 2;
const KSTATE_STANDBY: u32 = 3;
const KSTATE_TERMINATED: u32 = 4;
const KSTATE_WAITING: u32 = 5;
const KSTATE_TRANSITION: u32 = 6;
const KSTATE_DEFERRED_READY: u32 = 7;
const KSTATE_WAITING_FOR_PROCESS_IN_SWAP: u32 = 9;

/// KWAIT_REASON values that mean "suspended" (stopped, `T`).
fn wait_is_suspended(reason: u32) -> bool {
    matches!(reason, 5 | 12) // Suspended, WrSuspended
}

/// KWAIT_REASON values of uninterruptible paging waits (`D`): the Windows
/// face of Linux's disk sleep - FreePage, PageIn, PoolAllocation and their
/// Wr* twins, WrPageOut, WrProcessInSwap, WrPhysicalFault.
fn wait_is_uninterruptible(reason: u32) -> bool {
    matches!(reason, 1 | 2 | 3 | 8 | 9 | 10 | 19 | 23 | 39)
}

/// Linux task-state letter for one thread: `R` runnable (ready, running,
/// standby, deferred ready, initialized), `D` paging waits and stacks in
/// transition, `T` suspended, `S` every other wait, `Z` terminated.
pub fn thread_state_char(state: u32, wait_reason: u32) -> char {
    match state {
        KSTATE_INITIALIZED
        | KSTATE_READY
        | KSTATE_RUNNING
        | KSTATE_STANDBY
        | KSTATE_DEFERRED_READY => 'R',
        KSTATE_TERMINATED => 'Z',
        KSTATE_TRANSITION | KSTATE_WAITING_FOR_PROCESS_IN_SWAP => 'D',
        KSTATE_WAITING => {
            if wait_is_suspended(wait_reason) {
                'T'
            } else if wait_is_uninterruptible(wait_reason) {
                'D'
            } else {
                'S'
            }
        }
        _ => 'S',
    }
}

/// Linux process-state letter from the thread states. Windows has no main
/// thread, so the process takes the most active state of any thread:
/// a process object with no threads left is a zombie (`Z`, the exited
/// process still referenced by a handle), any runnable thread makes it
/// `R`, then `D`; it is stopped (`T`) only when every thread is suspended.
pub fn process_state_char(threads: &[ThreadSnap]) -> char {
    if threads.is_empty() {
        return 'Z';
    }
    let states: Vec<char> = threads
        .iter()
        .map(|t| thread_state_char(t.state, t.wait_reason))
        .collect();
    if states.contains(&'R') {
        'R'
    } else if states.contains(&'D') {
        'D'
    } else if states.iter().all(|&c| c == 'T') {
        'T'
    } else if states.iter().all(|&c| c == 'Z') {
        'Z'
    } else {
        'S'
    }
}

/// KWAIT_REASON names (the WCHAN face of a waiting Windows thread).
pub fn wait_reason_name(reason: u32) -> &'static str {
    const NAMES: [&str; 42] = [
        "Executive",
        "FreePage",
        "PageIn",
        "PoolAllocation",
        "DelayExecution",
        "Suspended",
        "UserRequest",
        "WrExecutive",
        "WrFreePage",
        "WrPageIn",
        "WrPoolAllocation",
        "WrDelayExecution",
        "WrSuspended",
        "WrUserRequest",
        "WrEventPair",
        "WrQueue",
        "WrLpcReceive",
        "WrLpcReply",
        "WrVirtualMemory",
        "WrPageOut",
        "WrRendezvous",
        "WrKeyedEvent",
        "WrTerminated",
        "WrProcessInSwap",
        "WrCpuRateControl",
        "WrCalloutStack",
        "WrKernel",
        "WrResource",
        "WrPushLock",
        "WrMutex",
        "WrQuantumEnd",
        "WrDispatchInt",
        "WrPreempted",
        "WrYieldExecution",
        "WrFastMutex",
        "WrGuardedMutex",
        "WrRundown",
        "WrAlertByThreadId",
        "WrDeferredPreempt",
        "WrPhysicalFault",
        "WrIoRing",
        "WrMdlCache",
    ];
    NAMES.get(reason as usize).copied().unwrap_or("Unknown")
}

/// Unix seconds of a FILETIME (0 stays 0).
pub fn filetime_to_unix(ft: u64) -> i64 {
    if ft == 0 {
        return 0;
    }
    (ft as i64 - FILETIME_UNIX_EPOCH as i64).div_euclid(TICKS_PER_SEC as i64)
}

/// Cygwin-compatible numeric id of a SID given its identifier authority
/// and sub-authorities - the same model as `win32_account_id_from_sid`
/// (src/utils/win32.cppm) and `winsys::imp::sid_to_account`: NT domain and
/// local accounts (S-1-5-21-x-y-z-RID) map to 0x30000+RID, mandatory
/// labels (S-1-16-RID) to 0x60000+RID, everything else to its RID
/// (S-1-5-18 SYSTEM is uid 18).
pub fn cygwin_id(authority: u64, subauthorities: &[u32]) -> u32 {
    let Some(&rid) = subauthorities.last() else {
        return 0;
    };
    if authority == 5 && subauthorities.first() == Some(&21) && subauthorities.len() >= 5 {
        0x30000u32.wrapping_add(rid)
    } else if authority == 16 {
        0x60000u32.wrapping_add(rid)
    } else {
        rid
    }
}

/// Parse a binary SID (revision, count, 6-byte authority, sub-authorities)
/// into (authority, sub-authorities); None for a malformed buffer.
pub fn parse_sid(sid: &[u8]) -> Option<(u64, Vec<u32>)> {
    if sid.len() < 8 || sid[0] != 1 {
        return None;
    }
    let count = sid[1] as usize;
    if sid.len() < 8 + 4 * count {
        return None;
    }
    let mut authority = 0u64;
    for &b in &sid[2..8] {
        authority = (authority << 8) | u64::from(b);
    }
    let subs = (0..count)
        .map(|i| {
            let o = 8 + 4 * i;
            u32::from_le_bytes([sid[o], sid[o + 1], sid[o + 2], sid[o + 3]])
        })
        .collect();
    Some((authority, subs))
}

/// Pool-tag allocator statistics (SYSTEM_POOLTAG): the Windows kernel
/// allocator's per-tag counters, the closest analog of Linux slab caches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolTag {
    pub tag: String,
    pub paged_allocs: u64,
    pub paged_frees: u64,
    pub paged_used: u64,
    pub nonpaged_allocs: u64,
    pub nonpaged_frees: u64,
    pub nonpaged_used: u64,
}

/// Disk I/O counters (DISK_PERFORMANCE) of one disk or volume.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskPerf {
    pub bytes_read: u64,
    pub bytes_written: u64,
    /// 100 ns, summed over every request (concurrent requests add up).
    pub read_time: u64,
    pub write_time: u64,
    /// 100 ns of idle time since the counters started.
    pub idle_time: u64,
    pub read_count: u64,
    pub write_count: u64,
    pub queue_depth: u64,
    pub split_count: u64,
}

/// Cygwin's block-device name for physical drive `n`: sda..sdz, then
/// sdaa..sdzz (Cygwin maps /dev/sdX onto \\.\PhysicalDriveN this way).
pub fn disk_name(n: u32) -> String {
    let n = n as usize;
    if n < 26 {
        format!("sd{}", (b'a' + n as u8) as char)
    } else {
        let hi = n / 26 - 1;
        let lo = n % 26;
        if hi < 26 {
            format!(
                "sd{}{}",
                (b'a' + hi as u8) as char,
                (b'a' + lo as u8) as char
            )
        } else {
            format!("PhysicalDrive{n}")
        }
    }
}

/// Inverse of [`disk_name`] plus the native spellings: `sda` -> 0,
/// `sdab` -> 27, `PhysicalDrive3` -> 3 (case-insensitive prefix).
/// Returns (disk, partition) where partition 0 is the whole disk.
pub fn parse_disk_name(name: &str) -> Option<(u32, u32)> {
    let lower = name.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("physicaldrive") {
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
            return rest.parse().ok().map(|d| (d, 0));
        }
        return None;
    }
    let rest = lower.strip_prefix("sd")?;
    let letters: String = rest
        .chars()
        .take_while(|c| c.is_ascii_lowercase())
        .collect();
    let digits = &rest[letters.len()..];
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let disk = match letters.as_bytes() {
        [a] => u32::from(a - b'a'),
        [a, b] => (u32::from(a - b'a') + 1) * 26 + u32::from(b - b'a'),
        _ => return None,
    };
    let part = if digits.is_empty() {
        0
    } else {
        let p: u32 = digits.parse().ok()?;
        if p == 0 {
            return None;
        }
        p
    };
    Some((disk, part))
}

#[cfg(windows)]
pub mod sys {
    //! The Win32/NT FFI surface of the procps family and lsof. Declared once
    //! here so the three commands never re-declare the same import with a
    //! different signature.

    use super::{DiskPerf, PoolTag, ProcSnap, ThreadSnap};
    use std::ffi::c_void;

    pub type Handle = *mut c_void;

    pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    pub const PROCESS_VM_READ: u32 = 0x0010;
    pub const PROCESS_DUP_HANDLE: u32 = 0x0040;
    const TOKEN_QUERY: u32 = 0x0008;
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
    const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
    const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
    struct UnicodeStringRaw {
        length: u16,
        maximum_length: u16,
        buffer: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
    struct SysProcInfo {
        next_entry_offset: u32,
        number_of_threads: u32,
        working_set_private_size: i64,
        hard_fault_count: u32,
        number_of_threads_high_watermark: u32,
        cycle_time: u64,
        create_time: i64,
        user_time: i64,
        kernel_time: i64,
        image_name: UnicodeStringRaw,
        base_priority: i32,
        unique_process_id: usize,
        inherited_from_unique_process_id: usize,
        handle_count: u32,
        session_id: u32,
        unique_process_key: usize,
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_page_count: usize,
        read_operation_count: i64,
        write_operation_count: i64,
        other_operation_count: i64,
        read_transfer_count: i64,
        write_transfer_count: i64,
        other_transfer_count: i64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
    struct SysThreadInfo {
        kernel_time: i64,
        user_time: i64,
        create_time: i64,
        wait_time: u32,
        start_address: usize,
        unique_process: usize,
        unique_thread: usize,
        priority: i32,
        base_priority: i32,
        context_switches: u32,
        thread_state: u32,
        wait_reason: u32,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = {
        assert!(std::mem::size_of::<SysProcInfo>() == 0x100);
        assert!(std::mem::size_of::<SysThreadInfo>() == 80);
    };

    #[repr(C)]
    pub struct MemoryStatusEx {
        pub length: u32,
        pub memory_load: u32,
        pub total_phys: u64,
        pub avail_phys: u64,
        pub total_page_file: u64,
        pub avail_page_file: u64,
        pub total_virtual: u64,
        pub avail_virtual: u64,
        pub avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct PerformanceInformation {
        pub cb: u32,
        pub commit_total: usize,
        pub commit_limit: usize,
        pub commit_peak: usize,
        pub physical_total: usize,
        pub physical_available: usize,
        pub system_cache: usize,
        pub kernel_total: usize,
        pub kernel_paged: usize,
        pub kernel_nonpaged: usize,
        pub page_size: usize,
        pub handle_count: u32,
        pub process_count: u32,
        pub thread_count: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
    struct ProcessorPerformance {
        idle_time: i64,
        kernel_time: i64,
        user_time: i64,
        dpc_time: i64,
        interrupt_time: i64,
        interrupt_count: u32,
        reserved: u32,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<ProcessorPerformance>() == 48);

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
    struct RawDiskPerformance {
        bytes_read: i64,
        bytes_written: i64,
        read_time: i64,
        write_time: i64,
        idle_time: i64,
        read_count: u32,
        write_count: u32,
        queue_depth: u32,
        split_count: u32,
        query_time: i64,
        storage_device_number: u32,
        storage_manager_name: [u16; 8],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
    struct RawPoolTag {
        tag: [u8; 4],
        paged_allocs: u32,
        paged_frees: u32,
        paged_used: usize,
        nonpaged_allocs: u32,
        nonpaged_frees: u32,
        nonpaged_used: usize,
    }

    #[repr(C)]
    #[allow(dead_code)] // FFI mirror: every field keeps the layout, only some are read
    struct ProcessBasicInformation {
        exit_status: i32,
        peb_base_address: usize,
        affinity_mask: usize,
        base_priority: i32,
        unique_process_id: usize,
        inherited_from_unique_process_id: usize,
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
        fn NtQueryInformationProcess(
            process: Handle,
            class: u32,
            info: *mut c_void,
            len: u32,
            ret: *mut u32,
        ) -> i32;
        pub fn NtQueryObject(
            handle: Handle,
            class: u32,
            info: *mut c_void,
            len: u32,
            ret: *mut u32,
        ) -> i32;
        pub fn NtQueryInformationFile(
            handle: Handle,
            iosb: *mut [usize; 2],
            info: *mut c_void,
            len: u32,
            class: u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        pub fn CloseHandle(h: Handle) -> i32;
        pub fn GetCurrentProcess() -> Handle;
        pub fn GetCurrentProcessId() -> u32;
        fn QueryFullProcessImageNameW(
            process: Handle,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn ReadProcessMemory(
            process: Handle,
            base: *const c_void,
            buf: *mut c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
        fn GetPriorityClass(h_process: *mut c_void) -> u32;
        fn GetSystemTimeAsFileTime(ft: *mut u64);
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
        fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn K32GetPerformanceInfo(info: *mut PerformanceInformation, cb: u32) -> i32;
        pub fn QueryDosDeviceW(device: *const u16, target: *mut u16, max: u32) -> u32;
        pub fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        pub fn DeviceIoControl(
            h: Handle,
            code: u32,
            in_buf: *const c_void,
            in_size: u32,
            out_buf: *mut c_void,
            out_size: u32,
            returned: *mut u32,
            overlapped: Handle,
        ) -> i32;
        fn FindFirstVolumeW(name: *mut u16, len: u32) -> Handle;
        fn FindNextVolumeW(h: Handle, name: *mut u16, len: u32) -> i32;
        fn FindVolumeClose(h: Handle) -> i32;
        fn GetVolumePathNamesForVolumeNameW(
            volume: *const u16,
            names: *mut u16,
            len: u32,
            ret: *mut u32,
        ) -> i32;
        pub fn DuplicateHandle(
            source_process: Handle,
            source: Handle,
            target_process: Handle,
            target: *mut Handle,
            access: u32,
            inherit: i32,
            options: u32,
        ) -> i32;
        pub fn GetLastError() -> u32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(
            token: Handle,
            class: u32,
            info: *mut c_void,
            length: u32,
            return_length: *mut u32,
        ) -> i32;
        fn GetLengthSid(psid: *const u8) -> u32;
    }

    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn from_wide(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    fn read_at<T: Copy>(buf: &[u8], off: usize) -> Option<T> {
        let end = off.checked_add(std::mem::size_of::<T>())?;
        if end > buf.len() {
            return None;
        }
        // SAFETY: bounds checked above; read_unaligned tolerates any offset.
        Some(unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off) as *const T) })
    }

    fn grow_status(status: i32) -> bool {
        status == STATUS_INFO_LENGTH_MISMATCH
            || status == STATUS_BUFFER_OVERFLOW
            || status == STATUS_BUFFER_TOO_SMALL
    }

    /// `NtQuerySystemInformation` for a variable-size class (process table,
    /// pool tags, per-CPU arrays) into a growing buffer with slack, since
    /// the table can grow between the sizing call and the real one.
    pub fn query_system(class: u32, initial: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; initial.max(16)];
        for _ in 0..12 {
            let mut needed = 0u32;
            let status = unsafe {
                NtQuerySystemInformation(
                    class,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut needed,
                )
            };
            if status >= 0 {
                if needed > 0 && (needed as usize) < buf.len() {
                    buf.truncate(needed as usize);
                }
                return Some(buf);
            }
            if !grow_status(status) {
                return None;
            }
            let next = (needed as usize).max(buf.len() * 2) + 0x10000;
            buf = vec![0u8; next];
        }
        None
    }

    /// `NtQuerySystemInformation` for a fixed-size class: the kernel wants
    /// the exact structure size (larger buffers are refused for some
    /// classes), so try `size` and then the size the kernel reports.
    pub fn query_system_fixed(class: u32, sizes: &[usize]) -> Option<Vec<u8>> {
        let mut tried = Vec::new();
        let mut queue: Vec<usize> = sizes.to_vec();
        while let Some(size) = queue.first().copied() {
            queue.remove(0);
            if tried.contains(&size) || size == 0 {
                continue;
            }
            tried.push(size);
            let mut buf = vec![0u8; size];
            let mut needed = 0u32;
            let status = unsafe {
                NtQuerySystemInformation(
                    class,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut needed,
                )
            };
            if status >= 0 {
                return Some(buf);
            }
            if !grow_status(status) {
                return None;
            }
            if needed > 0 {
                queue.insert(0, needed as usize);
            }
        }
        None
    }

    /// The whole process table with threads.
    pub fn snapshot() -> Option<Vec<ProcSnap>> {
        let buf = query_system(5, 1 << 20)?;
        let base = buf.as_ptr() as usize;
        let mut out = Vec::new();
        let mut off = 0usize;
        loop {
            let p: SysProcInfo = read_at(&buf, off)?;
            let image = {
                let len = p.image_name.length as usize / 2;
                let rel = p.image_name.buffer.wrapping_sub(base);
                if p.image_name.buffer != 0 && len > 0 && rel.saturating_add(len * 2) <= buf.len() {
                    let units: Vec<u16> = buf[rel..rel + len * 2]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&units)
                } else {
                    String::new()
                }
            };
            let mut threads = Vec::with_capacity(p.number_of_threads as usize);
            let tsize = std::mem::size_of::<SysThreadInfo>();
            let tbase = off + std::mem::size_of::<SysProcInfo>();
            for i in 0..p.number_of_threads as usize {
                let Some(t) = read_at::<SysThreadInfo>(&buf, tbase + i * tsize) else {
                    break;
                };
                threads.push(ThreadSnap {
                    tid: t.unique_thread as u32,
                    kernel_time: t.kernel_time.max(0) as u64,
                    user_time: t.user_time.max(0) as u64,
                    create_time: t.create_time.max(0) as u64,
                    priority: t.priority,
                    base_priority: t.base_priority,
                    context_switches: t.context_switches,
                    state: t.thread_state,
                    wait_reason: t.wait_reason,
                });
            }
            out.push(ProcSnap {
                pid: p.unique_process_id as u32,
                ppid: p.inherited_from_unique_process_id as u32,
                session: p.session_id,
                image,
                create_time: p.create_time.max(0) as u64,
                user_time: p.user_time.max(0) as u64,
                kernel_time: p.kernel_time.max(0) as u64,
                base_priority: p.base_priority,
                handle_count: p.handle_count,
                page_faults: p.page_fault_count,
                hard_faults: p.hard_fault_count,
                virtual_size: p.virtual_size as u64,
                working_set: p.working_set_size as u64,
                private_working_set: p.working_set_private_size.max(0) as u64,
                private_bytes: p.private_page_count as u64,
                read_ops: p.read_operation_count.max(0) as u64,
                write_ops: p.write_operation_count.max(0) as u64,
                read_bytes: p.read_transfer_count.max(0) as u64,
                write_bytes: p.write_transfer_count.max(0) as u64,
                threads,
            });
            if p.next_entry_offset == 0 {
                break;
            }
            off += p.next_entry_offset as usize;
        }
        Some(out)
    }

    /// An open process handle, closed on drop.
    pub struct Proc(Handle);

    impl Proc {
        pub fn open(pid: u32, access: u32) -> Option<Proc> {
            let h = unsafe { OpenProcess(access, 0, pid) };
            if h == 0 || h == -1 {
                None
            } else {
                Some(Proc(h as Handle))
            }
        }

        pub fn raw(&self) -> Handle {
            self.0
        }
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    fn query_process_info(h: Handle, class: u32, initial: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; initial];
        for _ in 0..4 {
            let mut needed = 0u32;
            let status = unsafe {
                NtQueryInformationProcess(
                    h,
                    class,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut needed,
                )
            };
            if status >= 0 {
                return Some(buf);
            }
            if !grow_status(status) {
                return None;
            }
            buf = vec![0u8; (needed as usize).max(buf.len() * 2)];
        }
        None
    }

    /// Command line (`ProcessCommandLineInformation`, Windows 8.1+): needs
    /// only PROCESS_QUERY_LIMITED_INFORMATION, unlike a PEB read.
    pub fn command_line(p: &Proc) -> Option<String> {
        let buf = query_process_info(p.0, 60, 1024)?;
        let us: UnicodeStringRaw = read_at(&buf, 0)?;
        let len = us.length as usize / 2;
        if len == 0 || us.buffer == 0 {
            return None;
        }
        let rel = us.buffer.wrapping_sub(buf.as_ptr() as usize);
        if rel.saturating_add(len * 2) > buf.len() {
            return None;
        }
        let units: Vec<u16> = buf[rel..rel + len * 2]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// Win32 image path (QueryFullProcessImageNameW).
    pub fn image_path(p: &Proc) -> Option<String> {
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(p.0, 0, buf.as_mut_ptr(), &mut size) };
        if ok == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }

    /// PID of the console host serving the process's console (conhost.exe
    /// or OpenConsole.exe), 0 when the process has no console.
    pub fn console_host_pid(p: &Proc) -> u32 {
        let mut value = 0usize;
        let status = unsafe {
            NtQueryInformationProcess(
                p.0,
                49,
                &mut value as *mut usize as *mut c_void,
                std::mem::size_of::<usize>() as u32,
                std::ptr::null_mut(),
            )
        };
        if status < 0 {
            0
        } else {
            (value & !3usize) as u32
        }
    }

    pub fn priority_class(p: &Proc) -> Option<u32> {
        let c = unsafe { GetPriorityClass(p.0) };
        if c == 0 {
            None
        } else {
            Some(c)
        }
    }

    /// The kernel's process-creation sequence number of a process
    /// (`ProcessSequenceNumber`, Windows 10 1803+): every process created
    /// since boot takes the next value, so the value of a fresh process is
    /// the number of processes created since boot.
    pub fn sequence_number(p: &Proc) -> Option<u64> {
        let mut value = 0u64;
        let status = unsafe {
            NtQueryInformationProcess(
                p.0,
                92,
                &mut value as *mut u64 as *mut c_void,
                8,
                std::ptr::null_mut(),
            )
        };
        if status < 0 || value == 0 {
            None
        } else {
            Some(value)
        }
    }

    /// A real (closable) handle to this process.
    pub fn current_process() -> Option<Proc> {
        Proc::open(
            unsafe { GetCurrentProcessId() },
            PROCESS_QUERY_LIMITED_INFORMATION,
        )
    }

    pub fn current_pid() -> u32 {
        unsafe { GetCurrentProcessId() }
    }

    /// A token account: Cygwin-model numeric id, account name, and the SID
    /// bytes (the cache key).
    #[derive(Clone, Debug, Default)]
    pub struct TokenAccount {
        pub id: u32,
        pub name: String,
        pub sid: Vec<u8>,
    }

    fn sid_bytes(sid: *const u8) -> Vec<u8> {
        if sid.is_null() {
            return Vec::new();
        }
        let len = unsafe { GetLengthSid(sid) } as usize;
        if len == 0 || len > 68 {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(sid, len) }.to_vec()
    }

    fn account_of(sid: *const u8, names: &mut super::NameCache) -> Option<TokenAccount> {
        let bytes = sid_bytes(sid);
        let (authority, subs) = super::parse_sid(&bytes)?;
        let id = super::cygwin_id(authority, &subs);
        let name = names.lookup(&bytes, || {
            crate::winsys::imp::sid_to_account(sid as *mut c_void).name
        });
        Some(TokenAccount {
            id,
            name,
            sid: bytes,
        })
    }

    fn token_info(p: &Proc, class: u32) -> Option<Vec<u8>> {
        let mut token: Handle = std::ptr::null_mut();
        if unsafe { OpenProcessToken(p.0, TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let mut needed = 0u32;
        unsafe { GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut needed) };
        let mut buf = vec![0u8; needed.max(4) as usize];
        let ok = unsafe {
            GetTokenInformation(
                token,
                class,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut needed,
            )
        };
        unsafe { CloseHandle(token) };
        if ok == 0 {
            None
        } else {
            Some(buf)
        }
    }

    /// Token user (TokenUser) of a process.
    pub fn token_user(p: &Proc, names: &mut super::NameCache) -> Option<TokenAccount> {
        let buf = token_info(p, 1)?;
        let sid: usize = read_at(&buf, 0)?;
        account_of(sid as *const u8, names)
    }

    /// Token primary group (TokenPrimaryGroup) of a process.
    pub fn token_group(p: &Proc, names: &mut super::NameCache) -> Option<TokenAccount> {
        let buf = token_info(p, 5)?;
        let sid: usize = read_at(&buf, 0)?;
        account_of(sid as *const u8, names)
    }

    /// Supplementary groups (TokenGroups) of a process.
    pub fn token_groups(p: &Proc, names: &mut super::NameCache) -> Vec<TokenAccount> {
        let Some(buf) = token_info(p, 2) else {
            return Vec::new();
        };
        let Some(count) = read_at::<u32>(&buf, 0) else {
            return Vec::new();
        };
        let entry = 2 * std::mem::size_of::<usize>();
        let start = std::mem::size_of::<usize>();
        let mut out = Vec::new();
        for i in 0..count as usize {
            let Some(sid) = read_at::<usize>(&buf, start + i * entry) else {
                break;
            };
            if let Some(acc) = account_of(sid as *const u8, names) {
                out.push(acc);
            }
        }
        out
    }

    /// TokenElevation: true when the token runs elevated.
    pub fn token_elevated(p: &Proc) -> bool {
        token_info(p, 20)
            .and_then(|b| read_at::<u32>(&b, 0))
            .map(|v| v != 0)
            .unwrap_or(false)
    }

    fn read_remote(p: &Proc, addr: usize, len: usize) -> Option<Vec<u8>> {
        if addr == 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        let mut read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                p.0,
                addr as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                len,
                &mut read,
            )
        };
        if ok == 0 || read != len {
            return None;
        }
        Some(buf)
    }

    /// Fields of the target's RTL_USER_PROCESS_PARAMETERS (64-bit layout;
    /// needs PROCESS_VM_READ).
    #[derive(Clone, Debug, Default)]
    pub struct ProcessParameters {
        /// Console process-group id (`ProcessGroupId`, Windows 8+): the
        /// group GenerateConsoleCtrlEvent targets - the Windows process
        /// group of a console job.
        pub process_group: u32,
        pub current_directory: String,
        /// Environment entries ("NAME=value").
        pub environment: Vec<String>,
    }

    #[cfg(target_pointer_width = "64")]
    pub fn process_parameters(p: &Proc, want_env: bool) -> Option<ProcessParameters> {
        let mut pbi: ProcessBasicInformation = unsafe { std::mem::zeroed() };
        let status = unsafe {
            NtQueryInformationProcess(
                p.0,
                0,
                &mut pbi as *mut ProcessBasicInformation as *mut c_void,
                std::mem::size_of::<ProcessBasicInformation>() as u32,
                std::ptr::null_mut(),
            )
        };
        if status < 0 || pbi.peb_base_address == 0 {
            return None;
        }
        let pp = read_remote(p, pbi.peb_base_address + 0x20, 8)?;
        let params = usize::from_le_bytes(pp[..8].try_into().ok()?);
        // MaximumLength/Length, then the fields up to ProcessGroupId.
        let head = read_remote(p, params, 0x40c)?;
        let length = u32::from_le_bytes(head[4..8].try_into().ok()?) as usize;
        let mut out = ProcessParameters::default();
        if length >= 0x40c {
            out.process_group = u32::from_le_bytes(head[0x408..0x40c].try_into().ok()?);
        }
        let cwd: UnicodeStringRaw = read_at(&head, 0x38)?;
        if cwd.length > 0 && cwd.length <= 0x8000 {
            if let Some(raw) = read_remote(p, cwd.buffer, cwd.length as usize) {
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                out.current_directory = String::from_utf16_lossy(&units);
            }
        }
        if want_env {
            let env_ptr = usize::from_le_bytes(head[0x80..0x88].try_into().ok()?);
            let env_size = u64::from_le_bytes(head[0x3f0..0x3f8].try_into().ok()?) as usize;
            let size = env_size.clamp(0, 1 << 20);
            if let Some(raw) = read_remote(p, env_ptr, size) {
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                for entry in units.split(|&u| u == 0) {
                    if entry.is_empty() {
                        break;
                    }
                    out.environment.push(String::from_utf16_lossy(entry));
                }
            }
        }
        Some(out)
    }

    #[cfg(not(target_pointer_width = "64"))]
    pub fn process_parameters(_p: &Proc, _want_env: bool) -> Option<ProcessParameters> {
        None
    }

    pub fn now_filetime() -> u64 {
        let mut ft = 0u64;
        unsafe { GetSystemTimeAsFileTime(&mut ft) };
        ft
    }

    /// Boot time (SystemTimeOfDayInformation.BootTime) as a FILETIME.
    pub fn boot_filetime() -> Option<u64> {
        let buf = query_system_fixed(3, &[48, 32])?;
        let boot: i64 = read_at(&buf, 0)?;
        if boot > 0 {
            Some(boot as u64)
        } else {
            None
        }
    }

    pub fn memory_status() -> Option<MemoryStatusEx> {
        let mut m = MemoryStatusEx {
            length: std::mem::size_of::<MemoryStatusEx>() as u32,
            memory_load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        };
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            Some(m)
        } else {
            None
        }
    }

    pub fn performance_info() -> Option<PerformanceInformation> {
        let mut info = PerformanceInformation {
            cb: std::mem::size_of::<PerformanceInformation>() as u32,
            ..Default::default()
        };
        let ok = unsafe {
            K32GetPerformanceInfo(
                &mut info,
                std::mem::size_of::<PerformanceInformation>() as u32,
            )
        };
        if ok != 0 {
            Some(info)
        } else {
            None
        }
    }

    /// System-wide times (idle, kernel including idle, user), 100 ns.
    pub fn system_times() -> Option<(u64, u64, u64)> {
        let (mut idle, mut kernel, mut user) = (0u64, 0u64, 0u64);
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0 {
            Some((idle, kernel, user))
        } else {
            None
        }
    }

    /// Per-CPU (dpc_time, interrupt_time, interrupt_count) sums, 100 ns.
    pub fn processor_dpc_interrupt() -> (u64, u64, u64) {
        let size = std::mem::size_of::<ProcessorPerformance>();
        let Some(buf) = query_system(8, size * 64) else {
            return (0, 0, 0);
        };
        let (mut dpc, mut intr, mut count) = (0u64, 0u64, 0u64);
        for chunk in buf.chunks_exact(size) {
            if let Some(p) = read_at::<ProcessorPerformance>(chunk, 0) {
                dpc += p.dpc_time.max(0) as u64;
                intr += p.interrupt_time.max(0) as u64;
                count += u64::from(p.interrupt_count);
            }
        }
        (dpc, intr, count)
    }

    /// SystemPerformanceInformation counters used by vmstat:
    /// (PageReadCount, DirtyPagesWriteCount, ContextSwitches). The structure
    /// grew in Windows 10 (344 bytes) from 312.
    pub fn paging_and_switches() -> Option<(u32, u32, u32)> {
        let buf = query_system_fixed(2, &[344, 312])?;
        let page_reads: u32 = read_at(&buf, 80)?;
        let dirty_writes: u32 = read_at(&buf, 96)?;
        let switches: u32 = read_at(&buf, 296)?;
        Some((page_reads, dirty_writes, switches))
    }

    /// System file-cache working-set size in bytes (SystemFileCacheInformation).
    pub fn file_cache_bytes() -> Option<u64> {
        let buf = query_system_fixed(21, &[std::mem::size_of::<usize>() * 8])?;
        let current: usize = read_at(&buf, 0)?;
        Some(current as u64)
    }

    /// Pool-tag allocator statistics (SystemPoolTagInformation).
    pub fn pool_tags() -> Option<Vec<PoolTag>> {
        let buf = query_system(22, 1 << 18)?;
        let count: u32 = read_at(&buf, 0)?;
        let start = std::mem::size_of::<usize>();
        let size = std::mem::size_of::<RawPoolTag>();
        let mut out = Vec::new();
        for i in 0..count as usize {
            let Some(t) = read_at::<RawPoolTag>(&buf, start + i * size) else {
                break;
            };
            let tag: String = t
                .tag
                .iter()
                .map(|&b| {
                    if (0x20..0x7f).contains(&b) {
                        b as char
                    } else {
                        '?'
                    }
                })
                .collect();
            out.push(PoolTag {
                tag: tag.trim_end().to_string(),
                paged_allocs: u64::from(t.paged_allocs),
                paged_frees: u64::from(t.paged_frees),
                paged_used: t.paged_used as u64,
                nonpaged_allocs: u64::from(t.nonpaged_allocs),
                nonpaged_frees: u64::from(t.nonpaged_frees),
                nonpaged_used: t.nonpaged_used as u64,
            });
        }
        Some(out)
    }

    const GENERIC_NONE: u32 = 0;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const OPEN_EXISTING: u32 = 3;
    const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;
    const IOCTL_DISK_GET_DRIVE_LAYOUT_EX: u32 = 0x0007_0050;
    const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

    /// A device handle opened with zero access rights (query-only IOCTLs
    /// need no elevation), closed on drop.
    struct Device(Handle);

    impl Device {
        fn open(path: &str) -> Option<Device> {
            let w = wide(path);
            let h = unsafe {
                CreateFileW(
                    w.as_ptr(),
                    GENERIC_NONE,
                    FILE_SHARE_READ_WRITE,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if h as isize == -1 || h.is_null() {
                None
            } else {
                Some(Device(h))
            }
        }

        fn ioctl(&self, code: u32, out: &mut [u8]) -> Option<usize> {
            let mut returned = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    self.0,
                    code,
                    std::ptr::null(),
                    0,
                    out.as_mut_ptr() as *mut c_void,
                    out.len() as u32,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                None
            } else {
                Some(returned as usize)
            }
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    fn perf_of(dev: &Device) -> Option<DiskPerf> {
        let mut buf = vec![0u8; std::mem::size_of::<RawDiskPerformance>()];
        dev.ioctl(IOCTL_DISK_PERFORMANCE, &mut buf)?;
        let p: RawDiskPerformance = read_at(&buf, 0)?;
        Some(DiskPerf {
            bytes_read: p.bytes_read.max(0) as u64,
            bytes_written: p.bytes_written.max(0) as u64,
            read_time: p.read_time.max(0) as u64,
            write_time: p.write_time.max(0) as u64,
            idle_time: p.idle_time.max(0) as u64,
            read_count: u64::from(p.read_count),
            write_count: u64::from(p.write_count),
            queue_depth: u64::from(p.queue_depth),
            split_count: u64::from(p.split_count),
        })
    }

    /// I/O counters of `\\.\PhysicalDriveN`.
    pub fn disk_perf(n: u32) -> Option<DiskPerf> {
        perf_of(&Device::open(&format!(r"\\.\PhysicalDrive{n}"))?)
    }

    /// The physical drives that answer, in drive order (gaps allowed; the
    /// scan stops after four consecutive misses).
    pub fn disks() -> Vec<(u32, DiskPerf)> {
        let mut out = Vec::new();
        let mut misses = 0;
        for n in 0..64u32 {
            if misses >= 4 {
                break;
            }
            match disk_perf(n) {
                Some(p) => {
                    out.push((n, p));
                    misses = 0;
                }
                None => misses += 1,
            }
        }
        out
    }

    /// Partition table of a drive: (partition number, starting offset).
    pub fn partitions(n: u32) -> Vec<(u32, u64)> {
        let Some(dev) = Device::open(&format!(r"\\.\PhysicalDrive{n}")) else {
            return Vec::new();
        };
        let mut buf = vec![0u8; 64 * 1024];
        if dev
            .ioctl(IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &mut buf)
            .is_none()
        {
            return Vec::new();
        }
        // DRIVE_LAYOUT_INFORMATION_EX: PartitionStyle u32, PartitionCount
        // u32, a 40-byte MBR/GPT union, then PARTITION_INFORMATION_EX[144]
        // (StartingOffset i64 @8, PartitionLength i64 @16, PartitionNumber
        // u32 @24 after a 4-byte style + 4 pad).
        let Some(count) = read_at::<u32>(&buf, 4) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for i in 0..count as usize {
            let e = 48 + i * 144;
            let (Some(start), Some(len), Some(num)) = (
                read_at::<i64>(&buf, e + 8),
                read_at::<i64>(&buf, e + 16),
                read_at::<u32>(&buf, e + 24),
            ) else {
                break;
            };
            if num != 0 && len > 0 {
                out.push((num, start.max(0) as u64));
            }
        }
        out.sort_unstable();
        out
    }

    /// A mounted volume: GUID path, mount points, and its first disk extent
    /// (disk number, starting offset).
    #[derive(Clone, Debug, Default)]
    pub struct Volume {
        pub guid_path: String,
        pub mount_points: Vec<String>,
        pub extent: Option<(u32, u64)>,
    }

    pub fn volumes() -> Vec<Volume> {
        let mut out = Vec::new();
        let mut name = vec![0u16; 64];
        let h = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
        if h as isize == -1 || h.is_null() {
            return out;
        }
        loop {
            let guid = from_wide(&name);
            let mut vol = Volume {
                guid_path: guid.clone(),
                ..Default::default()
            };
            let w = wide(&guid);
            let mut paths = vec![0u16; 1024];
            let mut ret = 0u32;
            if unsafe {
                GetVolumePathNamesForVolumeNameW(
                    w.as_ptr(),
                    paths.as_mut_ptr(),
                    paths.len() as u32,
                    &mut ret,
                )
            } != 0
            {
                for p in paths.split(|&u| u == 0) {
                    if p.is_empty() {
                        break;
                    }
                    vol.mount_points.push(String::from_utf16_lossy(p));
                }
            }
            let device = guid.trim_end_matches('\\');
            if let Some(dev) = Device::open(device) {
                let mut ext = vec![0u8; 256];
                if dev
                    .ioctl(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &mut ext)
                    .is_some()
                {
                    // VOLUME_DISK_EXTENTS: NumberOfDiskExtents u32, pad,
                    // DISK_EXTENT{DiskNumber u32, pad, StartingOffset i64, ExtentLength i64}
                    let n: Option<u32> = read_at(&ext, 0);
                    let disk: Option<u32> = read_at(&ext, 8);
                    let start: Option<i64> = read_at(&ext, 16);
                    if let (Some(n), Some(d), Some(s)) = (n, disk, start) {
                        if n >= 1 {
                            vol.extent = Some((d, s.max(0) as u64));
                        }
                    }
                }
            }
            out.push(vol);
            if unsafe { FindNextVolumeW(h, name.as_mut_ptr(), name.len() as u32) } == 0 {
                break;
            }
        }
        unsafe { FindVolumeClose(h) };
        out
    }

    /// I/O counters of a volume (`\\?\Volume{...}` or `\\.\C:`).
    pub fn volume_perf(device: &str) -> Option<DiskPerf> {
        perf_of(&Device::open(device.trim_end_matches('\\'))?)
    }

    /// NT device prefix -> drive letter ("\Device\HarddiskVolume3" -> "C:").
    pub fn dos_device_map() -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut target = vec![0u16; 1024];
        for letter in b'A'..=b'Z' {
            let drive = format!("{}:", letter as char);
            let w = wide(&drive);
            let n =
                unsafe { QueryDosDeviceW(w.as_ptr(), target.as_mut_ptr(), target.len() as u32) };
            if n == 0 {
                continue;
            }
            out.push((from_wide(&target), drive));
        }
        out
    }
}

#[cfg(not(windows))]
pub mod sys {
    //! Non-Windows builds keep the workspace compiling; the commands report
    //! an empty system there (the product and the gate run on Windows).

    use super::{DiskPerf, PoolTag, ProcSnap};

    pub fn snapshot() -> Option<Vec<ProcSnap>> {
        None
    }
    pub fn current_pid() -> u32 {
        std::process::id()
    }
    pub fn now_filetime() -> u64 {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        super::FILETIME_UNIX_EPOCH + secs * super::TICKS_PER_SEC
    }
    pub fn boot_filetime() -> Option<u64> {
        None
    }
    pub fn pool_tags() -> Option<Vec<PoolTag>> {
        None
    }
    pub fn disks() -> Vec<(u32, DiskPerf)> {
        Vec::new()
    }
    pub fn partitions(_n: u32) -> Vec<(u32, u64)> {
        Vec::new()
    }
}

/// Per-snapshot cache of SID -> account name (LookupAccountSidW is an LSA
/// round trip; a process table repeats a handful of SIDs hundreds of times).
#[derive(Default)]
pub struct NameCache {
    names: std::collections::HashMap<Vec<u8>, String>,
}

impl NameCache {
    pub fn lookup(&mut self, sid: &[u8], resolve: impl FnOnce() -> String) -> String {
        if let Some(n) = self.names.get(sid) {
            return n.clone();
        }
        let n = resolve();
        self.names.insert(sid.to_vec(), n.clone());
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(state: u32, wait: u32) -> ThreadSnap {
        ThreadSnap {
            state,
            wait_reason: wait,
            ..Default::default()
        }
    }

    #[test]
    fn thread_states_map_to_linux_letters() {
        assert_eq!(thread_state_char(2, 0), 'R');
        assert_eq!(thread_state_char(1, 0), 'R');
        assert_eq!(thread_state_char(7, 0), 'R');
        assert_eq!(thread_state_char(5, 6), 'S'); // UserRequest
        assert_eq!(thread_state_char(5, 5), 'T'); // Suspended
        assert_eq!(thread_state_char(5, 12), 'T'); // WrSuspended
        assert_eq!(thread_state_char(5, 9), 'D'); // WrPageIn
        assert_eq!(thread_state_char(6, 0), 'D'); // Transition
        assert_eq!(thread_state_char(4, 0), 'Z');
    }

    #[test]
    fn process_state_takes_the_most_active_thread() {
        assert_eq!(process_state_char(&[]), 'Z');
        assert_eq!(process_state_char(&[t(5, 6), t(2, 0)]), 'R');
        assert_eq!(process_state_char(&[t(5, 6), t(5, 9)]), 'D');
        assert_eq!(process_state_char(&[t(5, 5), t(5, 12)]), 'T');
        assert_eq!(process_state_char(&[t(5, 5), t(5, 6)]), 'S');
    }

    #[test]
    fn wait_reason_names() {
        assert_eq!(wait_reason_name(6), "UserRequest");
        assert_eq!(wait_reason_name(15), "WrQueue");
        assert_eq!(wait_reason_name(999), "Unknown");
    }

    #[test]
    fn cygwin_uid_model() {
        // S-1-5-21-a-b-c-1001 -> 0x30000 + 1001 = 197609
        assert_eq!(cygwin_id(5, &[21, 1, 2, 3, 1001]), 197_609);
        // S-1-5-18 (SYSTEM) -> 18
        assert_eq!(cygwin_id(5, &[18]), 18);
        // S-1-16-12288 (High mandatory level)
        assert_eq!(cygwin_id(16, &[12288]), 0x60000 + 12288);
        assert_eq!(cygwin_id(5, &[]), 0);
    }

    #[test]
    fn sid_parsing() {
        // S-1-5-18
        let sid = [1u8, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        assert_eq!(parse_sid(&sid), Some((5, vec![18])));
        assert_eq!(parse_sid(&[1u8, 2, 0, 0]), None);
    }

    #[test]
    fn disk_names_follow_cygwin() {
        assert_eq!(disk_name(0), "sda");
        assert_eq!(disk_name(25), "sdz");
        assert_eq!(disk_name(26), "sdaa");
        assert_eq!(disk_name(27), "sdab");
        assert_eq!(parse_disk_name("sda"), Some((0, 0)));
        assert_eq!(parse_disk_name("sdb2"), Some((1, 2)));
        assert_eq!(parse_disk_name("sdab"), Some((27, 0)));
        assert_eq!(parse_disk_name("PhysicalDrive3"), Some((3, 0)));
        assert_eq!(parse_disk_name("sda0"), None);
        assert_eq!(parse_disk_name("hda1"), None);
        assert_eq!(parse_disk_name("C:"), None);
    }

    #[test]
    fn filetime_epoch_conversion() {
        assert_eq!(filetime_to_unix(FILETIME_UNIX_EPOCH), 0);
        assert_eq!(filetime_to_unix(FILETIME_UNIX_EPOCH + 5 * TICKS_PER_SEC), 5);
        assert_eq!(filetime_to_unix(0), 0);
    }
}
