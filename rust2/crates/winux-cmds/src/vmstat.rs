//! `vmstat` - procps-ng 4.0.4 semantics on Windows counters (#1488,
//! WinuxCmd #1962).
//!
//! Output formats, option parsing (getopt_long with GNU abbreviations and
//! diagnostics), the usage text and `vmstat from procps-ng 4.0.4` follow
//! src/vmstat.c. The Linux counters map onto Windows sources as follows:
//!
//! | vmstat              | Windows source                                     |
//! |---------------------|----------------------------------------------------|
//! | r / b               | threads runnable / in paging waits (process table) |
//! | swpd, swap totals   | commit limit/available (the model `free` uses)     |
//! | free                | available physical memory minus the standby list   |
//! | buff                | system file-cache working set                      |
//! | cache, inact        | standby list (fallback: cache minus file-cache WS)    |
//! | active              | physical memory in use (total - available)         |
//! | si / so             | hard-fault page reads / modified pages written to  |
//! |                     | paging files (SystemPerformanceInformation)        |
//! | bi / bo             | KiB read/written by the physical disks             |
//! | in, cs              | per-CPU interrupt counts, kernel context switches  |
//! | us/sy/id, IRQ, soft | GetSystemTimes + per-CPU interrupt/DPC time        |
//! | forks               | the kernel's process-creation sequence number      |
//! | boot time           | SystemTimeOfDayInformation.BootTime                |
//! | -d/-D/-p            | IOCTL_DISK_PERFORMANCE on \\.\PhysicalDriveN and   |
//! |                     | volumes; disks named sda, sdb... as Cygwin does    |
//! | -m                  | kernel pool-tag allocator statistics               |
//!
//! Windows has no iowait, steal or guest time: wa/st/gu are honest zeros.
//!
//! `std`-only + Win32 FFI (winproc.rs) on Windows, explicit `Io`/`Ctx`,
//! zero globals.

mod procfs;
use std::ffi::OsString;

use crate::argopt;
use crate::date::{effective_zone, strftime, DateTime, TimeZone};
use winux_core::{i18n, tr, CmdResult, Ctx, Io};

/// One counter sample (the /proc/stat, /proc/vmstat and /proc/meminfo
/// fields vmstat reads). Memory in KiB, CPU in 100 Hz ticks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub procs_running: u64,
    pub procs_blocked: u64,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_free: u64,
    pub mem_buffers: u64,
    pub mem_cached: u64,
    pub mem_active: u64,
    pub mem_inactive: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub swap_free: u64,
    /// Pages swapped in/out (pswpin/pswpout).
    pub pswpin: u64,
    pub pswpout: u64,
    /// KiB read/written from block devices (pgpgin/pgpgout).
    pub pgpgin: u64,
    pub pgpgout: u64,
    pub interrupts: u64,
    pub ctx_switches: u64,
    pub cpu_nice: u64,
    pub cpu_wait: u64,
    pub cpu_steal: u64,
    pub cpu_guest: u64,
    pub cpu_guest_nice: u64,
    pub cpu_user: u64,
    pub cpu_system: u64,
    pub cpu_idle: u64,
    pub cpu_irq: u64,
    pub cpu_softirq: u64,
    /// Seconds since the epoch.
    pub boot_time: u64,
    pub uptime: f64,
    pub page_kib: u64,
}

// Only the first 13 SIZE_T fields describe disjoint lists. The remaining
// fields include historical counts and subsets of those same pages.
fn apply_memory_lists(s: &mut Sample, bytes: &[u8]) {
    const WORD: usize = std::mem::size_of::<usize>();
    if bytes.len() < 13 * WORD {
        return;
    }
    let mut pages = [0u64; 13];
    for (n, bytes) in pages.iter_mut().zip(bytes.chunks_exact(WORD)) {
        *n = (usize::from_ne_bytes(bytes.try_into().unwrap()) as u64).saturating_mul(s.page_kib);
    }
    let listed = pages.iter().copied().fold(0u64, u64::saturating_add);
    if listed == 0 || listed > s.mem_total {
        return;
    }
    s.mem_active = s.mem_total - listed;
    s.mem_inactive = pages[5..13].iter().sum();
    s.mem_cached = s.mem_inactive;
    s.mem_free = pages[0] + pages[1];
}

/// One disk row (diskstats fields), times in ms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskRow {
    pub name: String,
    pub merged_reads: u64,
    pub merged_writes: u64,
    pub reads: u64,
    pub read_sectors: u64,
    pub read_ms: u64,
    pub writes: u64,
    pub write_sectors: u64,
    pub write_ms: u64,
    pub in_progress: u64,
    /// Time the device was busy (diskstats io_ticks).
    pub io_ms: u64,
    /// Sum of request times (diskstats weighted io_ticks).
    pub weighted_ms: u64,
}

/// One slab-cache row (Cache Num Total Size Pages).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlabRow {
    pub name: String,
    pub active: u64,
    pub total: u64,
    pub size: u64,
    pub pages: u64,
}

/// Where the counters come from (the live system, or a test double).
pub trait Source {
    fn validate_inputs(&self, _files: &[&str]) -> Result<(), String> {
        Ok(())
    }
    fn sample(&self) -> Sample;
    fn narrow_counters(&self) -> bool {
        true
    }
    fn disks(&self) -> Vec<DiskRow>;
    /// Integral of queue length (100 ns), when available for all disks.
    fn queue_time(&self) -> Option<u64> {
        None
    }
    fn partition_count(&self) -> u64;
    /// Partition/disk counters by name (`sda1`, `sda`, `C:`).
    fn partition(&self, name: &str) -> Option<DiskRow>;
    fn slabs(&self) -> Option<Vec<SlabRow>>;
    fn forks(&self) -> u64;
    fn sleep(&self, secs: u64);
    /// Seconds since the epoch, for the -t timestamps.
    fn now(&self) -> i64;
}

