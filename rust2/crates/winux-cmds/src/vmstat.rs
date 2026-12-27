//! `vmstat` — procps 4.0.4 virtual memory statistics on Windows (#1488).
//!
//! Mirrors `src/commands/vmstat.cpp`: explicit `Io`/`Ctx`, zero globals,
//! std-only Win32 FFI (`GlobalMemoryStatusEx`, `GetTickCount64`,
//! `GetSystemTimes`, `NtQuerySystemInformation`, `IOCTL_DISK_PERFORMANCE`,
//! `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`) with deterministic non-Windows
//! fallbacks for host unit tests.
//!
//! Column semantics follow upstream procps-ng 4.0.4 `src/vmstat.c`. The
//! counters that have no Windows source (si/so, wa/st/gu, merged IO, the
//! slab table, a cumulative fork count) are tracked by #1962.

use std::ffi::OsString;
use std::io::Write;
use std::thread;
use std::time::Duration;

use crate::argopt;
use winux_core::{i18n, tr, usage_error, CmdResult, Ctx, Io};

/// procps-ng release the port's output is pinned to (measured: `vmstat
/// --version` on the oracle prints exactly `vmstat from procps-ng 4.0.4`).
const PROCPS_VERSION: &str = "4.0.4";

/// usage(): the src/vmstat.c usage block, byte for byte. USAGE_HEADER is
/// "\nUsage:\n", so the text opens with a blank line.
const VMSTAT_HELP: &str = "\n\
Usage:
 vmstat [options] [delay [count]]

Options:
 -a, --active           active/inactive memory
 -f, --forks            number of forks since boot
 -m, --slabs            slabinfo
 -n, --one-header       do not redisplay header
 -s, --stats            event counter statistics
 -d, --disk             disk statistics
 -D, --disk-sum         summarize disk statistics
 -p, --partition <dev>  partition specific statistics
 -S, --unit <char>      define display unit
 -w, --wide             wide output
 -t, --timestamp        show timestamp
 -y, --no-first         skips first line of output

 -h, --help     display this help and exit
 -V, --version  output version information and exit

For more details see vmstat(8).
";

/// statMode bits of src/vmstat.c: the options OR them together, and the
/// switch at the end of main() runs the one mode that is set.
const STAT_VMSTAT: u32 = 0;
const STAT_DISK: u32 = 0x0000_0001;
const STAT_SUM: u32 = 0x0000_0002;
const STAT_SLAB: u32 = 0x0000_0004;
const STAT_PARTITION: u32 = 0x0000_0008;
const STAT_DISKSUM: u32 = 0x0000_0010;

struct Config {
    mode: u32,
    active: bool,
    wide: bool,
    one_header: bool,
    timestamp: bool,
    no_first: bool,
    partition: String,
    data_unit: u64,
    unit_char: char,
    has_delay: bool,
    delay: u64,
    infinite: bool,
    num_updates: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: STAT_VMSTAT,
            active: false,
            wide: false,
            one_header: false,
            timestamp: false,
            no_first: false,
            partition: String::new(),
            data_unit: 1024,
            unit_char: 'K',
            has_delay: false,
            delay: 0,
            infinite: false,
            num_updates: 1,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Sample {
    mem_used_swap_kib: u64,
    mem_free_kib: u64,
    mem_buffer_kib: u64,
    mem_cache_kib: u64,
    mem_active_kib: u64,
    mem_inactive_kib: u64,
    swap_total_kib: u64,
    swap_used_kib: u64,
    swap_free_kib: u64,
    phys_total_kib: u64,
    phys_used_kib: u64,
    pswpin_pages: u64,
    pswpout_pages: u64,
    pgpgin_kib: u64,
    pgpgout_kib: u64,
    interrupts: u64,
    ctx_switches: u64,
    cpu_user: u64,
    cpu_sys: u64,
    cpu_idle: u64,
    procs_running: u64,
    procs_blocked: u64,
    process_count: u64,
    epoch: Duration,
    uptime: Duration,
}

#[derive(Clone, Copy, Default)]
struct DiskStats {
    index: i32,
    reads: u64,
    read_sectors: u64,
    read_ms: u64,
    writes: u64,
    write_sectors: u64,
    write_ms: u64,
    queue_depth: u64,
}

#[cfg(windows)]
mod sys {
    use super::{DiskStats, Duration, Sample};
    use std::ffi::c_void;
    use std::ptr;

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
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct ConsoleScreenBufferInfo {
        size: Coord,
        cursor_pos: Coord,
        attributes: u16,
        window: SmallRect,
        max_window_size: Coord,
    }

    #[repr(C)]
    struct FileCacheInfo {
        current_size: usize,
        peak_size: usize,
        page_fault_count: u32,
        minimum_working_set: usize,
        maximum_working_set: usize,
        current_size_including_transition: usize,
        peak_size_including_transition: usize,
        transition_reallocation_count: u32,
        flags: u32,
    }

