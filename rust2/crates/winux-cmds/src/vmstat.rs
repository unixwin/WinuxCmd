//! `vmstat` — report virtual memory statistics (procps 4.0.4 formats, #1488).
//!
//! `std`-only + Win32 FFI on Windows, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::io::Write;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('a'), long: "active", takes_value: false },
    OptSpec { short: Some('d'), long: "disk", takes_value: false },
    OptSpec { short: Some('D'), long: "disk-sum", takes_value: false },
    OptSpec { short: Some('f'), long: "forks", takes_value: false },
    OptSpec { short: Some('m'), long: "slabs", takes_value: false },
    OptSpec { short: Some('n'), long: "one-header", takes_value: false },
    OptSpec { short: Some('p'), long: "partition", takes_value: true },
    OptSpec { short: Some('s'), long: "stats", takes_value: false },
    OptSpec { short: Some('S'), long: "unit", takes_value: true },
    OptSpec { short: Some('t'), long: "timestamp", takes_value: false },
    OptSpec { short: Some('w'), long: "wide", takes_value: false },
    OptSpec { short: Some('y'), long: "no-first", takes_value: false },
    OptSpec { short: Some('V'), long: "version", takes_value: false },
];

const VMSTAT_HELP: &str = "\
Usage: vmstat [OPTION]... [delay [count]]

Report virtual memory statistics.

  -a, --active          show active and inactive memory
  -d, --disk            display disk statistics
  -D, --disk-sum        display disk summary
  -f, --forks           display the number of forks since boot
  -m, --slabs           display slabinfo
  -n, --one-header      do not redisplay the header
  -p, --partition=DEV   display partition statistics
  -s, --stats           display event counter statistics
  -S, --unit=UNIT       define display unit (b, k, K, m or M)
  -t, --timestamp       show timestamp
  -w, --wide            use wide output
  -y, --no-first        skips first line of output
  -V, --version         output version information and exit
      --help            display this help and exit
";

#[derive(Copy, Clone, PartialEq, Eq)]
enum Mode {
    Report,
    Stats,
    Disk,
    DiskSum,
    Partition,
    Slabs,
}

struct Config {
    mode: Mode,
    active: bool,
    wide: bool,
    one_header: bool,
    timestamp: bool,
    no_first: bool,
    partition: String,
    data_unit: u64,
    unit_char: char,
    delay: u64,
    infinite: bool,
    num_updates: i64,
}

#[derive(Clone, Default)]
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
    uptime_seconds: u64,
}

#[derive(Clone, Default)]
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
mod win32 {
    use super::*;
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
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
    struct VmThreadEntry {
        kernel_time: i64,
        user_time: i64,
        create_time: i64,
        wait_time: u32,
        reserved0: u32,
        start_address: *const c_void,
        unique_process: *const c_void,
        unique_thread: *const c_void,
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
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    struct ConsoleScreenBufferInfo {
        dw_size: Coord,
        dw_cursor_position: Coord,
        w_attributes: u16,
        sr_window: SmallRect,
        dw_maximum_window_size: Coord,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
        fn GlobalMemoryStatusEx(lpBuffer: *mut MemoryStatusEx) -> i32;
        fn GetSystemTimes(
            lpIdleTime: *mut FileTime,
            lpKernelTime: *mut FileTime,
            lpUserTime: *mut FileTime,
        ) -> i32;
        fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
        fn GetProcAddress(hModule: isize, lpProcName: *const u8) -> *const c_void;
        fn GetStdHandle(nStdHandle: u32) -> isize;
        fn GetConsoleScreenBufferInfo(
            hConsoleOutput: isize,
            lpConsoleScreenBufferInfo: *mut ConsoleScreenBufferInfo,
        ) -> i32;
        fn GetLogicalDrives() -> u32;
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *const c_void,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: isize,
        ) -> isize;
        fn DeviceIoControl(
            hDevice: isize,
            dwIoControlCode: u32,
            lpInBuffer: *const c_void,
            nInBufferSize: u32,
            lpOutBuffer: *mut c_void,
            nOutBufferSize: u32,
            lpBytesReturned: *mut u32,
            lpOverlapped: *const c_void,
        ) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
    }