const STAT_VMSTAT: u32 = 0;
const STAT_DISK: u32 = 0x01;
const STAT_SUM: u32 = 0x02;
const STAT_SLAB: u32 = 0x04;
const STAT_PARTITION: u32 = 0x08;
const STAT_DISKSUM: u32 = 0x10;

struct Opts {
    stat_mode: u32,
    a_option: bool,
    w_option: bool,
    y_option: bool,
    t_option: bool,
    moreheaders: bool,
    partition: String,
    data_unit: f64,
    unit_char: char,
    sleep_time: u64,
    infinite: bool,
    num_updates: u64,
    height: u64,
}

const USAGE: &str = "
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

const VERSION: &str = "vmstat from procps-ng 4.0.4\n";

/// usage(): to stdout with status 0, or to stderr with status 1.
fn usage(ctx: &Ctx, io: &mut Io, error: bool) -> CmdResult {
    let text = i18n::text(ctx, "command.vmstat.usage", USAGE);
    if error {
        write!(io.stderr, "{text}")?;
        Ok(1)
    } else {
        write!(io.stdout, "{text}")?;
        Ok(0)
    }
}

/// xerrx(): "vmstat: <message>" and status 1.
fn die(io: &mut Io, msg: &str) -> CmdResult {
    writeln!(io.stderr, "vmstat: {msg}")?;
    Ok(1)
}

const LONGOPTS: &[(&str, bool, char)] = &[
    ("active", false, 'a'),
    ("forks", false, 'f'),
    ("slabs", false, 'm'),
    ("one-header", false, 'n'),
    ("stats", false, 's'),
    ("disk", false, 'd'),
    ("disk-sum", false, 'D'),
    ("partition", true, 'p'),
    ("unit", true, 'S'),
    ("wide", false, 'w'),
    ("timestamp", false, 't'),
    ("help", false, 'h'),
    ("version", false, 'V'),
    ("no-first", false, 'y'),
];

/// One getopt_long result: an option char with its optarg, or the
/// diagnostic getopt prints when it reaches a bad option (usage(stderr)
/// follows). Errors are reported in argv order, so an earlier -V/-h/-f
/// exits before a later bad option is ever looked at.
enum Got {
    Opt(char, Option<String>),
    Bad(String),
}

/// GNU getopt_long over "afmnsdDp:S:wthVy" plus LONGOPTS, with argument
/// permutation: returns the options in argv order and the operands.
fn getopt(ctx: &Ctx, args: &[String]) -> (Vec<Got>, Vec<String>) {
    let mut opts = Vec::new();
    let mut operands = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            operands.extend(args[i + 1..].iter().cloned());
            break;
        }
        if let Some(body) = a.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            let exact = LONGOPTS.iter().find(|o| o.0 == name);
            let hits: Vec<&(&str, bool, char)> =
                LONGOPTS.iter().filter(|o| o.0.starts_with(name)).collect();
            let found = match (exact, hits.len()) {
                (Some(o), _) => o,
                (None, 1) => hits[0],
                (None, 0) => {
                    opts.push(Got::Bad(argopt::unrecognized_option(ctx, a)));
                    return (opts, operands);
                }
                (None, _) => {
                    let list: Vec<String> = hits.iter().map(|o| format!("'--{}'", o.0)).collect();
                    let msg = argopt::ambiguous_option(ctx, &format!("--{name}"), &list.join(" "));
                    opts.push(Got::Bad(msg));
                    return (opts, operands);
                }
            };
            let (long, takes, c) = *found;
            if takes {
                let value = match inline {
                    Some(v) => Some(v),
                    None => {
                        i += 1;
                        args.get(i).cloned()
                    }
                };
                match value {
                    Some(v) => opts.push(Got::Opt(c, Some(v))),
                    None => {
                        let msg = argopt::option_requires_argument(ctx, &format!("--{long}"));
                        opts.push(Got::Bad(msg));
                        return (opts, operands);
                    }
                }
            } else if inline.is_some() {
                let msg = argopt::option_no_argument(ctx, &format!("--{long}"));
                opts.push(Got::Bad(msg));
                return (opts, operands);
            } else {
                opts.push(Got::Opt(c, None));
            }
            i += 1;
            continue;
        }
        if a.len() > 1 && a.starts_with('-') {
            let chars: Vec<char> = a.chars().skip(1).collect();
            let mut k = 0;
            while k < chars.len() {
                let c = chars[k];
                match c {
                    'a' | 'f' | 'm' | 'n' | 's' | 'd' | 'D' | 'w' | 't' | 'h' | 'V' | 'y' => {
                        opts.push(Got::Opt(c, None));
                        k += 1;
                    }
                    'p' | 'S' => {
                        let rest: String = chars[k + 1..].iter().collect();
                        let value = if !rest.is_empty() {
                            Some(rest)
                        } else {
                            i += 1;
                            args.get(i).cloned()
                        };
                        match value {
                            Some(v) => opts.push(Got::Opt(c, Some(v))),
                            None => {
                                let msg =
                                    argopt::short_option_requires_argument(ctx, &c.to_string());
                                opts.push(Got::Bad(msg));
                                return (opts, operands);
                            }
                        }
                        k = chars.len();
                    }
                    _ => {
                        opts.push(Got::Bad(argopt::invalid_option(ctx, &c.to_string())));
                        return (opts, operands);
                    }
                }
            }
            i += 1;
            continue;
        }
        operands.push(a.clone());
        i += 1;
    }
    (opts, operands)
}

/// strtol_or_err(): the whole text must be a decimal long.
fn strtol_or_err(s: &str) -> Result<i64, bool> {
    let t = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    if t.is_empty() {
        return Err(false);
    }
    let (neg, digits) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(false);
    }
    match digits.parse::<i64>() {
        Ok(v) => Ok(if neg { -v } else { v }),
        Err(_) => Err(true), // ERANGE
    }
}