    #[repr(C)]
    struct PerformanceHead {
        idle_process_time: i64,
        io_read_transfer_count: i64,
        io_write_transfer_count: i64,
        io_other_transfer_count: i64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcessorPerformanceInfo {
        idle_time: i64,
        kernel_time: i64,
        user_time: i64,
        dpc_time: i64,
        interrupt_time: i64,
        interrupt_count: u32,
        reserved: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct VmThreadEntry {
        kernel_time: i64,
        user_time: i64,
        create_time: i64,
        wait_time: u32,
        reserved0: u32,
        start_address: *mut c_void,
        unique_process: *mut c_void,
        unique_thread: *mut c_void,
        priority: i32,
        base_priority: i32,
        context_switches: u32,
        thread_state: u32,
        wait_reason: u32,
        reserved1: u32,
    }

    #[repr(C)]
    struct DiskPerformance {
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
    #[derive(Clone, Copy, Default)]
    struct DiskExtent {
        disk_number: u32,
        _pad: u32,
        starting_offset: i64,
        extent_length: i64,
    }

    #[repr(C)]
    struct VolumeDiskExtents {
        number_of_disk_extents: u32,
        _pad: u32,
        extents: [DiskExtent; 8],
    }

    const INVALID_HANDLE_VALUE: isize = -1;
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;
    const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
        fn GetSystemTimes(
            idle: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn GetModuleHandleW(name: *const u16) -> isize;
        fn GetProcAddress(module: isize, proc_name: *const u8) -> *const c_void;
        fn CreateFileW(
            file_name: *const u16,
            desired_access: u32,
            share_mode: u32,
            security_attributes: *mut c_void,
            creation_disposition: u32,
            flags_and_attributes: u32,
            template_file: isize,
        ) -> isize;
        fn DeviceIoControl(
            device: isize,
            io_control_code: u32,
            in_buffer: *const c_void,
            in_buffer_size: u32,
            out_buffer: *mut c_void,
            out_buffer_size: u32,
            bytes_returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(handle: isize) -> i32;
        fn GetLogicalDrives() -> u32;
        fn GetStdHandle(n_std_handle: u32) -> isize;
        fn GetConsoleScreenBufferInfo(
            handle: isize,
            info: *mut ConsoleScreenBufferInfo,
        ) -> i32;
        fn GetLocalTime(lp_system_time: *mut SystemTime);
    }

    type NtQuerySystemInformationFn =
        unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

    fn nt_query(info_class: u32, initial_size: usize) -> Vec<u8> {
        let mut ntdll_w: Vec<u16> = "ntdll.dll".encode_utf16().collect();
        ntdll_w.push(0);
        let hmod = unsafe { GetModuleHandleW(ntdll_w.as_ptr()) };
        if hmod == 0 {
            return Vec::new();
        }
        let proc_ptr =
            unsafe { GetProcAddress(hmod, b"NtQuerySystemInformation\0".as_ptr()) };
        if proc_ptr.is_null() {
            return Vec::new();
        }
        let func: NtQuerySystemInformationFn = unsafe { std::mem::transmute(proc_ptr) };
        let mut buf = vec![0u8; initial_size];
        let mut needed: u32 = 0;
        let mut status = unsafe {
            func(
                info_class,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut needed,
            )
        };
        let mut attempts = 0;
        while status == 0xC000_0004u32 as i32 && attempts < 6 {
            let next_len = if needed > 0 {
                needed as usize
            } else {
                buf.len() * 2
            };
            buf.resize(next_len, 0);
            status = unsafe {
                func(
                    info_class,
                    buf.as_mut_ptr().cast::<c_void>(),
                    buf.len() as u32,
                    &mut needed,
                )
            };
            attempts += 1;
        }
        if status != 0 {
            return Vec::new();
        }
        buf
    }

    fn filetime_ticks(ft: FileTime) -> u64 {
        (u64::from(ft.high) << 32) | u64::from(ft.low)
    }

    /// The uptime clock the sampler reads, in milliseconds (the #1962 row 14
    /// pin compares the sampled uptime against it).
    #[cfg(all(test, windows))]
    pub fn tick_ms() -> u64 {
        unsafe { GetTickCount64() }
    }

    pub fn take_sample() -> Sample {
        let mut s = Sample {
            // Pair these clocks before collecting the slower system counters.
            epoch: super::now_epoch(),
            uptime: Duration::from_millis(unsafe { GetTickCount64() }),
            ..Sample::default()
        };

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
            s.phys_total_kib = mem.ull_total_phys / 1024;
            s.phys_used_kib = mem.ull_total_phys.saturating_sub(mem.ull_avail_phys) / 1024;
            s.mem_free_kib = mem.ull_avail_phys / 1024;
            s.swap_total_kib = mem.ull_total_page_file / 1024;
            s.swap_free_kib = mem.ull_avail_page_file / 1024;
            s.swap_used_kib = s.swap_total_kib.saturating_sub(s.swap_free_kib);
            s.mem_used_swap_kib = s.swap_used_kib;
            s.mem_active_kib = s.phys_used_kib;
        }

        let cache_buf = nt_query(21, std::mem::size_of::<FileCacheInfo>());
        if cache_buf.len() >= std::mem::size_of::<FileCacheInfo>() {
            let info = unsafe { ptr::read_unaligned(cache_buf.as_ptr().cast::<FileCacheInfo>()) };
            s.mem_cache_kib = (info.current_size as u64) / 1024;
        }

        let perf_buf = nt_query(2, 4096);
        if perf_buf.len() >= std::mem::size_of::<PerformanceHead>() {
            let perf =
                unsafe { ptr::read_unaligned(perf_buf.as_ptr().cast::<PerformanceHead>()) };
            s.pgpgin_kib = (perf.io_read_transfer_count.max(0) as u64) / 1024;
            s.pgpgout_kib = (perf.io_write_transfer_count.max(0) as u64) / 1024;
        }

        let cpu_elem = std::mem::size_of::<ProcessorPerformanceInfo>();
        let cpu_buf = nt_query(1, cpu_elem * 64);
        if !cpu_buf.is_empty() {
            let count = cpu_buf.len() / cpu_elem;
            for i in 0..count {
                let info = unsafe {
                    ptr::read_unaligned(
                        cpu_buf.as_ptr().add(i * cpu_elem).cast::<ProcessorPerformanceInfo>(),
                    )
                };
                s.interrupts += u64::from(info.interrupt_count);
            }
        }

        let mut idle = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0 {
            s.cpu_idle = filetime_ticks(idle);
            s.cpu_user = filetime_ticks(user);
            let k = filetime_ticks(kernel);
            s.cpu_sys = k.saturating_sub(s.cpu_idle);
        }

        // SystemProcessInformation = 5
        const PROC_HEADER_SIZE: usize = 256;
        let thread_size = std::mem::size_of::<VmThreadEntry>();
        let procs_buf = nt_query(5, 1 << 20);
        if !procs_buf.is_empty() {
            let mut offset = 0usize;
            while offset + 8 <= procs_buf.len() {
                let next_offset = u32::from_le_bytes(
                    procs_buf[offset..offset + 4].try_into().unwrap_or([0; 4]),
                ) as usize;
                let thread_count = u32::from_le_bytes(
                    procs_buf[offset + 4..offset + 8].try_into().unwrap_or([0; 4]),
                ) as usize;
                s.process_count += 1;
                let threads_start = offset + PROC_HEADER_SIZE;
                if threads_start > procs_buf.len() {
                    break;
                }
                let entry_end = if next_offset != 0 {
                    if offset + next_offset > procs_buf.len() {
                        break;
                    }
                    offset + next_offset
                } else {
                    procs_buf.len()
                };
                let avail = entry_end.saturating_sub(threads_start);
                let readable = thread_count.min(avail / thread_size);
                for i in 0..readable {
                    let th = unsafe {
                        ptr::read_unaligned(
                            procs_buf
                                .as_ptr()
                                .add(threads_start + i * thread_size)
                                .cast::<VmThreadEntry>(),
                        )
                    };
                    s.ctx_switches += u64::from(th.context_switches);
                    match th.thread_state {
                        1 | 2 | 3 | 7 => s.procs_running += 1,
                        5 => match th.wait_reason {
                            1 | 2 | 8 | 9 | 23 => s.procs_blocked += 1,
                            _ => {}
                        },
                        _ => {}
                    }
                }
                if next_offset == 0 {
                    break;
                }
                offset += next_offset;
            }
        }
        s
    }

    pub fn read_disk_stats(index: i32) -> Option<DiskStats> {
        let mut path_w: Vec<u16> = format!("\\\\.\\PhysicalDrive{index}")
            .encode_utf16()
            .collect();
        path_w.push(0);
        let raw = unsafe {
            CreateFileW(
                path_w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null_mut(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if raw == INVALID_HANDLE_VALUE || raw == 0 {
            return None;
        }
        let mut perf = unsafe { std::mem::zeroed::<DiskPerformance>() };
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                raw,
                IOCTL_DISK_PERFORMANCE,
                ptr::null(),
                0,
                (&mut perf as *mut DiskPerformance).cast::<c_void>(),
                std::mem::size_of::<DiskPerformance>() as u32,
                &mut returned,
                ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(raw) };
        if ok == 0 {
            return None;
        }
        Some(DiskStats {
            index,
            reads: u64::from(perf.read_count),
            read_sectors: (perf.bytes_read.max(0) as u64) / 512,
            read_ms: (perf.read_time.max(0) as u64) / 10_000,
            writes: u64::from(perf.write_count),
            write_sectors: (perf.bytes_written.max(0) as u64) / 512,
            write_ms: (perf.write_time.max(0) as u64) / 10_000,
            queue_depth: u64::from(perf.queue_depth),
        })
    }

    pub fn resolve_volume_disk(volume_name: &str) -> Option<i32> {
        let mut vol = volume_name.to_owned();
        if vol.len() == 1 {
            vol.push(':');
        }
        if !vol.starts_with("\\\\") {
            vol = format!("\\\\.\\{vol}");
        }
        while vol.len() > 4 && (vol.ends_with('\\') || vol.ends_with('/')) {
            vol.pop();
        }
        let mut vol_w: Vec<u16> = vol.encode_utf16().collect();
        vol_w.push(0);
        let raw = unsafe {
            CreateFileW(
                vol_w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null_mut(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if raw == INVALID_HANDLE_VALUE || raw == 0 {
            return None;
        }
        let mut extents = unsafe { std::mem::zeroed::<VolumeDiskExtents>() };
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                raw,
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                ptr::null(),
                0,
                (&mut extents as *mut VolumeDiskExtents).cast::<c_void>(),
                std::mem::size_of::<VolumeDiskExtents>() as u32,
                &mut returned,
                ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(raw) };
        if ok == 0 || extents.number_of_disk_extents < 1 {
            return None;
        }
        Some(extents.extents[0].disk_number as i32)
    }

    pub fn logical_drive_count() -> i32 {
        (unsafe { GetLogicalDrives() }).count_ones() as i32
    }

    pub fn console_height() -> i64 {
        let mut rows: i64 = 24;
        let out = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        let mut info = ConsoleScreenBufferInfo::default();
        if out != 0
            && out != INVALID_HANDLE_VALUE
            && unsafe { GetConsoleScreenBufferInfo(out, &mut info) } != 0
        {
            let r = i64::from(info.window.bottom - info.window.top) + 1;
            if r > 0 {
                rows = r;
            }
        }
        let h = rows - 3;
        if h > 0 {
            h
        } else {
            22
        }
    }

    pub fn timestamp_now() -> String {
        let mut st = SystemTime::default();
        unsafe { GetLocalTime(&mut st) };
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            st.year, st.month, st.day, st.hour, st.minute, st.second
        )
    }
}

#[cfg(not(windows))]
mod sys {
    use super::{DiskStats, Duration, Sample};

    pub fn take_sample() -> Sample {
        Sample {
            phys_total_kib: 16 * 1024 * 1024,
            phys_used_kib: 4 * 1024 * 1024,
            mem_free_kib: 12 * 1024 * 1024,
            mem_active_kib: 4 * 1024 * 1024,
            swap_total_kib: 4 * 1024 * 1024,
            swap_used_kib: 0,
            swap_free_kib: 4 * 1024 * 1024,
            cpu_idle: 100_000_000,
            cpu_user: 10_000_000,
            cpu_sys: 5_000_000,
            process_count: 64,
            epoch: super::now_epoch(),
            uptime: Duration::from_secs(100),
            ..Sample::default()
        }
    }

    pub fn read_disk_stats(_index: i32) -> Option<DiskStats> {
        None
    }

    pub fn resolve_volume_disk(_volume_name: &str) -> Option<i32> {
        None
    }

    pub fn logical_drive_count() -> i32 {
        1
    }

    pub fn console_height() -> i64 {
        22
    }

    pub fn timestamp_now() -> String {
        "2026-01-01 00:00:00".to_owned()
    }
}

fn enumerate_disks() -> Vec<DiskStats> {
    let mut disks = Vec::new();
    let mut misses = 0;
    let mut i = 0;
    while i < 32 && misses < 4 {
        if let Some(stats) = sys::read_disk_stats(i) {
            disks.push(stats);
            misses = 0;
        } else {
            misses += 1;
        }
        i += 1;
    }
    disks
}

fn unit_convert(cfg: &Config, size_kib: u64) -> u64 {
    let converted = (size_kib as f64) / (cfg.data_unit as f64) * 1024.0;
    converted as u64
}

fn cpu_percents(s: &Sample) -> (u64, u64, u64, u64, u64, u64) {
    let div = s.cpu_user + s.cpu_sys + s.cpu_idle;
    if div == 0 {
        return (0, 0, 100, 0, 0, 0);
    }
    let half = div / 2;
    let us = (100 * s.cpu_user + half) / div;
    let sy = (100 * s.cpu_sys + half) / div;
    let id = (100 * s.cpu_idle + half) / div;
    (us, sy, id, 0, 0, 0)
}

fn print_report_header(io: &mut Io, cfg: &Config) -> std::io::Result<()> {
    let mut line1 = if cfg.wide {
        "--procs-- -----------------------memory---------------------- ---swap-- -----io---- -system-- ----------cpu----------".to_owned()
    } else {
        "procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------".to_owned()
    };
    if cfg.timestamp {
        line1.push_str(" -----timestamp-----");
    }
    writeln!(io.stdout, "{line1}")?;

    let c1 = if cfg.active { "inact" } else { "buff" };
    let c2 = if cfg.active { "active" } else { "cache" };
    let mut line2 = if cfg.wide {
        format!(
            "{:>4} {:>4} {:>12} {:>12} {:>12} {:>12} {:>4} {:>4} {:>5} {:>5} {:>4} {:>4} {:>3} {:>3} {:>3} {:>3} {:>3} {:>3}",
            "r", "b", "swpd", "free", c1, c2, "si", "so", "bi", "bo", "in", "cs", "us", "sy", "id", "wa", "st", "gu"
        )
    } else {
        format!(
            "{:>2} {:>2} {:>6} {:>6} {:>6} {:>6} {:>4} {:>4} {:>5} {:>5} {:>4} {:>4} {:>2} {:>2} {:>2} {:>2} {:>2} {:>2}",
            "r", "b", "swpd", "free", c1, c2, "si", "so", "bi", "bo", "in", "cs", "us", "sy", "id", "wa", "st", "gu"
        )
    };
    if cfg.timestamp {
        line2.push_str(&format!(" {:>19}", "UTC"));
    }
    writeln!(io.stdout, "{line2}")
}

#[allow(clippy::too_many_arguments)]
fn format_report_row(
    cfg: &Config,
    s: &Sample,
    r: u64,
    b: u64,
    si: u64,
    so: u64,
    bi: u64,
    bo: u64,
    intr: u64,
    cs: u64,
    cpu: (u64, u64, u64, u64, u64, u64),
) -> String {
    let swpd = unit_convert(cfg, s.mem_used_swap_kib);
    let free = unit_convert(cfg, s.mem_free_kib);
    let m1 = unit_convert(cfg, if cfg.active { s.mem_inactive_kib } else { s.mem_buffer_kib });
    let m2 = unit_convert(cfg, if cfg.active { s.mem_active_kib } else { s.mem_cache_kib });
    let (us, sy, id, wa, st, gu) = cpu;
    let mut row = if cfg.wide {
        format!(
            "{r:4} {b:4} {swpd:12} {free:12} {m1:12} {m2:12} {si:4} {so:4} {bi:5} {bo:5} {intr:4} {cs:4} {us:3} {sy:3} {id:3} {wa:3} {st:3} {gu:3}"
        )
    } else {
        format!(
            "{r:2} {b:2} {swpd:6} {free:6} {m1:6} {m2:6} {si:4} {so:4} {bi:5} {bo:5} {intr:4} {cs:4} {us:2} {sy:2} {id:2} {wa:2} {st:2} {gu:2}"
        )
    };
    if cfg.timestamp {
        row.push(' ');
        row.push_str(&sys::timestamp_now());
    }
    row
}

fn run_report(io: &mut Io, cfg: &Config) -> CmdResult {
    let more_headers = !cfg.one_header;
    let height = sys::console_height();
    let mut previous = sys::take_sample();

    print_report_header(io, cfg)?;
    if !cfg.no_first {
        let cpu = cpu_percents(&previous);
        let uptime = previous.uptime.as_secs().max(1);
        let div_ticks = ((previous.cpu_user + previous.cpu_sys + previous.cpu_idle) / 100_000).max(1);
        let row = format_report_row(
            cfg,
            &previous,
            previous.procs_running,
            previous.procs_blocked,
            unit_convert(cfg, previous.pswpin_pages * 4) / uptime,
            unit_convert(cfg, previous.pswpout_pages * 4) / uptime,
            previous.pgpgin_kib / uptime,
            previous.pgpgout_kib / uptime,
            previous.interrupts / uptime,
            previous.ctx_switches / div_ticks,
            cpu,
        );
        writeln!(io.stdout, "{row}")?;
    }

    let total_rows = if cfg.no_first {
        cfg.num_updates + 1
    } else {
        cfg.num_updates
    };
    let mut i = 1i64;
    while cfg.infinite || i < total_rows {
        thread::sleep(Duration::from_secs(cfg.delay));
        let current = sys::take_sample();
        if more_headers && height > 0 && (i % height) == 0 {
            print_report_header(io, cfg)?;
        }
        let delta = Sample {
            cpu_user: current.cpu_user.saturating_sub(previous.cpu_user),
            cpu_sys: current.cpu_sys.saturating_sub(previous.cpu_sys),
            cpu_idle: current.cpu_idle.saturating_sub(previous.cpu_idle),
            ..Sample::default()
        };
        let cpu = cpu_percents(&delta);
        let half = cfg.delay / 2;
        let rate = |d: u64| -> u64 {
            if cfg.delay > 0 {
                (d + half) / cfg.delay
            } else {
                d
            }
        };
        let row = format_report_row(
            cfg,
            &current,
            current.procs_running,
            current.procs_blocked,
            rate(unit_convert(
                cfg,
                current.pswpin_pages.saturating_sub(previous.pswpin_pages) * 4,
            )),
            rate(unit_convert(
                cfg,
                current.pswpout_pages.saturating_sub(previous.pswpout_pages) * 4,
            )),
            rate(current.pgpgin_kib.saturating_sub(previous.pgpgin_kib)),
            rate(current.pgpgout_kib.saturating_sub(previous.pgpgout_kib)),
            rate(current.interrupts.saturating_sub(previous.interrupts)),
            rate(current.ctx_switches.saturating_sub(previous.ctx_switches)),
            cpu,
        );
        writeln!(io.stdout, "{row}")?;
        previous = current;
        i += 1;
    }
    Ok(0)
}

fn now_epoch() -> Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}

/// sum_format(): the 28 `-s` lines for one sample, in print order.
fn stats_lines(cfg: &Config, s: &Sample) -> Vec<String> {
    let ticks = 100_000u64;
    let boot_time = s.epoch.saturating_sub(s.uptime).as_secs();
    let u = cfg.unit_char;
    let mem = |label: &str, kib: u64| format!("{:13} {u} {label}", unit_convert(cfg, kib));
    let ticks_line = |label: &str, value: u64| format!("{:13} {label}", value / ticks);
    vec![
        mem("total memory", s.phys_total_kib),
        mem("used memory", s.phys_used_kib),
        mem("active memory", s.mem_active_kib),
        mem("inactive memory", s.mem_inactive_kib),
        mem("free memory", s.mem_free_kib),
        mem("buffer memory", s.mem_buffer_kib),
        mem("swap cache", s.mem_cache_kib),
        mem("total swap", s.swap_total_kib),
        mem("used swap", s.swap_used_kib),
        mem("free swap", s.swap_free_kib),
        ticks_line("non-nice user cpu ticks", s.cpu_user),
        ticks_line("nice user cpu ticks", 0),
        ticks_line("system cpu ticks", s.cpu_sys),
        ticks_line("idle cpu ticks", s.cpu_idle),
        ticks_line("IO-wait cpu ticks", 0),
        ticks_line("IRQ cpu ticks", 0),
        ticks_line("softirq cpu ticks", 0),
        ticks_line("stolen cpu ticks", 0),
        ticks_line("non-nice guest cpu ticks", 0),
        ticks_line("nice guest cpu ticks", 0),
        format!("{:13} K paged in", s.pgpgin_kib),
        format!("{:13} K paged out", s.pgpgout_kib),
        format!("{:13} pages swapped in", s.pswpin_pages),
        format!("{:13} pages swapped out", s.pswpout_pages),
        format!("{:13} interrupts", s.interrupts),
        format!("{:13} CPU context switches", s.ctx_switches),
        format!("{:13} boot time", boot_time),
        format!("{:13} forks", s.process_count),
    ]
}

fn run_stats(io: &mut Io, cfg: &Config) -> CmdResult {
    let s = sys::take_sample();
    for line in stats_lines(cfg, &s) {
        writeln!(io.stdout, "{line}")?;
    }
    Ok(0)
}

fn print_disk_header(io: &mut Io, cfg: &Config) -> std::io::Result<()> {
    let mut line1 = if cfg.wide {
        "disk- -------------------reads------------------- -------------------writes------------------ ------IO-------".to_owned()
    } else {
        "disk- ------------reads------------ ------------writes----------- -----IO------".to_owned()
    };
    if cfg.timestamp {
        line1.push_str(" -----timestamp-----");
    }
    writeln!(io.stdout, "{line1}")?;

    let mut line2 = if cfg.wide {
        format!(
            "{:>5} {:>9} {:>9} {:>11} {:>11} {:>9} {:>9} {:>11} {:>11} {:>7} {:>7}",
            " ", "total", "merged", "sectors", "ms", "total", "merged", "sectors", "ms", "cur", "sec"
        )
    } else {
        format!(
            "{:>5} {:>6} {:>6} {:>7} {:>7} {:>6} {:>6} {:>7} {:>7} {:>6} {:>6}",
            " ", "total", "merged", "sectors", "ms", "total", "merged", "sectors", "ms", "cur", "sec"
        )
    };
    if cfg.timestamp {
        line2.push_str(&format!(" {:>19}", "UTC"));
    }
    writeln!(io.stdout, "{line2}")
}

/// diskformat(): `disks` is sampled once per update and `sleep` runs between
/// updates (the process versions in [`run_disk`], no-ops in the pins).
fn run_disk_with(
    io: &mut Io,
    cfg: &Config,
    height: i64,
    disks: &dyn Fn() -> Vec<DiskStats>,
    sleep: &dyn Fn(Duration),
) -> CmdResult {
    let more_headers = !cfg.one_header;
    print_disk_header(io, cfg)?;
    let mut i = 0i64;
    while cfg.infinite || i < cfg.num_updates {
        if i > 0 {
            sleep(Duration::from_secs(cfg.delay));
        }
        let disks = disks();
        for (j, d) in disks.iter().enumerate() {
            // `if (moreheaders && ((j % height) == 0)) diskheader();`: j is 0
            // at the head of every update. The header before the loop is the
            // j == 0 of the first update.
            let row = j as i64;
            if more_headers && height > 0 && row % height == 0 && (i > 0 || j > 0) {
                print_disk_header(io, cfg)?;
            }
            let name = format!("PhysicalDrive{}", d.index);
            let mut row = if cfg.wide {
                format!(
                    "{:<5} {:9} {:9} {:11} {:11} {:9} {:9} {:11} {:11} {:7} {:7}",
                    name,
                    d.reads,
                    0u64,
                    d.read_sectors,
                    d.read_ms,
                    d.writes,
                    0u64,
                    d.write_sectors,
                    d.write_ms,
                    d.queue_depth / 1000,
                    (d.read_ms + d.write_ms) / 1000
                )
            } else {
                format!(
                    "{:<5} {:6} {:6} {:7} {:7} {:6} {:6} {:7} {:7} {:6} {:6}",
                    name,
                    d.reads,
                    0u64,
                    d.read_sectors,
                    d.read_ms,
                    d.writes,
                    0u64,
                    d.write_sectors,
                    d.write_ms,
                    d.queue_depth / 1000,
                    (d.read_ms + d.write_ms) / 1000
                )
            };
            if cfg.timestamp {
                row.push(' ');
                row.push_str(&sys::timestamp_now());
            }
            writeln!(io.stdout, "{row}")?;
        }
        i += 1;
    }
    Ok(0)
}

fn run_disk(io: &mut Io, cfg: &Config) -> CmdResult {
    run_disk_with(
        io,
        cfg,
        sys::console_height(),
        &enumerate_disks,
        &thread::sleep,
    )
}

fn run_disk_sum(io: &mut Io) -> CmdResult {
    let disks = enumerate_disks();
    let mut reads = 0u64;
    let mut read_sectors = 0u64;
    let mut milli_reading = 0u64;
    let mut writes = 0u64;
    let mut written_sectors = 0u64;
    let mut milli_writing = 0u64;
    let mut inprogress = 0u64;
    let mut milli_spent = 0u64;
    let mut milli_weighted = 0u64;
    for d in &disks {
        reads += d.reads;
        read_sectors += d.read_sectors;
        milli_reading += d.read_ms;
        writes += d.writes;
        written_sectors += d.write_sectors;
        milli_writing += d.write_ms;
        inprogress += d.queue_depth / 1000;
        milli_spent += d.read_ms + d.write_ms;
        milli_weighted += d.read_ms + d.write_ms;
    }
    let partitions = sys::logical_drive_count();
    writeln!(io.stdout, "{:13} disks", disks.len())?;
    writeln!(io.stdout, "{:13} partitions", partitions)?;
    writeln!(io.stdout, "{:13} total reads", reads)?;
    writeln!(io.stdout, "{:13} merged reads", 0u64)?;
    writeln!(io.stdout, "{:13} read sectors", read_sectors)?;
    writeln!(io.stdout, "{:13} milli reading", milli_reading)?;
    writeln!(io.stdout, "{:13} writes", writes)?;
    writeln!(io.stdout, "{:13} merged writes", 0u64)?;
    writeln!(io.stdout, "{:13} written sectors", written_sectors)?;
    writeln!(io.stdout, "{:13} milli writing", milli_writing)?;
    writeln!(io.stdout, "{:13} inprogress IO", inprogress)?;
    writeln!(io.stdout, "{:13} milli spent IO", milli_spent)?;
    writeln!(io.stdout, "{:13} milli weighted IO", milli_weighted)?;
    Ok(0)
}

fn resolve_partition_disk(partition: &str) -> Option<i32> {
    let lower = partition.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("physicaldrive") {
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
            return rest.parse::<i32>().ok();
        }
    }
    sys::resolve_volume_disk(partition)
}

fn run_partition(io: &mut Io, cfg: &Config) -> CmdResult {
    let Some(disk) = resolve_partition_disk(&cfg.partition) else {
        writeln!(io.stderr, "vmstat: Disk/Partition {} not found", cfg.partition)?;
        return Ok(1);
    };
    writeln!(
        io.stdout,
        "{:<10} {:>10}  {:>16}  {:>10}  {:>16}",
        cfg.partition, "reads", "read sectors", "writes", "requested writes"
    )?;
    let mut i = 0i64;
    while cfg.infinite || i < cfg.num_updates {
        if i > 0 {
            thread::sleep(Duration::from_secs(cfg.delay));
        }
        let Some(stats) = sys::read_disk_stats(disk) else {
            writeln!(io.stderr, "vmstat: Disk/Partition {} not found", cfg.partition)?;
            return Ok(1);
        };
        writeln!(
            io.stdout,
            "{:21}  {:16}  {:10}  {:16}",
            stats.reads, stats.read_sectors, stats.writes, stats.write_sectors
        )?;
        i += 1;
    }
    Ok(0)
}

/// slabformat(): procps_slabinfo_new() has nothing to read on Windows, the
/// state of a kernel built without /proc/slabinfo. There the oracle stops
/// with xerr(EXIT_FAILURE, "Unable to create slabinfo structure") carrying
/// the ENOENT of the open, and prints nothing.
fn run_slabs(io: &mut Io, ctx: &Ctx) -> CmdResult {
    let msg = i18n::text(
        ctx,
        "command.vmstat.error.slabinfo",
        "Unable to create slabinfo structure",
    );
    writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.vmstat.error.slabinfo_unavailable",
            "vmstat: {message}: No such file or directory",
            message = msg
        )
    )?;
    Ok(1)
}

/// usage(): the usage block goes to stdout with status 0 (`-h`) or to
/// stderr with status 1 (conflicting modes, a surplus operand).
fn usage(ctx: &Ctx, io: &mut Io, error: bool) -> CmdResult {
    let text = i18n::text(ctx, "command.vmstat.usage", VMSTAT_HELP);
    if error {
        write!(io.stderr, "{text}")?;
        Ok(1)
    } else {
        write!(io.stdout, "{text}")?;
        Ok(0)
    }
}

fn fail_usage(io: &mut Io, msg: &str) -> CmdResult {
    writeln!(io.stderr, "{msg}")?;
    writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
    Ok(1)
}

fn apply_unit(cfg: &mut Config, text: &str) -> Result<(), &'static str> {
    let c = text.chars().next().unwrap_or('\0');
    match c {
        'b' | 'B' => cfg.data_unit = 1,
        'k' => cfg.data_unit = 1000,
        'K' => cfg.data_unit = 1024,
        'm' => cfg.data_unit = 1000 * 1000,
        'M' => cfg.data_unit = 1024 * 1024,
        _ => return Err("vmstat: -S requires k, K, m or M (default is KiB)"),
    }
    cfg.unit_char = c;
    Ok(())
}

// procps exits as soon as getopt returns 'f', even inside a short option group.
fn run_forks(io: &mut Io) -> CmdResult {
    let s = sys::take_sample();
    writeln!(io.stdout, "{:13} forks", s.process_count)?;
    Ok(0)
}

pub fn vmstat_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut cfg = Config::default();
    let mut positionals: Vec<String> = Vec::new();
    let mut no_more_opts = false;
    let mut i = 0usize;