    type NtQuerySystemInformationFn =
        unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn nt_query(info_class: u32, initial_size: usize) -> Vec<u8> {
        let wname = to_wide("ntdll.dll");
        let ntdll = unsafe { GetModuleHandleW(wname.as_ptr()) };
        if ntdll == 0 {
            return Vec::new();
        }
        let proc_ptr = unsafe {
            GetProcAddress(ntdll, b"NtQuerySystemInformation\0".as_ptr())
        };
        if proc_ptr.is_null() {
            return Vec::new();
        }
        let func: NtQuerySystemInformationFn = unsafe { std::mem::transmute(proc_ptr) };
        let mut buf = vec![0u8; initial_size];
        let mut needed = 0u32;
        let mut status = unsafe {
            func(
                info_class,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut needed,
            )
        };
        let mut attempt = 0;
        while status == 0xC0000004u32 as i32 && attempt < 6 {
            let next_len = if needed > 0 {
                needed as usize
            } else {
                buf.len() * 2
            };
            buf.resize(next_len, 0);
            status = unsafe {
                func(
                    info_class,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut needed,
                )
            };
            attempt += 1;
        }
        if status != 0 {
            Vec::new()
        } else {
            buf
        }
    }

    fn filetime_ticks(ft: &FileTime) -> u64 {
        ((ft.high as u64) << 32) | (ft.low as u64)
    }

    pub fn take_sample() -> Sample {
        let mut sample = Sample {
            uptime_seconds: unsafe { GetTickCount64() / 1000 } + 1,
            ..Default::default()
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
            sample.phys_total_kib = mem.ull_total_phys / 1024;
            sample.phys_used_kib = (mem.ull_total_phys - mem.ull_avail_phys) / 1024;
            sample.mem_free_kib = mem.ull_avail_phys / 1024;
            sample.swap_total_kib = mem.ull_total_page_file / 1024;
            sample.swap_free_kib = mem.ull_avail_page_file / 1024;
            sample.swap_used_kib = sample.swap_total_kib.saturating_sub(sample.swap_free_kib);
            sample.mem_used_swap_kib = sample.swap_used_kib;
            sample.mem_active_kib = sample.phys_used_kib;
        }

        let cache_buf = nt_query(21, std::mem::size_of::<FileCacheInfo>());
        if cache_buf.len() >= std::mem::size_of::<FileCacheInfo>() {
            let info = unsafe { &*(cache_buf.as_ptr() as *const FileCacheInfo) };
            sample.mem_cache_kib = (info.current_size / 1024) as u64;
        }

        let perf_buf = nt_query(2, 4096);
        if perf_buf.len() >= std::mem::size_of::<PerformanceHead>() {
            let perf = unsafe { &*(perf_buf.as_ptr() as *const PerformanceHead) };
            sample.pgpgin_kib = (perf.io_read_transfer_count as u64) / 1024;
            sample.pgpgout_kib = (perf.io_write_transfer_count as u64) / 1024;
        }

        let cpu_buf = nt_query(1, std::mem::size_of::<ProcessorPerformanceInfo>() * 64);
        let entry_sz = std::mem::size_of::<ProcessorPerformanceInfo>();
        for chunk in cpu_buf.chunks_exact(entry_sz) {
            let info = unsafe { &*(chunk.as_ptr() as *const ProcessorPerformanceInfo) };
            sample.interrupts += info.interrupt_count as u64;
        }

        let mut idle = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0 {
            sample.cpu_idle = filetime_ticks(&idle);
            sample.cpu_user = filetime_ticks(&user);
            let ktot = filetime_ticks(&kernel);
            sample.cpu_sys = ktot.saturating_sub(sample.cpu_idle);
        }

        let procs_buf = nt_query(5, 1 << 20);
        if !procs_buf.is_empty() {
            let mut offset = 0usize;
            while offset + 8 <= procs_buf.len() {
                let next_offset = u32::from_ne_bytes(
                    procs_buf[offset..offset + 4].try_into().unwrap(),
                ) as usize;
                let thread_count = u32::from_ne_bytes(
                    procs_buf[offset + 4..offset + 8].try_into().unwrap(),
                ) as usize;
                sample.process_count += 1;
                let threads_off = offset + 256;
                if threads_off > procs_buf.len() {
                    break;
                }
                let entry_end = if next_offset != 0 && offset + next_offset <= procs_buf.len() {
                    offset + next_offset
                } else {
                    procs_buf.len()
                };
                let avail = entry_end - threads_off;
                let t_sz = std::mem::size_of::<VmThreadEntry>();
                let readable = thread_count.min(avail / t_sz);
                for i in 0..readable {
                    let t_ptr = unsafe {
                        procs_buf.as_ptr().add(threads_off + i * t_sz) as *const VmThreadEntry
                    };
                    let th = unsafe { &*t_ptr };
                    sample.ctx_switches += th.context_switches as u64;
                    match th.thread_state {
                        1 | 2 | 3 | 7 => sample.procs_running += 1,
                        5 => {
                            if matches!(th.wait_reason, 1 | 2 | 8 | 9 | 23) {
                                sample.procs_blocked += 1;
                            }
                        }
                        _ => {}
                    }
                }
                if next_offset == 0 {
                    break;
                }
                offset += next_offset;
            }
        }
        sample
    }