fn parse_failure(ctx: &Ctx, io: &mut Io, arg: &str, range: bool) -> CmdResult {
    let msg = if range {
        tr!(
            ctx,
            "command.vmstat.error.parse_argument_range",
            "failed to parse argument: '{arg}': Numerical result out of range",
            arg = arg
        )
    } else {
        tr!(
            ctx,
            "command.vmstat.error.parse_argument",
            "failed to parse argument: '{arg}'",
            arg = arg
        )
    };
    writeln!(io.stderr, "vmstat: {msg}")?;
    Ok(1)
}

pub fn vmstat_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    if let Some(root) = ctx.env.get("WINUX_VMSTAT_PROCFS").filter(|p| !p.is_empty()) {
        let source = procfs::Procfs(root.into());
        return vmstat_run(args, io, ctx, &source);
    }
    #[cfg(windows)]
    {
        vmstat_run(args, io, ctx, &win::WinSource::new())
    }
    #[cfg(not(windows))]
    {
        vmstat_run(args, io, ctx, &NullSource)
    }
}

/// vmstat over an injected counter source.
pub fn vmstat_run(args: &[OsString], io: &mut Io, ctx: &Ctx, src: &dyn Source) -> CmdResult {
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let (got, operands) = getopt(ctx, &argv);
    let mut o = Opts {
        stat_mode: STAT_VMSTAT,
        a_option: false,
        w_option: false,
        y_option: false,
        t_option: false,
        moreheaders: true,
        partition: String::new(),
        data_unit: 1024.0,
        unit_char: 'K',
        sleep_time: 1,
        infinite: false,
        num_updates: 1,
        height: 22,
    };
    // getopt_long returns one option at a time; -V, -h and -f act at once.
    for g in got {
        match g {
            Got::Bad(msg) => {
                writeln!(io.stderr, "vmstat: {msg}")?;
                return usage(ctx, io, true);
            }
            Got::Opt(c, v) => match c {
                'V' => {
                    write!(io.stdout, "{VERSION}")?;
                    return Ok(0);
                }
                'h' => return usage(ctx, io, false),
                'd' => o.stat_mode |= STAT_DISK,
                'a' => o.a_option = true,
                'f' => {
                    if let Err(err) = src.validate_inputs(&["stat"]) {
                        return die(io, &err);
                    }
                    writeln!(io.stdout, "{:13} forks", src.forks())?;
                    return Ok(0);
                }
                'm' => o.stat_mode |= STAT_SLAB,
                'D' => o.stat_mode |= STAT_DISKSUM,
                'n' => o.moreheaders = false,
                'p' => {
                    o.stat_mode |= STAT_PARTITION;
                    let p = v.unwrap_or_default();
                    o.partition = p.strip_prefix("/dev/").unwrap_or(&p).to_string();
                }
                'S' => {
                    let p = v.unwrap_or_default();
                    let c0 = p.chars().next().unwrap_or('\0');
                    o.data_unit = match c0 {
                        'b' | 'B' => 1.0,
                        'k' => 1000.0,
                        'K' => 1024.0,
                        'm' => 1_000_000.0,
                        'M' => 1_048_576.0,
                        _ => {
                            let msg = i18n::text(
                                ctx,
                                "command.vmstat.error.unit",
                                "-S requires k, K, m or M (default is KiB)",
                            );
                            return die(io, &msg);
                        }
                    };
                    o.unit_char = c0;
                }
                's' => o.stat_mode |= STAT_SUM,
                'w' => o.w_option = true,
                't' => o.t_option = true,
                'y' => o.y_option = true,
                _ => return usage(ctx, io, true),
            },
        }
    }

    let mut rest = operands.iter();
    if let Some(d) = rest.next() {
        let tmp = match strtol_or_err(d) {
            Ok(v) => v,
            Err(range) => return parse_failure(ctx, io, d, range),
        };
        if tmp < 1 {
            let msg = i18n::text(
                ctx,
                "command.vmstat.error.delay",
                "delay must be positive integer",
            );
            return die(io, &msg);
        } else if tmp > i64::from(u32::MAX) {
            let msg = i18n::text(
                ctx,
                "command.vmstat.error.delay_large",
                "too large delay value",
            );
            return die(io, &msg);
        }
        o.sleep_time = tmp as u64;
        o.infinite = true;
    }
    o.num_updates = 1;
    if let Some(c) = rest.next() {
        let n = match strtol_or_err(c) {
            Ok(v) => v,
            Err(range) => return parse_failure(ctx, io, c, range),
        };
        // (unsigned long) cast: a negative count becomes huge
        o.num_updates = n as u64;
        o.infinite = false;
    }
    if rest.next().is_some() {
        return usage(ctx, io, true);
    }
    if o.moreheaders {
        // winhi(): the library's stdout is never a terminal, so the
        // 24-row default applies (24 - 3).
        o.height = 21;
    }
    let tz = effective_zone(false, ctx.env);
    let mut out = String::new();
    // Parse options first: help and version never require a live data source.
    // A missing counter file must not silently produce an all-zero report.
    let inputs: &[&str] = match o.stat_mode {
        STAT_VMSTAT => &["stat", "meminfo", "vmstat", "uptime"],
        STAT_SUM => &["stat", "meminfo", "vmstat"],
        STAT_DISK | STAT_DISKSUM | STAT_PARTITION => &["diskstats"],
        _ => &[], // slab_format has its own unavailable-source diagnostic.
    };
    if let Err(err) = src.validate_inputs(inputs) {
        return die(io, &err);
    }
    let rc = match o.stat_mode {
        STAT_VMSTAT => {
            new_format(&o, src, &tz, &mut out, io.stdout)?;
            0
        }
        STAT_SUM => {
            sum_format(&o, &src.sample(), src.forks(), &mut out);
            0
        }
        STAT_DISK => {
            disk_format(&o, src, &tz, &mut out, io.stdout)?;
            0
        }
        STAT_PARTITION => {
            if src.partition(&o.partition).is_none() {
                let msg = tr!(
                    ctx,
                    "command.vmstat.error.partition",
                    "Disk/Partition {name} not found",
                    name = o.partition
                );
                return die(io, &msg);
            }
            match partition_format(&o, src, &mut out, io.stdout)? {
                true => 0,
                false => {
                    io.stdout.write_all(out.as_bytes())?;
                    let msg = tr!(
                        ctx,
                        "command.vmstat.error.partition",
                        "Disk/Partition {name} not found",
                        name = o.partition
                    );
                    return die(io, &msg);
                }
            }
        }
        STAT_SLAB => match src.slabs() {
            Some(_) => {
                slab_format(&o, src, &mut out, io.stdout)?;
                0
            }
            None => {
                let msg = i18n::text(
                    ctx,
                    "command.vmstat.error.slabinfo",
                    "Unable to create slabinfo structure",
                );
                return die(io, &msg);
            }
        },
        STAT_DISKSUM => {
            disksum_format(src, &mut out);
            0
        }
        _ => return usage(ctx, io, true),
    };
    io.stdout.write_all(out.as_bytes())?;
    Ok(rc)
}