    while i < args.len() {
        let s = args[i].to_string_lossy();
        if no_more_opts {
            positionals.push(s.into_owned());
            i += 1;
            continue;
        }
        if s == "--" {
            no_more_opts = true;
            i += 1;
            continue;
        }
        if s == "-h" || s == "--help" {
            return usage(ctx, io, false);
        }
        if s == "-V" || s == "--version" {
            writeln!(io.stdout, "vmstat from procps-ng {PROCPS_VERSION}")?;
            return Ok(0);
        }
        if let Some(rest) = s.strip_prefix("--") {
            if let Some(val) = rest.strip_prefix("partition=") {
                cfg.mode |= STAT_PARTITION;
                cfg.partition = val.strip_prefix("/dev/").unwrap_or(val).to_owned();
                i += 1;
                continue;
            }
            if let Some(val) = rest.strip_prefix("unit=") {
                if let Err(msg) = apply_unit(&mut cfg, val) {
                    return fail_usage(io, msg);
                }
                i += 1;
                continue;
            }
            match rest {
                "active" => cfg.active = true,
                "wide" => cfg.wide = true,
                "one-header" => cfg.one_header = true,
                "timestamp" => cfg.timestamp = true,
                "no-first" => cfg.no_first = true,
                "forks" => return run_forks(io),
                "stats" => cfg.mode |= STAT_SUM,

                "disk" => cfg.mode |= STAT_DISK,

                "disk-sum" => cfg.mode |= STAT_DISKSUM,

                "slabs" => cfg.mode |= STAT_SLAB,

                "partition" | "unit" => {
                    i += 1;
                    if i >= args.len() {
                        let _ = usage_error(
                            ctx,
                            io,
                            "vmstat",
                            &argopt::option_requires_argument(ctx, &s),
                        );
                        return Ok(1);
                    }
                    let val = args[i].to_string_lossy();
                    if rest == "partition" {
                        cfg.mode |= STAT_PARTITION;
                        cfg.partition = val.strip_prefix("/dev/").unwrap_or(&val).to_owned();
                    } else if let Err(msg) = apply_unit(&mut cfg, &val) {
                        return fail_usage(io, msg);
                    }
                }
                _ => {
                    let _ = usage_error(ctx, io, "vmstat", &argopt::unrecognized_option(ctx, &s));
                    return Ok(1);
                }
            }
            i += 1;
            continue;
        }
        if s.starts_with('-') && s.len() > 1 {
            let chars: Vec<char> = s[1..].chars().collect();
            let mut ci = 0usize;
            let mut consumed_next = false;
            while ci < chars.len() {
                match chars[ci] {
                    'a' => cfg.active = true,
                    'w' => cfg.wide = true,
                    'n' => cfg.one_header = true,
                    't' => cfg.timestamp = true,
                    'y' => cfg.no_first = true,
                    'f' => return run_forks(io),
                    'h' => return usage(ctx, io, false),
                    'V' => {
                        writeln!(io.stdout, "vmstat from procps-ng {PROCPS_VERSION}")?;
                        return Ok(0);
                    }
                    's' => cfg.mode |= STAT_SUM,

                    'd' => cfg.mode |= STAT_DISK,

                    'D' => cfg.mode |= STAT_DISKSUM,

                    'm' => cfg.mode |= STAT_SLAB,

                    'p' | 'S' => {
                        let opt = chars[ci];
                        let val = if ci + 1 < chars.len() {
                            let rest: String = chars[ci + 1..].iter().collect();
                            ci = chars.len();
                            rest
                        } else if i + 1 < args.len() {
                            consumed_next = true;
                            args[i + 1].to_string_lossy().into_owned()
                        } else {
                            let _ = usage_error(
                                ctx,
                                io,
                                "vmstat",
                                &argopt::short_option_requires_argument(ctx, &opt.to_string()),
                            );
                            return Ok(1);
                        };
                        if opt == 'p' {
                            cfg.mode |= STAT_PARTITION;
                            cfg.partition = val.strip_prefix("/dev/").unwrap_or(&val).to_owned();
                        } else if let Err(msg) = apply_unit(&mut cfg, &val) {
                            return fail_usage(io, msg);
                        }
                        break;
                    }
                    c => {
                        let _ = usage_error(
                            ctx,
                            io,
                            "vmstat",
                            &argopt::invalid_option(ctx, &c.to_string()),
                        );
                        return Ok(1);
                    }
                }
                ci += 1;
            }
            i += if consumed_next { 2 } else { 1 };
            continue;
        }
        positionals.push(s.into_owned());
        i += 1;
    }