    pub fn console_height() -> i64 {
        let mut rows = 24i64;
        let out = unsafe { GetStdHandle((-11i32) as u32) };
        if out != 0 && out != -1 {
            let mut info = unsafe { std::mem::zeroed::<ConsoleScreenBufferInfo>() };
            if unsafe { GetConsoleScreenBufferInfo(out, &mut info) } != 0 {
                let r = (info.sr_window.bottom - info.sr_window.top + 1) as i64;
                if r > 0 {
                    rows = r;
                }
            }
        }
        let h = rows - 3;
        if h > 0 { h } else { 22 }
    }

    pub fn read_disk_stats(index: i32) -> Option<DiskStats> {
        let wpath = to_wide(&format!(r"\\.\PhysicalDrive{index}"));
        let h = unsafe {
            CreateFileW(
                wpath.as_ptr(),
                0x80000000, // GENERIC_READ
                3,          // FILE_SHARE_READ | FILE_SHARE_WRITE
                std::ptr::null(),
                3, // OPEN_EXISTING
                0,
                0,
            )
        };
        if h == -1 {
            return None;
        }
        let mut perf = unsafe { std::mem::zeroed::<DiskPerformance>() };
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                h,
                0x00070020, // IOCTL_DISK_PERFORMANCE
                std::ptr::null(),
                0,
                &mut perf as *mut DiskPerformance as *mut c_void,
                std::mem::size_of::<DiskPerformance>() as u32,
                &mut returned,
                std::ptr::null(),
            )
        };
        unsafe { CloseHandle(h) };
        if ok == 0 {
            return None;
        }
        Some(DiskStats {
            index,
            reads: perf.read_count as u64,
            read_sectors: (perf.bytes_read as u64) / 512,
            read_ms: (perf.read_time as u64) / 10000,
            writes: perf.write_count as u64,
            write_sectors: (perf.bytes_written as u64) / 512,
            write_ms: (perf.write_time as u64) / 10000,
            queue_depth: perf.queue_depth as u64,
        })
    }

    pub fn logical_drive_count() -> i32 {
        let mut mask = unsafe { GetLogicalDrives() };
        let mut count = 0;
        while mask != 0 {
            count += (mask & 1) as i32;
            mask >>= 1;
        }
        count
    }

    pub fn resolve_volume_disk(volume: &str) -> Option<i32> {
        let mut vol = volume.to_string();
        if vol.len() == 1 {
            vol.push(':');
        }
        if !vol.starts_with(r"\\") {
            vol = format!(r"\\.\{vol}");
        }
        while (vol.ends_with('\\') || vol.ends_with('/')) && vol.len() > 4 {
            vol.pop();
        }
        let wvol = to_wide(&vol);
        let h = unsafe {
            CreateFileW(
                wvol.as_ptr(),
                0x80000000,
                3,
                std::ptr::null(),
                3,
                0,
                0,
            )
        };
        if h == -1 {
            return None;
        }
        let mut buf = vec![0u32; 64];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                h,
                0x00560000, // IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS
                std::ptr::null(),
                0,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * 4) as u32,
                &mut returned,
                std::ptr::null(),
            )
        };
        unsafe { CloseHandle(h) };
        if ok == 0 || buf[0] < 1 {
            return None;
        }
        Some(buf[2] as i32)
    }
}