// Publish each sample before sleeping, including when count is unbounded.
// Reuse the buffer and stop sampling immediately on a broken output pipe.
fn publish_update(out: &mut String, sink: &mut dyn std::io::Write) -> std::io::Result<()> {
    sink.write_all(out.as_bytes())?;
    sink.flush()?;
    out.clear();
    Ok(())
}

fn unit_convert(o: &Opts, size: u64) -> u64 {
    let factor = if o.stat_mode == STAT_SLAB {
        1.0
    } else {
        1024.0
    };
    (size as f64 / o.data_unit * factor) as u64
}

fn local(tz: &TimeZone, epoch: i64) -> DateTime {
    let (off, name) = tz.at(epoch);
    DateTime::from_epoch(epoch, off, name)
}

fn timestamp(tz: &TimeZone, epoch: i64) -> String {
    strftime(&local(tz, epoch), "%Y-%m-%d %H:%M:%S")
}

/// The " -----timestamp-----" header's zone label (%Z, at most 19 cells).
fn zone_label(tz: &TimeZone, epoch: i64) -> String {
    let name: String = local(tz, epoch).tzname.chars().take(19).collect();
    format!(" {name:>19}")
}

const TIMESTAMP_HEADER: &str = " -----timestamp-----";

fn new_header(o: &Opts, tz: &TimeZone, now: i64, out: &mut String) {
    out.push_str(if o.w_option {
        "--procs-- -----------------------memory---------------------- ---swap-- -----io---- -system-- ----------cpu----------"
    } else {
        "procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------"
    });
    if o.t_option {
        out.push_str(TIMESTAMP_HEADER);
    }
    out.push('\n');
    let (c4, c5) = if o.a_option {
        ("inact", "active")
    } else {
        ("buff", "cache")
    };
    let names = [
        "r", "b", "swpd", "free", c4, c5, "si", "so", "bi", "bo", "in", "cs", "us", "sy", "id",
        "wa", "st", "gu",
    ];
    let widths: [usize; 18] = if o.w_option {
        [4, 4, 12, 12, 12, 12, 4, 4, 5, 5, 4, 4, 3, 3, 3, 3, 3, 3]
    } else {
        [2, 2, 6, 6, 6, 6, 4, 4, 5, 5, 4, 4, 2, 2, 2, 2, 2, 2]
    };
    let cells: Vec<String> = names
        .iter()
        .zip(widths)
        .map(|(n, w)| format!("{n:>w$}"))
        .collect();
    out.push_str(&cells.join(" "));
    if o.t_option {
        out.push_str(&zone_label(tz, now));
    }
    out.push('\n');
}

fn report_row(o: &Opts, vals: [u64; 18]) -> String {
    let widths: [usize; 18] = if o.w_option {
        [4, 4, 12, 12, 12, 12, 4, 4, 5, 5, 4, 4, 3, 3, 3, 3, 3, 3]
    } else {
        [2, 2, 6, 6, 6, 6, 4, 4, 5, 5, 4, 4, 2, 2, 2, 2, 2, 2]
    };
    let cells: Vec<String> = vals
        .iter()
        .zip(widths)
        .map(|(v, w)| format!("{v:w$}"))
        .collect();
    cells.join(" ")
}