    if !positionals.is_empty() {
        let Ok(delay) = positionals[0].trim().parse::<i64>() else {
            return fail_usage(
                io,
                &format!("vmstat: failed to parse argument: '{}'", positionals[0]),
            );
        };
        if delay < 1 {
            return fail_usage(io, "vmstat: delay must be positive integer");
        }
        if (delay as u64) > u32::MAX as u64 {
            return fail_usage(io, "vmstat: too large delay value");
        }
        cfg.has_delay = true;
        cfg.delay = delay as u64;
        cfg.infinite = true;
        cfg.num_updates = 1;
    }
    if positionals.len() >= 2 {
        let Ok(count) = positionals[1].trim().parse::<i64>() else {
            return fail_usage(
                io,
                &format!("vmstat: failed to parse argument: '{}'", positionals[1]),
            );
        };
        cfg.num_updates = count;
        cfg.infinite = false;
    }
    if positionals.len() > 2 {
        return usage(ctx, io, true);
    }

    // The default arm of main()'s switch: more than one mode bit is set.
    match cfg.mode {
        STAT_VMSTAT => run_report(io, &cfg),
        STAT_SUM => run_stats(io, &cfg),
        STAT_DISK => run_disk(io, &cfg),
        STAT_PARTITION => run_partition(io, &cfg),
        STAT_SLAB => run_slabs(io, ctx),
        STAT_DISKSUM => run_disk_sum(io),
        _ => usage(ctx, io, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_vmstat(args: &[&str]) -> (u32, String, String) {
        let sc = ScratchCtx::new("vmstat");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = vmstat_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn default_report_has_headers_and_row() {
        let (rc, out, err) = run_vmstat(&[]);
        assert_eq!(rc, 0, "err={err}");
        assert!(out.contains("procs -----------memory----------"), "{out}");
        assert!(out.contains("swpd"), "{out}");
        assert_eq!(out.lines().count(), 3, "{out}");
    }

    #[test]
    fn wide_active_and_timestamp_headers() {
        let (rc, out, err) = run_vmstat(&["-w", "-a", "-t"]);
        assert_eq!(rc, 0, "err={err}");
        assert!(out.contains("--procs--"), "{out}");
        assert!(out.contains("inact"), "{out}");
        assert!(out.contains("active"), "{out}");
        assert!(out.contains("-----timestamp-----"), "{out}");
    }

    #[test]
    fn stats_and_forks_modes() {
        let (rc, out, _) = run_vmstat(&["-s"]);
        assert_eq!(rc, 0);
        assert!(out.contains("total memory"));
        assert!(out.contains("CPU context switches"));
        assert!(out.contains("forks"));

        let (rc, out, _) = run_vmstat(&["-f"]);
        assert_eq!(rc, 0);
        assert!(out.contains("forks"));
        assert!(!out.contains("procs ---"));
    }

    #[test]
    fn disk_modes_and_validation_errors() {
        let (rc, out, _) = run_vmstat(&["-d"]);
        assert_eq!(rc, 0);
        assert!(out.contains("disk- "));

        let (rc, out, _) = run_vmstat(&["-D"]);
        assert_eq!(rc, 0);
        assert!(out.contains("disks"));
        assert!(out.contains("total reads"));

        let (rc, _, err) = run_vmstat(&["-S", "z"]);
        assert_eq!(rc, 1);
        assert!(err.contains("-S requires k, K, m or M"), "{err}");

        let (rc, _, err) = run_vmstat(&["0"]);
        assert_eq!(rc, 1);
        assert!(err.contains("delay must be positive integer"), "{err}");

        let (rc, _, err) = run_vmstat(&["-p", "NoSuchVolume12345"]);
        assert_eq!(rc, 1);
        assert!(err.contains("not found"), "{err}");
    }

    // ---- #1962 pins -------------------------------------------------------
    // Expected values are the oracle's bytes: procps-ng 4.0.4 (`procps
    // 2:4.0.4-4ubuntu3.3`) on WSL Ubuntu, captured 2026-12-16 with the
    // command named in each pin. Where the oracle reads live counters the
    // expectation is the src/vmstat.c formula evaluated on a fixed sample.

    /// `vmstat --help` on the oracle: 723 bytes on stdout, first line blank.
    const ORACLE_USAGE: &str = "\n\
Usage:
 vmstat [options] [delay [count]]

Options:
 -a, --active           active/inactive memory
 -f, --forks            number of forks since boot
 -m, --slabs            slabinfo
 -n, --one-header       do not redisplay header
 -s, --stats            event counter statistics
 -d, --disk             disk statistics
 -D, --disk-sum         summarize disk statistics
 -p, --partition <dev>  partition specific statistics
 -S, --unit <char>      define display unit
 -w, --wide             wide output
 -t, --timestamp        show timestamp
 -y, --no-first         skips first line of output

 -h, --help     display this help and exit
 -V, --version  output version information and exit

For more details see vmstat(8).\n";

    #[test]
    fn help_is_the_oracle_usage_block() {
        // Oracle: `vmstat --help` == `vmstat -h`, 723 bytes on stdout,
        // starting with a blank line (USAGE_HEADER is "\nUsage:\n").
        assert_eq!(ORACLE_USAGE.len(), 723);
        for args in [&["--help"][..], &["-h"][..]] {
            let (rc, out, err) = run_vmstat(args);
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(out, ORACLE_USAGE, "{args:?}");
            assert_eq!(err, "", "{args:?}");
        }
    }

    #[test]
    fn version_is_the_procps_banner() {
        // Oracle: `vmstat -V` prints exactly one line, status 0.
        for args in [&["--version"][..], &["-V"][..]] {
            let (rc, out, err) = run_vmstat(args);
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(out, "vmstat from procps-ng 4.0.4\n", "{args:?}");
            assert_eq!(err, "", "{args:?}");
        }
    }

    #[test]
    fn conflicting_modes_and_extra_operand_go_to_usage_on_stderr() {
        // Oracle: `vmstat -s -d`, `-d -D`, `-m -p sda` and `vmstat 1 2 3`
        // print the usage block on stderr (the same 723 bytes as --help),
        // nothing on stdout, and exit 1.
        for args in [
            &["-s", "-d"][..],
            &["-d", "-D"][..],
            &["-m", "-p", "sda"][..],
            &["1", "2", "3"][..],
        ] {
            let (rc, out, err) = run_vmstat(args);
            assert_eq!(rc, 1, "{args:?}");
            assert_eq!(out, "", "{args:?}");
            assert_eq!(err, ORACLE_USAGE, "{args:?}");
        }
    }

    #[test]
    fn repeating_one_mode_is_not_a_conflict() {
        // Oracle: the mode bits are OR-ed, so `vmstat -s -s` is `vmstat -s`
        // (status 0, the 28-line event-counter report).
        let (rc, out, err) = run_vmstat(&["-s", "-s"]);
        assert_eq!(rc, 0, "err={err}");
        assert!(out.contains("total memory"), "{out}");
        assert_eq!(out.lines().count(), 28, "{out}");
    }

    #[test]
    fn boot_time_is_now_minus_uptime() {
        let cfg = Config::default();
        for (epoch_ms, uptime_ms, expected) in [
            (1_000_000_000, 100_000, 999_900),
            // Both samples have the same boot time, 999900.750 seconds.
            (1_000_000_900, 100_150, 999_900),
            (1_000_001_100, 100_350, 999_900),
            (1_000_000_000, 0, 1_000_000),
            (1_000_000_000, 1, 999_999),
            (1, 2, 0),
        ] {
            let s = Sample {
                epoch: Duration::from_millis(epoch_ms),
                uptime: Duration::from_millis(uptime_ms),
                ..Sample::default()
            };
            let lines = stats_lines(&cfg, &s);
            assert_eq!(lines.len(), 28);
            assert_eq!(
                lines[26],
                format!("{expected:13} boot time"),
                "epoch_ms={epoch_ms} uptime_ms={uptime_ms}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn sampled_uptime_preserves_tick_milliseconds() {
        let before = Duration::from_millis(sys::tick_ms());
        let s = sys::take_sample();
        let after = Duration::from_millis(sys::tick_ms());
        assert!((before..=after).contains(&s.uptime));
    }

    #[test]
    fn slabs_without_a_slab_source_fail_like_upstream() {
        // Oracle: on a kernel with no slabinfo the oracle exits 1 with
        // `vmstat: Unable to create slabinfo structure: No such file or
        // directory` and prints nothing. Windows has no slab source either.
        let (rc, out, err) = run_vmstat(&["-m"]);
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "vmstat: Unable to create slabinfo structure: No such file or directory\n"
        );
    }

    /// The `-m` failure line is reached through its catalog key, with the
    /// translated fragment as its binding.
    #[test]
    fn catalog_entries_reach_the_slab_failure() {
        use winux_core::host::MapHost;
        use winux_core::{Ctx, MapEnv};

        let sc = ScratchCtx::new("vmstat-i18n");
        let mut host = MapHost::default();
        host.messages.insert(
            "command.vmstat.error.slabinfo".to_string(),
            "SLAB-ZH".to_string(),
        );
        host.messages.insert(
            "command.vmstat.error.slabinfo_unavailable".to_string(),
            "[vmstat: {message}: ERRNO]".to_string(),
        );
        let env = MapEnv::new();
        let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);
        let owned: Vec<OsString> = ["-m"].iter().map(Into::into).collect();
        let mut io = MemIo::new("");
        let rc = vmstat_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "[vmstat: SLAB-ZH: ERRNO]\n");
    }

    fn fake_disks(n: i32) -> Vec<DiskStats> {
        (0..n)
            .map(|index| DiskStats {
                index,
                reads: u64::try_from(index).unwrap_or(0) + 1,
                read_sectors: 8,
                read_ms: 3,
                writes: 2,
                write_sectors: 8,
                write_ms: 4,
                queue_depth: 0,
            })
            .collect()
    }

    /// diskformat() over `n` fake disks and a `height`-row window, with the
    /// sleeps between updates removed.
    fn disk_run(cfg: &Config, height: i64, n: i32) -> (u32, String) {
        let mut io = MemIo::new("");
        let rc = run_disk_with(&mut io.split(), cfg, height, &|| fake_disks(n), &|_| {}).unwrap();
        (rc, io.out())
    }

    const DISK_TOP: &str =
        "disk- ------------reads------------ ------------writes----------- -----IO------";

    #[test]
    fn disk_header_reprints_at_the_head_of_every_update() {
        // src/vmstat.c diskformat(): `if (moreheaders && ((j % height) == 0))
        // diskheader();` - j is 0 at the head of every update, so two
        // updates of two disks carry two headers (the oracle's
        // `vmstat -d 1 2` prints the "disk-" block once per update). -n
        // keeps the single header printed before the loop.
        let two = Config {
            num_updates: 2,
            delay: 1,
            ..Config::default()
        };
        let (rc, out) = disk_run(&two, 21, 2);
        assert_eq!(rc, 0);
        assert_eq!(out.matches(DISK_TOP).count(), 2, "{out}");
        assert_eq!(out.matches("PhysicalDrive1 ").count(), 2, "{out}");
        // Two header lines and two rows, twice.
        assert_eq!(out.lines().count(), 8, "{out}");

        let one = Config {
            one_header: true,
            num_updates: 2,
            delay: 1,
            ..Config::default()
        };
        let (rc, out) = disk_run(&one, 21, 2);
        assert_eq!(rc, 0);
        assert_eq!(out.matches(DISK_TOP).count(), 1, "{out}");
        assert_eq!(out.matches("PhysicalDrive1 ").count(), 2, "{out}");
        // One header, then two rows per update.
        assert_eq!(out.lines().count(), 6, "{out}");
    }

    #[test]
    fn disk_header_reprints_every_height_rows() {
        // The same line of diskformat(): within one update of 45 disks and
        // a 21-row window the header precedes rows 21 and 42 as well.
        let (rc, out) = disk_run(&Config::default(), 21, 45);
        assert_eq!(rc, 0);
        assert_eq!(out.matches(DISK_TOP).count(), 3, "{out}");
        assert_eq!(out.matches("PhysicalDrive").count(), 45, "{out}");
        assert_eq!(out.lines().count(), 6 + 45, "{out}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[2 + 21], DISK_TOP, "{out}");
        assert_eq!(lines[2 + 21 + 2 + 21], DISK_TOP, "{out}");
    }

    #[test]
    fn first_terminal_option_wins() {
        for args in [&["-f", "-h"][..], &["-fV"], &["--forks", "--help"]] {
            let (rc, out, err) = run_vmstat(args);
            assert_eq!(rc, 0);
            assert!(err.is_empty());
            assert!(out.ends_with(" forks\n") && out.lines().count() == 1, "{out:?}");
        }
        assert_eq!(run_vmstat(&["-hf"]), run_vmstat(&["-h"]));
        assert_eq!(run_vmstat(&["-Vf"]), run_vmstat(&["-V"]));
    }

    #[test]
    fn forks_is_one_line() {
        // Oracle: `vmstat -f` is "%13lu forks\n": one line, one trailing
        // newline, no blank line after it.
        let (rc, out, err) = run_vmstat(&["-f"]);
        assert_eq!(rc, 0, "err={err}");
        let digits: String = out.chars().filter(|c| c.is_ascii_digit()).collect();
        let count: u64 = digits.parse().unwrap_or(0);
        assert!(count > 0, "{out:?}");
        assert_eq!(out, format!("{count:13} forks\n"));
    }
}