#[cfg(not(windows))]
mod win32 {
    use super::*;

    pub fn take_sample() -> Sample {
        Sample {
            uptime_seconds: 1,
            cpu_idle: 100,
            ..Default::default()
        }
    }

    pub fn console_height() -> i64 {
        22
    }

    pub fn read_disk_stats(_index: i32) -> Option<DiskStats> {
        None
    }

    pub fn logical_drive_count() -> i32 {
        0
    }

    pub fn resolve_volume_disk(_volume: &str) -> Option<i32> {
        None
    }
}

fn unit_convert(cfg: &Config, size_kib: u64) -> u64 {
    ((size_kib as f64) / (cfg.data_unit as f64) * 1024.0) as u64
}

fn timestamp_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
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

fn print_report_header(cfg: &Config, io: &mut Io) -> std::io::Result<()> {
    let mut line1 = if cfg.wide {
        "--procs-- -----------------------memory---------------------- ---swap-- -----io---- -system-- ----------cpu----------".to_string()
    } else {
        "procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------".to_string()
    };
    if cfg.timestamp {
        line1.push_str(" -----timestamp-----");
    }
    writeln!(io.stdout, "{line1}")?;

    let c4 = if cfg.active { "inact" } else { "buff" };
    let c5 = if cfg.active { "active" } else { "cache" };
    let mut line2 = if cfg.wide {
        format!(
            "{:>4} {:>4} {:>12} {:>12} {:>12} {:>12} {:>4} {:>4} {:>5} {:>5} {:>4} {:>4} {:>3} {:>3} {:>3} {:>3} {:>3} {:>3}",
            "r", "b", "swpd", "free", c4, c5, "si", "so", "bi", "bo", "in", "cs", "us", "sy", "id", "wa", "st", "gu"
        )
    } else {
        format!(
            "{:>2} {:>2} {:>6} {:>6} {:>6} {:>6} {:>4} {:>4} {:>5} {:>5} {:>4} {:>4} {:>2} {:>2} {:>2} {:>2} {:>2} {:>2}",
            "r", "b", "swpd", "free", c4, c5, "si", "so", "bi", "bo", "in", "cs", "us", "sy", "id", "wa", "st", "gu"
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
    let v4 = unit_convert(
        cfg,
        if cfg.active {
            s.mem_inactive_kib
        } else {
            s.mem_buffer_kib
        },
    );
    let v5 = unit_convert(
        cfg,
        if cfg.active {
            s.mem_active_kib
        } else {
            s.mem_cache_kib
        },
    );
    let mut row = if cfg.wide {
        format!(
            "{:4} {:4} {:12} {:12} {:12} {:12} {:4} {:4} {:5} {:5} {:4} {:4} {:3} {:3} {:3} {:3} {:3} {:3}",
            r,
            b,
            unit_convert(cfg, s.mem_used_swap_kib),
            unit_convert(cfg, s.mem_free_kib),
            v4,
            v5,
            si,
            so,
            bi,
            bo,
            intr,
            cs,
            cpu.0,
            cpu.1,
            cpu.2,
            cpu.3,
            cpu.4,
            cpu.5
        )
    } else {
        format!(
            "{:2} {:2} {:6} {:6} {:6} {:6} {:4} {:4} {:5} {:5} {:4} {:4} {:2} {:2} {:2} {:2} {:2} {:2}",
            r,
            b,
            unit_convert(cfg, s.mem_used_swap_kib),
            unit_convert(cfg, s.mem_free_kib),
            v4,
            v5,
            si,
            so,
            bi,
            bo,
            intr,
            cs,
            cpu.0,
            cpu.1,
            cpu.2,
            cpu.3,
            cpu.4,
            cpu.5
        )
    };
    if cfg.timestamp {
        row.push(' ');
        row.push_str(&timestamp_now());
    }
    row
}

fn run_report(cfg: &Config, io: &mut Io) -> CmdResult {
    let more_headers = !cfg.one_header;
    let height = win32::console_height();
    let mut previous = win32::take_sample();
    print_report_header(cfg, io)?;

    if !cfg.no_first {
        let cpu = cpu_percents(&previous);
        let up = previous.uptime_seconds.max(1);
        let div_ticks = ((previous.cpu_user + previous.cpu_sys + previous.cpu_idle) / 100_000).max(1);
        let row = format_report_row(
            cfg,
            &previous,
            previous.procs_running,
            previous.procs_blocked,
            unit_convert(cfg, previous.pswpin_pages * 4) / up,
            unit_convert(cfg, previous.pswpout_pages * 4) / up,
            previous.pgpgin_kib / up,
            previous.pgpgout_kib / up,
            previous.interrupts / up,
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
        let current = win32::take_sample();
        if more_headers && height > 0 && (i % height) == 0 {
            print_report_header(cfg, io)?;
        }
        let delta = Sample {
            cpu_user: current.cpu_user.saturating_sub(previous.cpu_user),
            cpu_sys: current.cpu_sys.saturating_sub(previous.cpu_sys),
            cpu_idle: current.cpu_idle.saturating_sub(previous.cpu_idle),
            ..Default::default()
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

fn run_stats(cfg: &Config, io: &mut Io) -> CmdResult {
    let s = win32::take_sample();
    let ticks = 100_000u64;
    let now_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let boot_time = now_epoch.saturating_sub(s.uptime_seconds.saturating_sub(1));
    let uc = cfg.unit_char;
    writeln!(io.stdout, "{:13} {} total memory", unit_convert(cfg, s.phys_total_kib), uc)?;
    writeln!(io.stdout, "{:13} {} used memory", unit_convert(cfg, s.phys_used_kib), uc)?;
    writeln!(io.stdout, "{:13} {} active memory", unit_convert(cfg, s.mem_active_kib), uc)?;
    writeln!(io.stdout, "{:13} {} inactive memory", unit_convert(cfg, s.mem_inactive_kib), uc)?;
    writeln!(io.stdout, "{:13} {} free memory", unit_convert(cfg, s.mem_free_kib), uc)?;
    writeln!(io.stdout, "{:13} {} buffer memory", unit_convert(cfg, s.mem_buffer_kib), uc)?;
    writeln!(io.stdout, "{:13} {} swap cache", unit_convert(cfg, s.mem_cache_kib), uc)?;
    writeln!(io.stdout, "{:13} {} total swap", unit_convert(cfg, s.swap_total_kib), uc)?;
    writeln!(io.stdout, "{:13} {} used swap", unit_convert(cfg, s.swap_used_kib), uc)?;
    writeln!(io.stdout, "{:13} {} free swap", unit_convert(cfg, s.swap_free_kib), uc)?;
    writeln!(io.stdout, "{:13} non-nice user cpu ticks", s.cpu_user / ticks)?;
    writeln!(io.stdout, "{:13} nice user cpu ticks", 0u64)?;
    writeln!(io.stdout, "{:13} system cpu ticks", s.cpu_sys / ticks)?;
    writeln!(io.stdout, "{:13} idle cpu ticks", s.cpu_idle / ticks)?;
    writeln!(io.stdout, "{:13} IO-wait cpu ticks", 0u64)?;
    writeln!(io.stdout, "{:13} IRQ cpu ticks", 0u64)?;
    writeln!(io.stdout, "{:13} softirq cpu ticks", 0u64)?;
    writeln!(io.stdout, "{:13} stolen cpu ticks", 0u64)?;
    writeln!(io.stdout, "{:13} non-nice guest cpu ticks", 0u64)?;
    writeln!(io.stdout, "{:13} nice guest cpu ticks", 0u64)?;
    writeln!(io.stdout, "{:13} K paged in", s.pgpgin_kib)?;
    writeln!(io.stdout, "{:13} K paged out", s.pgpgout_kib)?;
    writeln!(io.stdout, "{:13} pages swapped in", s.pswpin_pages)?;
    writeln!(io.stdout, "{:13} pages swapped out", s.pswpout_pages)?;
    writeln!(io.stdout, "{:13} interrupts", s.interrupts)?;
    writeln!(io.stdout, "{:13} CPU context switches", s.ctx_switches)?;
    writeln!(io.stdout, "{:13} boot time", boot_time)?;
    writeln!(io.stdout, "{:13} forks", s.process_count)?;
    Ok(0)
}

fn enumerate_disks() -> Vec<DiskStats> {
    let mut disks = Vec::new();
    let mut misses = 0;
    for i in 0..32 {
        if misses >= 4 {
            break;
        }
        if let Some(d) = win32::read_disk_stats(i) {
            disks.push(d);
            misses = 0;
        } else {
            misses += 1;
        }
    }
    disks
}

fn print_disk_header(cfg: &Config, io: &mut Io) -> std::io::Result<()> {
    let mut line1 = if cfg.wide {
        "disk- -------------------reads------------------- -------------------writes------------------ ------IO-------".to_string()
    } else {
        "disk- ------------reads------------ ------------writes----------- -----IO------".to_string()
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

fn run_disk(cfg: &Config, io: &mut Io) -> CmdResult {
    let more_headers = !cfg.one_header;
    let height = win32::console_height();
    print_disk_header(cfg, io)?;
    let mut i = 0i64;
    while cfg.infinite || i < cfg.num_updates {
        if i > 0 {
            thread::sleep(Duration::from_secs(cfg.delay));
        }
        let disks = enumerate_disks();
        for (j, d) in disks.iter().enumerate() {
            if more_headers && height > 0 && j > 0 && (j as i64 % height) == 0 {
                print_disk_header(cfg, io)?;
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
                row.push_str(&timestamp_now());
            }
            writeln!(io.stdout, "{row}")?;
        }
        i += 1;
    }
    Ok(0)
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
    for d in &disks {
        reads += d.reads;
        read_sectors += d.read_sectors;
        milli_reading += d.read_ms;
        writes += d.writes;
        written_sectors += d.write_sectors;
        milli_writing += d.write_ms;
        inprogress += d.queue_depth / 1000;
        milli_spent += d.read_ms + d.write_ms;
    }
    writeln!(io.stdout, "{:13} disks", disks.len())?;
    writeln!(io.stdout, "{:13} partitions", win32::logical_drive_count())?;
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
    writeln!(io.stdout, "{:13} milli weighted IO", milli_spent)?;
    Ok(0)
}

fn resolve_partition_disk(name: &str) -> Option<i32> {
    let lower = name.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("physicaldrive") {
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
            return rest.parse::<i32>().ok();
        }
    }
    win32::resolve_volume_disk(name)
}

fn run_partition(cfg: &Config, io: &mut Io) -> CmdResult {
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
        let Some(stats) = win32::read_disk_stats(disk) else {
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

fn run_slabs(cfg: &Config, io: &mut Io) -> CmdResult {
    writeln!(
        io.stdout,
        "{:<24} {:>6} {:>6} {:>6} {:>6}",
        "Cache", "Num", "Total", "Size", "Pages"
    )?;
    let mut i = 1i64;
    while cfg.infinite || i < cfg.num_updates {
        thread::sleep(Duration::from_secs(cfg.delay));
        i += 1;
    }
    Ok(0)
}

pub fn vmstat_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("vmstat", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{VMSTAT_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) || p.has("version") {
        write!(io.stdout, "{}", gnuhelp::coreutils_version("vmstat", "WinuxCmd"))?;
        return Ok(0);
    }
    if p.has("forks") {
        let s = win32::take_sample();
        writeln!(io.stdout, "{:13} forks\n", s.process_count)?;
        return Ok(0);
    }

    let mut mode = Mode::Report;
    let mut modes = 0usize;
    if p.has("stats") {
        mode = Mode::Stats;
        modes += 1;
    }
    if p.has("disk") {
        mode = Mode::Disk;
        modes += 1;
    }
    if p.has("disk-sum") {
        mode = Mode::DiskSum;
        modes += 1;
    }
    if p.has("slabs") {
        mode = Mode::Slabs;
        modes += 1;
    }
    let mut partition = String::new();
    if let Some(part) = p.value_of("partition") {
        mode = Mode::Partition;
        modes += 1;
        partition = part.strip_prefix("/dev/").unwrap_or(part).to_string();
    }
    if modes > 1 {
        writeln!(io.stderr, "vmstat: only one of -s, -d, -D, -p and -m may be used")?;
        writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
        return Ok(1);
    }

    let mut data_unit = 1024u64;
    let mut unit_char = 'K';
    if let Some(u) = p.value_of("unit") {
        let c = u.chars().next().unwrap_or('\0');
        data_unit = match c {
            'b' | 'B' => 1,
            'k' => 1000,
            'K' => 1024,
            'm' => 1_000_000,
            'M' => 1_048_576,
            _ => {
                writeln!(io.stderr, "vmstat: -S requires k, K, m or M (default is KiB)")?;
                writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
                return Ok(1);
            }
        };
        unit_char = c;
    }

    let mut delay = 0u64;
    let mut infinite = false;
    let mut num_updates = 1i64;
    if let Some(d_os) = p.positionals.first() {
        let d_str = d_os.to_string_lossy();
        let Ok(d_val) = d_str.parse::<i64>() else {
            writeln!(io.stderr, "vmstat: failed to parse argument: '{d_str}'")?;
            writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
            return Ok(1);
        };
        if d_val < 1 {
            writeln!(io.stderr, "vmstat: delay must be positive integer")?;
            writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
            return Ok(1);
        }
        if (d_val as u64) > 0xFFFF_FFFF {
            writeln!(io.stderr, "vmstat: too large delay value")?;
            writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
            return Ok(1);
        }
        delay = d_val as u64;
        infinite = true;
    }
    if let Some(c_os) = p.positionals.get(1) {
        let c_str = c_os.to_string_lossy();
        let Ok(c_val) = c_str.parse::<i64>() else {
            writeln!(io.stderr, "vmstat: failed to parse argument: '{c_str}'")?;
            writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
            return Ok(1);
        };
        num_updates = c_val;
        infinite = false;
    }
    if p.positionals.len() > 2 {
        writeln!(io.stderr, "vmstat: too many arguments")?;
        writeln!(io.stderr, "Try 'vmstat --help' for more information.")?;
        return Ok(1);
    }

    let cfg = Config {
        mode,
        active: p.has("active"),
        wide: p.has("wide"),
        one_header: p.has("one-header"),
        timestamp: p.has("timestamp"),
        no_first: p.has("no-first"),
        partition,
        data_unit,
        unit_char,
        delay,
        infinite,
        num_updates,
    };

    match cfg.mode {
        Mode::Report => run_report(&cfg, io),
        Mode::Stats => run_stats(&cfg, io),
        Mode::Disk => run_disk(&cfg, io),
        Mode::DiskSum => run_disk_sum(io),
        Mode::Partition => run_partition(&cfg, io),
        Mode::Slabs => run_slabs(&cfg, io),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn vmstat_report_and_stats() {
        let sb = ScratchCtx::new("vmstat");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = vmstat_cmd(&os(&[]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(h.out().contains("swpd"));

        let mut h2 = MemIo::new("");
        let mut io2 = h2.split();
        let rc2 = vmstat_cmd(&os(&["-s"]), &mut io2, &ctx).unwrap();
        assert_eq!(rc2, 0);
        assert!(h2.out().contains("total memory"));
    }
}