/// new_format(): the default report.
fn new_format(
    o: &Opts,
    src: &dyn Source,
    tz: &TimeZone,
    out: &mut String,
    sink: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let mut prev = src.sample();
    let uptime = if prev.uptime == 0.0 { 1.0 } else { prev.uptime };
    let kb_per_page = prev.page_kib.max(1);
    new_header(o, tz, src.now(), out);
    let mut num_updates = o.num_updates;
    let mem4 = |s: &Sample| {
        if o.a_option {
            s.mem_inactive
        } else {
            s.mem_buffers
        }
    };
    let mem5 = |s: &Sample| {
        if o.a_option {
            s.mem_active
        } else {
            s.mem_cached
        }
    };
    if !o.y_option {
        let s = &prev;
        let cpu_use = s.cpu_user + s.cpu_nice;
        let wait = s.cpu_wait;
        let steal = s.cpu_steal;
        let guest = s.cpu_guest + s.cpu_guest_nice;
        let cpu_sys = s.cpu_system + s.cpu_irq + s.cpu_softirq;
        let mut cpu_idl = s.cpu_idle;
        let mut div = cpu_use + cpu_sys + cpu_idl + wait + steal;
        if div == 0 {
            div = 1;
            cpu_idl = 1;
        }
        let divo2 = div / 2;
        let pct = |v: u64| (100 * v + divo2) / div;
        let row = report_row(
            o,
            [
                s.procs_running,
                s.procs_blocked,
                unit_convert(o, s.swap_used),
                unit_convert(o, s.mem_free),
                unit_convert(o, mem4(s)),
                unit_convert(o, mem5(s)),
                (unit_convert(o, s.pswpin * kb_per_page) as f64 / uptime) as u64,
                (unit_convert(o, s.pswpout * kb_per_page) as f64 / uptime) as u64,
                (s.pgpgin as f64 / uptime) as u64,
                (s.pgpgout as f64 / uptime) as u64,
                (s.interrupts as f64 / uptime) as u64,
                s.ctx_switches / div,
                pct(cpu_use.saturating_sub(guest).max(0)),
                pct(cpu_sys),
                pct(cpu_idl),
                pct(wait),
                pct(steal),
                pct(guest),
            ],
        );
        out.push_str(&row);
        if o.t_option {
            out.push(' ');
            out.push_str(&timestamp(tz, src.now()));
        }
        out.push('\n');
    } else {
        num_updates = num_updates.wrapping_add(1);
    }
    let sleep_half = o.sleep_time / 2;
    let mut debt: i64 = 0;
    let mut i: u64 = 1;
    while o.infinite || i < num_updates {
        publish_update(out, sink)?;
        src.sleep(o.sleep_time);
        if o.moreheaders && i % o.height == 0 {
            new_header(o, tz, src.now(), out);
        }
        let cur = src.sample();
        let cpu_use =
            (cur.cpu_user + cur.cpu_nice).saturating_sub(prev.cpu_user + prev.cpu_nice) as i64;
        let wait = cur.cpu_wait.saturating_sub(prev.cpu_wait) as i64;
        let steal = cur.cpu_steal.saturating_sub(prev.cpu_steal) as i64;
        let guest = (cur.cpu_guest + cur.cpu_guest_nice)
            .saturating_sub(prev.cpu_guest + prev.cpu_guest_nice) as i64;
        let cpu_sys = (cur.cpu_system + cur.cpu_irq + cur.cpu_softirq)
            .saturating_sub(prev.cpu_system + prev.cpu_irq + prev.cpu_softirq)
            as i64;
        let mut cpu_idl = cur.cpu_idle as i64 - prev.cpu_idle as i64;
        // idle can run backwards for a moment
        if debt != 0 {
            cpu_idl += debt;
            debt = 0;
        }
        if cpu_idl < 0 {
            debt = cpu_idl;
            cpu_idl = 0;
        }
        let mut div = cpu_use + cpu_sys + cpu_idl + wait + steal;
        if div == 0 {
            div = 1;
            cpu_idl = 1;
        }
        let divo2 = div / 2;
        let pct = |v: i64| ((100 * v + divo2) / div).max(0) as u64;
        // SystemPerformanceInformation returns ULONG paging and switch
        // counters. Subtract at the source width before scaling to KiB.
        let delta = |now: u64, then: u64| {
            if src.narrow_counters() {
                u64::from((now as u32).wrapping_sub(then as u32))
            } else {
                now.saturating_sub(then)
            }
        };
        let rate = |d: u64| (d + sleep_half) / o.sleep_time.max(1);
        let row = report_row(
            o,
            [
                cur.procs_running,
                cur.procs_blocked,
                unit_convert(o, cur.swap_used),
                unit_convert(o, cur.mem_free),
                unit_convert(o, mem4(&cur)),
                unit_convert(o, mem5(&cur)),
                rate(unit_convert(
                    o,
                    delta(cur.pswpin, prev.pswpin) * kb_per_page,
                )),
                rate(unit_convert(
                    o,
                    delta(cur.pswpout, prev.pswpout) * kb_per_page,
                )),
                rate(cur.pgpgin.saturating_sub(prev.pgpgin)),
                rate(cur.pgpgout.saturating_sub(prev.pgpgout)),
                rate(cur.interrupts.saturating_sub(prev.interrupts)),
                rate(delta(cur.ctx_switches, prev.ctx_switches)),
                pct(cpu_use.saturating_sub(guest).max(0)),
                pct(cpu_sys),
                pct(cpu_idl),
                pct(wait),
                pct(steal),
                pct(guest),
            ],
        );
        out.push_str(&row);
        if o.t_option {
            out.push(' ');
            out.push_str(&timestamp(tz, src.now()));
        }
        out.push('\n');
        prev = cur;
        i += 1;
    }
    Ok(())
}

/// sum_format(): the -s event counter summary.
fn sum_format(o: &Opts, s: &Sample, forks: u64, out: &mut String) {
    let u = o.unit_char;
    let mem = |label: &str, v: u64, out: &mut String| {
        out.push_str(&format!("{:13} {u} {label}\n", unit_convert(o, v)));
    };
    mem("total memory", s.mem_total, out);
    mem("used memory", s.mem_used, out);
    mem("active memory", s.mem_active, out);
    mem("inactive memory", s.mem_inactive, out);
    mem("free memory", s.mem_free, out);
    mem("buffer memory", s.mem_buffers, out);
    mem("swap cache", s.mem_cached, out);
    mem("total swap", s.swap_total, out);
    mem("used swap", s.swap_used, out);
    mem("free swap", s.swap_free, out);
    let rows: [(u64, &str); 18] = [
        (s.cpu_user, "non-nice user cpu ticks"),
        (s.cpu_nice, "nice user cpu ticks"),
        (s.cpu_system, "system cpu ticks"),
        (s.cpu_idle, "idle cpu ticks"),
        (s.cpu_wait, "IO-wait cpu ticks"),
        (s.cpu_irq, "IRQ cpu ticks"),
        (s.cpu_softirq, "softirq cpu ticks"),
        (s.cpu_steal, "stolen cpu ticks"),
        (s.cpu_guest, "non-nice guest cpu ticks"),
        (s.cpu_guest_nice, "nice guest cpu ticks"),
        (s.pgpgin, "K paged in"),
        (s.pgpgout, "K paged out"),
        (s.pswpin, "pages swapped in"),
        (s.pswpout, "pages swapped out"),
        (s.interrupts, "interrupts"),
        (s.ctx_switches, "CPU context switches"),
        (s.boot_time, "boot time"),
        (forks, "forks"),
    ];
    for (v, label) in rows {
        out.push_str(&format!("{v:13} {label}\n"));
    }
}

fn disk_header(o: &Opts, tz: &TimeZone, now: i64, out: &mut String) {
    out.push_str(if o.w_option {
        "disk- -------------------reads------------------- -------------------writes------------------ ------IO-------"
    } else {
        "disk- ------------reads------------ ------------writes----------- -----IO------"
    });
    if o.t_option {
        out.push_str(TIMESTAMP_HEADER);
    }
    out.push('\n');
    let names = [
        " ", "total", "merged", "sectors", "ms", "total", "merged", "sectors", "ms", "cur", "sec",
    ];
    let widths: [usize; 11] = if o.w_option {
        [5, 9, 9, 11, 11, 9, 9, 11, 11, 7, 7]
    } else {
        [5, 6, 6, 7, 7, 6, 6, 7, 7, 6, 6]
    };
    let cells: Vec<String> = names
        .iter()
        .zip(widths)
        .map(|(n, w)| format!("{n:>w$}"))
        .collect();
    out.push_str(&cells.join(" "));
    if o.t_option {
        out.push_str(&zone_label(tz, now));
    }
    out.push('\n');
}

/// diskformat(): the -d table, one header per update (and per screen).
fn disk_format(
    o: &Opts,
    src: &dyn Source,
    tz: &TimeZone,
    out: &mut String,
    sink: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    if !o.moreheaders {
        disk_header(o, tz, src.now(), out);
    }
    let mut i: u64 = 0;
    while o.infinite || i < o.num_updates {
        let disks = src.disks();
        let stamp = timestamp(tz, src.now());
        for (j, d) in disks.iter().enumerate() {
            if o.moreheaders && (j as u64) % o.height == 0 {
                disk_header(o, tz, src.now(), out);
            }
            let row = if o.w_option {
                format!(
                    "{:<5} {:9} {:9} {:11} {:11} {:9} {:9} {:11} {:11} {:7} {:7}",
                    d.name,
                    d.reads,
                    d.merged_reads,
                    d.read_sectors,
                    d.read_ms,
                    d.writes,
                    d.merged_writes,
                    d.write_sectors,
                    d.write_ms,
                    d.in_progress / 1000,
                    d.io_ms / 1000
                )
            } else {
                format!(
                    "{:<5} {:6} {:6} {:7} {:7} {:6} {:6} {:7} {:7} {:6} {:6}",
                    d.name,
                    d.reads,
                    d.merged_reads,
                    d.read_sectors,
                    d.read_ms,
                    d.writes,
                    d.merged_writes,
                    d.write_sectors,
                    d.write_ms,
                    d.in_progress / 1000,
                    d.io_ms / 1000
                )
            };
            out.push_str(&row);
            if o.t_option {
                out.push(' ');
                out.push_str(&stamp);
            }
            out.push('\n');
        }
        if o.infinite || i + 1 < o.num_updates {
            publish_update(out, sink)?;
            src.sleep(o.sleep_time);
        }
        i += 1;
    }
    Ok(())
}

/// diskpartition_format(): the -p table.
fn partition_format(
    o: &Opts,
    src: &dyn Source,
    out: &mut String,
    sink: &mut dyn std::io::Write,
) -> std::io::Result<bool> {
    out.push_str(&format!(
        "{:<10} {:>10}  {:>16}  {:>10}  {:>16}\n",
        o.partition, "reads", "read sectors", "writes", "requested writes"
    ));
    let mut i: u64 = 0;
    while o.infinite || i < o.num_updates {
        let Some(p) = src.partition(&o.partition) else {
            return Ok(false);
        };
        out.push_str(&format!(
            "{:21}  {:16}  {:10}  {:16}\n",
            p.reads, p.read_sectors, p.writes, p.write_sectors
        ));
        if o.infinite || i + 1 < o.num_updates {
            publish_update(out, sink)?;
            src.sleep(o.sleep_time);
        }
        i += 1;
    }
    Ok(true)
}

fn slab_header(out: &mut String) {
    out.push_str(&format!(
        "{:<24} {:>6} {:>6} {:>6} {:>6}\n",
        "Cache", "Num", "Total", "Size", "Pages"
    ));
}

/// slabformat(): the -m table, sorted by name, a header per update.
fn slab_format(
    o: &Opts,
    src: &dyn Source,
    out: &mut String,
    sink: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    if !o.moreheaders {
        slab_header(out);
    }
    let mut i: u64 = 0;
    while o.infinite || i < o.num_updates {
        let mut slabs = src.slabs().unwrap_or_default();
        slabs.sort_by(|a, b| a.name.cmp(&b.name));
        for (j, s) in slabs.iter().enumerate() {
            if o.moreheaders && (j as u64) % o.height == 0 {
                slab_header(out);
            }
            let name: String = s.name.chars().take(24).collect();
            out.push_str(&format!(
                "{:<24} {:6} {:6} {:6} {:6}\n",
                name, s.active, s.total, s.size, s.pages
            ));
        }
        if o.infinite || i + 1 < o.num_updates {
            publish_update(out, sink)?;
            src.sleep(o.sleep_time);
        }
        i += 1;
    }
    Ok(())
}

/// disksum_format(): the -D summary (upstream divides the in-progress
/// count and both I/O times by 1000).
fn disksum_format(src: &dyn Source, out: &mut String) {
    let disks = src.disks();
    let sum = |f: &dyn Fn(&DiskRow) -> u64| disks.iter().map(f).sum::<u64>();
    out.push_str(&format!("{:13} disks\n", disks.len()));
    out.push_str(&format!("{:13} partitions\n", src.partition_count()));
    out.push_str(&format!("{:13} total reads\n", sum(&|d| d.reads)));
    out.push_str(&format!("{:13} merged reads\n", sum(&|d| d.merged_reads)));
    out.push_str(&format!("{:13} read sectors\n", sum(&|d| d.read_sectors)));
    out.push_str(&format!("{:13} milli reading\n", sum(&|d| d.read_ms)));
    out.push_str(&format!("{:13} writes\n", sum(&|d| d.writes)));
    out.push_str(&format!("{:13} merged writes\n", sum(&|d| d.merged_writes)));
    out.push_str(&format!(
        "{:13} written sectors\n",
        sum(&|d| d.write_sectors)
    ));
    out.push_str(&format!("{:13} milli writing\n", sum(&|d| d.write_ms)));
    out.push_str(&format!(
        "{:13} inprogress IO\n",
        sum(&|d| d.in_progress / 1000)
    ));
    out.push_str(&format!("{:13} milli spent IO\n", sum(&|d| d.io_ms / 1000)));
    out.push_str(&format!(
        "{:13} milli weighted IO\n",
        (!disks.is_empty())
            .then(|| src.queue_time())
            .flatten()
            .map(|ticks| ticks / 10_000_000)
            .unwrap_or_else(|| sum(&|d| d.weighted_ms / 1000))
    ));
}

/// A source with no counters (non-Windows builds).
#[cfg(not(windows))]
struct NullSource;

#[cfg(not(windows))]
impl Source for NullSource {
    fn sample(&self) -> Sample {
        Sample {
            uptime: 1.0,
            page_kib: 4,
            ..Default::default()
        }
    }
    fn disks(&self) -> Vec<DiskRow> {
        Vec::new()
    }
    fn partition_count(&self) -> u64 {
        0
    }
    fn partition(&self, _name: &str) -> Option<DiskRow> {
        None
    }
    fn slabs(&self) -> Option<Vec<SlabRow>> {
        None
    }
    fn forks(&self) -> u64 {
        0
    }
    fn sleep(&self, secs: u64) {
        std::thread::sleep(std::time::Duration::from_secs(secs));
    }
    fn now(&self) -> i64 {
        crate::winproc::filetime_to_unix(crate::winproc::sys::now_filetime())
    }
}

#[cfg(windows)]
mod win {
    //! The live Windows counters.

    use super::{DiskRow, Sample, SlabRow, Source};
    use crate::winproc::{self, sys, DiskPerf};

    // Raw PERF_COUNTER_100NS_QUEUELEN_TYPE is cumulative queue time.
    // Formatting the same PDH counter would yield an interval average.
    #[repr(C)]
    #[derive(Default)]
    struct RawCounter {
        status: u32,
        timestamp: [u32; 2],
        first: i64,
        second: i64,
        count: u32,
    }

    #[link(name = "pdh")]
    unsafe extern "system" {
        fn PdhOpenQueryW(source: *const u16, user: usize, out: *mut sys::Handle) -> u32;
        fn PdhAddEnglishCounterW(
            query: sys::Handle,
            path: *const u16,
            user: usize,
            out: *mut sys::Handle,
        ) -> u32;
        fn PdhCollectQueryData(query: sys::Handle) -> u32;
        fn PdhGetRawCounterValue(
            counter: sys::Handle,
            kind: *mut u32,
            value: *mut RawCounter,
        ) -> u32;
        fn PdhCloseQuery(query: sys::Handle) -> u32;
    }

    fn physical_queue_time() -> Option<u64> {
        let path: Vec<_> = r"\PhysicalDisk(_Total)\Avg. Disk Queue Length"
            .encode_utf16()
            .chain([0])
            .collect();
        let mut query = std::ptr::null_mut();
        let mut counter = std::ptr::null_mut();
        let mut raw = RawCounter::default();
        // SAFETY: the path is nul-terminated, both output handles live for
        // the whole query, and closing it also releases the counter.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let ok = PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) == 0
                && PdhCollectQueryData(query) == 0
                && PdhGetRawCounterValue(counter, std::ptr::null_mut(), &mut raw) == 0;
            PdhCloseQuery(query);
            if !ok || raw.status > 1 {
                return None;
            }
        }
        raw.first.try_into().ok()
    }

    pub struct WinSource {
        page_size: u64,
    }

    impl WinSource {
        pub fn new() -> Self {
            WinSource {
                page_size: u64::from(crate::winsys::imp::page_size().max(1)),
            }
        }

        fn uptime_100ns(&self) -> u64 {
            let now = sys::now_filetime();
            sys::boot_filetime()
                .map(|b| now.saturating_sub(b))
                .unwrap_or(0)
        }

        fn row(name: String, p: &DiskPerf, uptime: u64) -> DiskRow {
            DiskRow {
                name,
                merged_reads: 0,
                merged_writes: 0,
                reads: p.read_count,
                read_sectors: p.bytes_read / 512,
                read_ms: p.read_time / 10_000,
                writes: p.write_count,
                write_sectors: p.bytes_written / 512,
                write_ms: p.write_time / 10_000,
                in_progress: p.queue_depth,
                io_ms: uptime.saturating_sub(p.idle_time) / 10_000,
                weighted_ms: (p.read_time + p.write_time) / 10_000,
            }
        }
    }

    impl Source for WinSource {
        fn sample(&self) -> Sample {
            let mut s = Sample {
                page_kib: (self.page_size / 1024).max(1),
                ..Default::default()
            };
            if let Some(m) = sys::memory_status() {
                s.mem_total = m.total_phys / 1024;
                let avail = m.avail_phys / 1024;
                s.mem_used = s.mem_total.saturating_sub(avail);
                s.mem_active = s.mem_used;
                s.swap_total = m.total_page_file / 1024;
                s.swap_free = m.avail_page_file / 1024;
                s.swap_used = s.swap_total.saturating_sub(s.swap_free);
                let buffers = sys::file_cache_bytes().unwrap_or(0) / 1024;
                let system_cache = sys::performance_info()
                    .map(|p| (p.system_cache as u64).saturating_mul(p.page_size as u64) / 1024)
                    .unwrap_or(0);
                let standby = system_cache.saturating_sub(buffers);
                s.mem_buffers = buffers;
                s.mem_cached = standby;
                s.mem_inactive = standby;
                s.mem_free = avail.saturating_sub(standby);
                // SystemMemoryListInformation: five counters, eight standby
                // lists, eight repurposed counts and the modified subset.
                let word = std::mem::size_of::<usize>();
                if let Some(bytes) = sys::query_system_fixed(80, &[22 * word, 21 * word]) {
                    super::apply_memory_lists(&mut s, &bytes);
                }
            }
            if let Some((reads, writes, switches)) = sys::paging_and_switches() {
                s.pswpin = u64::from(reads);
                s.pswpout = u64::from(writes);
                s.ctx_switches = u64::from(switches);
            }
            for (_, p) in sys::disks() {
                s.pgpgin += p.bytes_read / 1024;
                s.pgpgout += p.bytes_written / 1024;
            }
            let (dpc, intr, count) = sys::processor_dpc_interrupt();
            s.interrupts = count;
            if let Some((idle, kernel, user)) = sys::system_times() {
                const TICK: u64 = 100_000; // 100 ns -> 100 Hz
                s.cpu_user = user / TICK;
                s.cpu_idle = idle / TICK;
                s.cpu_irq = intr / TICK;
                s.cpu_softirq = dpc / TICK;
                s.cpu_system = kernel
                    .saturating_sub(idle)
                    .saturating_sub(intr)
                    .saturating_sub(dpc)
                    / TICK;
            }
            if let Some(table) = sys::snapshot() {
                for p in table.iter().filter(|p| p.pid != 0) {
                    for t in &p.threads {
                        match winproc::thread_state_char(t.state, t.wait_reason) {
                            'R' => s.procs_running += 1,
                            'D' => s.procs_blocked += 1,
                            _ => {}
                        }
                    }
                }
            }
            let now = sys::now_filetime();
            if let Some(boot) = sys::boot_filetime() {
                s.boot_time = winproc::filetime_to_unix(boot).max(0) as u64;
                s.uptime = now.saturating_sub(boot) as f64 / winproc::TICKS_PER_SEC as f64;
            }
            s
        }

        fn disks(&self) -> Vec<DiskRow> {
            let up = self.uptime_100ns();
            sys::disks()
                .into_iter()
                .map(|(n, p)| Self::row(winproc::disk_name(n), &p, up))
                .collect()
        }

        fn queue_time(&self) -> Option<u64> {
            physical_queue_time()
        }

        fn partition_count(&self) -> u64 {
            sys::disks()
                .iter()
                .map(|(n, _)| sys::partitions(*n).len() as u64)
                .sum()
        }

        fn partition(&self, name: &str) -> Option<DiskRow> {
            let up = self.uptime_100ns();
            if let Some((disk, part)) = winproc::parse_disk_name(name) {
                if part == 0 {
                    return sys::disk_perf(disk).map(|p| Self::row(name.to_string(), &p, up));
                }
                let start = sys::partitions(disk)
                    .into_iter()
                    .find(|(n, _)| *n == part)
                    .map(|(_, s)| s)?;
                let vol = sys::volumes()
                    .into_iter()
                    .find(|v| v.extent == Some((disk, start)))?;
                return sys::volume_perf(&vol.guid_path)
                    .map(|p| Self::row(name.to_string(), &p, up));
            }
            // A drive letter: "C:" or "C".
            let letter = name.trim_end_matches(['\\', '/']);
            let letter = letter.strip_suffix(':').unwrap_or(letter);
            if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()) {
                return sys::volume_perf(&format!(r"\\.\{letter}:"))
                    .map(|p| Self::row(name.to_string(), &p, up));
            }
            None
        }

        fn slabs(&self) -> Option<Vec<SlabRow>> {
            let tags = sys::pool_tags()?;
            let page = self.page_size.max(1);
            let mut out = Vec::new();
            for t in tags {
                for (kind, allocs, frees, used) in [
                    ("paged", t.paged_allocs, t.paged_frees, t.paged_used),
                    (
                        "nonpaged",
                        t.nonpaged_allocs,
                        t.nonpaged_frees,
                        t.nonpaged_used,
                    ),
                ] {
                    let active = allocs.saturating_sub(frees);
                    if active == 0 || used == 0 {
                        continue;
                    }
                    out.push(SlabRow {
                        name: format!("{}-{kind}", t.tag),
                        active,
                        total: active,
                        size: used / active,
                        pages: used.div_ceil(page),
                    });
                }
            }
            Some(out)
        }

        fn forks(&self) -> u64 {
            sys::current_process()
                .and_then(|p| sys::sequence_number(&p))
                .unwrap_or(0)
        }

        fn sleep(&self, secs: u64) {
            std::thread::sleep(std::time::Duration::from_secs(secs));
        }

        fn now(&self) -> i64 {
            winproc::filetime_to_unix(sys::now_filetime())
        }
    }
}

#[cfg(test)]
mod tests;
