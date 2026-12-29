//! vmstat unit tests over a scripted counter source (no sleeping, no live
//! counters).

use super::*;
use std::cell::RefCell;
use winux_core::test_support::{os, MemIo, ScratchCtx};

/// 2026-11-30T12:00:00Z.
const NOW: i64 = 1_796_040_000;

fn s0() -> Sample {
    Sample {
        procs_running: 3,
        procs_blocked: 1,
        mem_total: 16_000_000,
        mem_used: 6_000_000,
        mem_free: 2048,
        mem_buffers: 512,
        mem_cached: 4096,
        mem_active: 6_000_000,
        mem_inactive: 4096,
        swap_total: 20_000_000,
        swap_used: 1024,
        swap_free: 19_998_976,
        pswpin: 100,
        pswpout: 50,
        pgpgin: 3600,
        pgpgout: 7200,
        interrupts: 36_000,
        ctx_switches: 72_000,
        cpu_user: 100,
        cpu_system: 50,
        cpu_idle: 800,
        cpu_irq: 25,
        cpu_softirq: 25,
        boot_time: (NOW - 3600) as u64,
        uptime: 3600.0,
        page_kib: 4,
        ..Default::default()
    }
}

/// s0 advanced by one second of activity.
fn s1() -> Sample {
    let mut s = s0();
    s.pswpin += 250;
    s.pgpgin += 2048;
    s.interrupts += 100;
    s.ctx_switches += 500;
    s.cpu_user += 50;
    s.cpu_system += 20;
    s.cpu_irq += 5;
    s.cpu_softirq += 5;
    s.cpu_idle += 20;
    s
}

struct Fake {
    queue: Option<u64>,
    samples: RefCell<Vec<Sample>>,
    sleeps: RefCell<Vec<u64>>,
    slabs: Option<Vec<SlabRow>>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            queue: None,
            samples: RefCell::new(vec![s0(), s1()]),
            sleeps: RefCell::new(Vec::new()),
            slabs: Some(vec![
                SlabRow {
                    name: "Ntfx-nonpaged".into(),
                    active: 10,
                    total: 10,
                    size: 128,
                    pages: 1,
                },
                SlabRow {
                    name: "File-paged".into(),
                    active: 3,
                    total: 3,
                    size: 400,
                    pages: 1,
                },
            ]),
        }
    }
}

fn disk(name: &str) -> DiskRow {
    DiskRow {
        name: name.into(),
        reads: 1000,
        read_sectors: 80_000,
        read_ms: 500,
        writes: 2000,
        write_sectors: 160_000,
        write_ms: 900,
        in_progress: 0,
        io_ms: 120_000,
        weighted_ms: 1_400_000,
        ..Default::default()
    }
}

impl Source for Fake {
    fn queue_time(&self) -> Option<u64> {
        self.queue
    }
    fn sample(&self) -> Sample {
        let mut v = self.samples.borrow_mut();
        if v.len() > 1 {
            v.remove(0)
        } else {
            v[0].clone()
        }
    }
    fn disks(&self) -> Vec<DiskRow> {
        vec![disk("sda"), disk("sdb")]
    }
    fn partition_count(&self) -> u64 {
        5
    }
    fn partition(&self, name: &str) -> Option<DiskRow> {
        (name == "sda1" || name == "C:").then(|| disk(name))
    }
    fn slabs(&self) -> Option<Vec<SlabRow>> {
        self.slabs.clone()
    }
    fn forks(&self) -> u64 {
        4242
    }
    fn sleep(&self, secs: u64) {
        self.sleeps.borrow_mut().push(secs);
    }
    fn now(&self) -> i64 {
        NOW
    }
}

fn run_with(src: &Fake, args: &[&str]) -> (u32, String, String) {
    let mut sb = ScratchCtx::new("vmstat");
    sb.env.set("TZ", "UTC0");
    let ctx = sb.ctx();
    let mut h = MemIo::new("");
    let rc = {
        let mut io = h.split();
        vmstat_run(&os(args), &mut io, &ctx, src).unwrap()
    };
    (rc, h.out(), h.err())
}

fn run(args: &[&str]) -> (u32, String, String) {
    run_with(&Fake::new(), args)
}

const HEAD1: &str =
    "procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------";
const HEAD2: &str =
    " r  b   swpd   free   buff  cache   si   so    bi    bo   in   cs us sy id wa st gu";

#[test]
fn default_report_is_the_since_boot_row() {
    let (rc, out, err) = run(&[]);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(
        out,
        format!(
            "{HEAD1}\n{HEAD2}\n \
             3  1   1024   2048    512   4096    0    0     1     2   10   72 10 10 80  0  0  0\n"
        )
    );
}

#[test]
fn delay_rows_are_per_second_deltas() {
    let f = Fake::new();
    let (rc, out, _) = run_with(&f, &["1", "2"]);
    assert_eq!(rc, 0);
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l.len(), 4);
    // si: 250 pages * 4 KiB; bi: 2048 KiB; in 100; cs 500; cpu 50/30/20
    assert_eq!(
        l[3],
        " 3  1   1024   2048    512   4096 1000    0  2048     0  100  500 50 30 20  0  0  0"
    );
    assert_eq!(*f.sleeps.borrow(), vec![1]);
}

#[test]
fn no_first_skips_the_boot_row() {
    let f = Fake::new();
    let (_, out, _) = run_with(&f, &["-y", "1", "2"]);
    assert_eq!(out.lines().count(), 4);
    assert_eq!(*f.sleeps.borrow(), vec![1, 1]);
}

#[test]
fn headers_repeat_per_screen_unless_one_header() {
    let (_, out, _) = run(&["1", "25"]);
    assert_eq!(out.lines().filter(|l| l.starts_with("procs")).count(), 2);
    let (_, out, _) = run(&["-n", "1", "25"]);
    assert_eq!(out.lines().filter(|l| l.starts_with("procs")).count(), 1);
}

#[test]
fn active_and_wide_headers() {
    let (_, out, _) = run(&["-a"]);
    assert!(out.contains("  swpd   free  inact active   si"), "{out}");
    // inact = standby (4096), active = in use (6000000)
    assert!(out.contains("   4096 6000000"), "{out}");
    let (_, out, _) = run(&["-w"]);
    assert!(
        out.starts_with("--procs-- -----------------------memory----------------------"),
        "{out}"
    );
    assert!(
        out.contains("   r    b         swpd         free         buff        cache"),
        "{out}"
    );
}

#[test]
fn timestamps_use_the_local_zone() {
    let (_, out, _) = run(&["-t"]);
    let l: Vec<&str> = out.lines().collect();
    assert!(l[0].ends_with(" -----timestamp-----"), "{out}");
    assert!(l[1].ends_with("                 UTC"), "{out}");
    assert!(l[2].ends_with(" 2026-11-30 12:00:00"), "{out}");
}

#[test]
fn stats_summary() {
    let (rc, out, _) = run(&["-s"]);
    assert_eq!(rc, 0);
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l.len(), 28);
    assert_eq!(l[0], "     16000000 K total memory");
    assert_eq!(l[5], "          512 K buffer memory");
    assert_eq!(l[15], "           25 IRQ cpu ticks");
    assert_eq!(l[20], "         3600 K paged in");
    assert_eq!(l[22], "          100 pages swapped in");
    assert_eq!(l[26], format!("   {:10} boot time", NOW - 3600));
    assert_eq!(l[27], "         4242 forks");
    let (_, out, _) = run(&["-s", "-S", "M"]);
    assert!(out.starts_with("        15625 M total memory\n"), "{out}");
}

#[test]
fn forks_prints_one_line() {
    let (rc, out, _) = run(&["-f"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "         4242 forks\n");
    // -f acts as soon as getopt returns it: a later bad option is unseen
    let (rc, out, err) = run(&["-f", "-x"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "         4242 forks\n");
    assert!(err.is_empty());
}

#[test]
fn bad_unit_and_delay_diagnostics() {
    let (rc, _, err) = run(&["-S", "x"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "vmstat: -S requires k, K, m or M (default is KiB)\n");
    let (rc, _, err) = run(&["0"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "vmstat: delay must be positive integer\n");
    let (rc, _, err) = run(&["abc"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "vmstat: failed to parse argument: 'abc'\n");
    let (rc, _, err) = run(&["99999999999999999999"]);
    assert_eq!(rc, 1);
    assert_eq!(
        err,
        "vmstat: failed to parse argument: '99999999999999999999': Numerical result out of range\n"
    );
    let (rc, _, err) = run(&["4294967296"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "vmstat: too large delay value\n");
}

#[test]
fn conflicts_and_extra_operands_print_usage_to_stderr() {
    for args in [&["-s", "-d"][..], &["1", "2", "3"][..], &["-d", "-D"][..]] {
        let (rc, out, err) = run(args);
        assert_eq!(rc, 1, "{args:?}");
        assert!(out.is_empty());
        assert!(
            err.starts_with("\nUsage:\n vmstat [options] [delay [count]]\n"),
            "{err}"
        );
        assert!(err.ends_with("For more details see vmstat(8).\n"), "{err}");
    }
}

#[test]
fn getopt_diagnostics_precede_usage() {
    let (rc, _, err) = run(&["-x"]);
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("vmstat: invalid option -- 'x'\n\nUsage:"),
        "{err}"
    );
    let (_, _, err) = run(&["--bogus"]);
    assert!(
        err.starts_with("vmstat: unrecognized option '--bogus'\n"),
        "{err}"
    );
    let (_, _, err) = run(&["--dis"]);
    assert!(
        err.starts_with(
            "vmstat: option '--dis' is ambiguous; possibilities: '--disk' '--disk-sum'\n"
        ),
        "{err}"
    );
    let (_, _, err) = run(&["-p"]);
    assert!(
        err.starts_with("vmstat: option requires an argument -- 'p'\n"),
        "{err}"
    );
    // unique abbreviations work
    let (rc, out, _) = run(&["--stat"]);
    assert_eq!(rc, 0);
    assert!(out.contains("total memory"));
}

#[test]
fn help_and_version() {
    for args in [&["-h"][..], &["--help"][..]] {
        let (rc, out, err) = run(args);
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert!(
            out.starts_with("\nUsage:\n vmstat [options] [delay [count]]\n\nOptions:\n"),
            "{out}"
        );
    }
    for args in [&["-V"][..], &["--version"][..]] {
        let (rc, out, _) = run(args);
        assert_eq!(rc, 0);
        assert_eq!(out, "vmstat from procps-ng 4.0.4\n");
    }
}

#[test]
fn disk_table_reprints_its_header_each_update() {
    let f = Fake::new();
    let (rc, out, _) = run_with(&f, &["-d", "1", "2"]);
    assert_eq!(rc, 0);
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l.iter().filter(|x| x.starts_with("disk-")).count(), 2);
    assert_eq!(
        l[2],
        "sda     1000      0   80000     500   2000      0  160000     900      0    120"
    );
    assert_eq!(*f.sleeps.borrow(), vec![1]);
    let (_, out, _) = run(&["-d", "-n"]);
    assert_eq!(out.lines().filter(|x| x.starts_with("disk-")).count(), 1);
}

#[test]
fn disk_summary_uses_busy_and_weighted_times() {
    let (rc, out, _) = run(&["-D"]);
    assert_eq!(rc, 0);
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l[0], "            2 disks");
    assert_eq!(l[1], "            5 partitions");
    assert_eq!(l[11], "          240 milli spent IO");
    assert_eq!(l[12], "         2800 milli weighted IO");
    let mut fake = Fake::new();
    fake.queue = Some(429_999_999);
    let mut summary = String::new();
    disksum_format(&fake, &mut summary);
    assert!(
        summary.ends_with("           42 milli weighted IO\n"),
        "{summary}"
    );
}

#[test]
fn partition_table_and_lookup_failure() {
    let (rc, out, _) = run(&["-p", "/dev/sda1"]);
    assert_eq!(rc, 0);
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(
        l[0],
        "sda1            reads      read sectors      writes  requested writes"
    );
    assert_eq!(
        l[1],
        "                 1000             80000        2000            160000"
    );
    let (rc, out, err) = run(&["-p", "nosuch"]);
    assert_eq!(rc, 1);
    assert!(out.is_empty());
    assert_eq!(err, "vmstat: Disk/Partition nosuch not found\n");
}

#[test]
fn slab_table_sorted_with_header_per_update() {
    let f = Fake::new();
    let (rc, out, _) = run_with(&f, &["-m", "1", "2"]);
    assert_eq!(rc, 0);
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l[0], "Cache                       Num  Total   Size  Pages");
    assert_eq!(l[1], "File-paged                    3      3    400      1");
    assert_eq!(l[2], "Ntfx-nonpaged                10     10    128      1");
    assert_eq!(l.iter().filter(|x| x.starts_with("Cache")).count(), 2);
    let mut none = Fake::new();
    none.slabs = None;
    let (rc, _, err) = run_with(&none, &["-m"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "vmstat: Unable to create slabinfo structure\n");
}

#[test]
fn broken_output_stops_before_the_next_sample() {
    let sb = ScratchCtx::new("vmstat-pipe");
    for args in [
        vec!["1", "2"],
        vec!["-d", "1", "2"],
        vec!["-m", "1", "2"],
        vec!["-p", "sda1", "1", "2"],
    ] {
        let src = Fake::new();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let mut full = &mut [][..];
        io.stdout = &mut full;
        assert!(vmstat_run(&os(&args), &mut io, &sb.ctx(), &src).is_err());
        assert!(src.sleeps.borrow().is_empty(), "{args:?}");
    }
}

#[test]
fn failed_sample_flush_stops_before_sleep() {
    #[derive(Default)]
    struct ClosedPipe(Vec<u8>);
    impl std::io::Write for ClosedPipe {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }
    let sb = ScratchCtx::new("vmstat-flush");
    let fake = Fake::new();
    let mut input = std::io::empty();
    let mut output = ClosedPipe::default();
    let mut err = std::io::sink();
    let mut io = Io::new(&mut input, &mut output, &mut err);
    let args = os(&["1", "2"]);
    assert!(vmstat_run(&args, &mut io, &sb.ctx(), &fake).is_err());
    assert!(!output.0.is_empty());
    assert!(fake.sleeps.borrow().is_empty());
}

#[test]
fn paging_counters_wrap_before_conversion_to_kib() {
    let f = Fake::new();
    {
        let mut samples = f.samples.borrow_mut();
        samples[0].pswpin = u64::from(u32::MAX - 1);
        samples[1].pswpin = 1;
        samples[0].pswpout = u64::from(u32::MAX);
        samples[1].pswpout = 1;
    }
    let (rc, out, err) = run_with(&f, &["1", "2"]);
    assert_eq!(rc, 0, "{err}");
    let fields: Vec<_> = out.lines().last().unwrap().split_whitespace().collect();
    assert_eq!(&fields[6..8], &["12", "8"]);
}

#[test]
fn memory_lists_exclude_modified_pages_and_repurposed_counts() {
    let mut sample = Sample {
        mem_total: 400,
        mem_used: 340,
        page_kib: 4,
        ..Default::default()
    };
    let mut words = [0usize; 22];
    words[..6].copy_from_slice(&[1, 2, 3, 4, 0, 12]);
    words[13] = 1000;
    let bytes = words
        .into_iter()
        .flat_map(usize::to_ne_bytes)
        .collect::<Vec<_>>();
    apply_memory_lists(&mut sample, &bytes);
    assert_eq!(
        (sample.mem_free, sample.mem_inactive, sample.mem_active),
        (12, 48, 312)
    );
    apply_memory_lists(&mut sample, &bytes[..8]);
    assert_eq!(sample.mem_active, 312);
}

#[test]
fn procfs_distinguishes_swap_block_io_guest_and_merged_requests() {
    let sc = ScratchCtx::new("vmstat-proc");
    let put = |name: &str, text: &str| std::fs::write(sc.path(name), text).unwrap();
    put("stat", "cpu 30 5 20 30 10 0 0 5 7 3\nprocesses 1234\n");
    put("uptime", "10 0");
    put("vmstat", "pgpgin 120\npgpgout 340\npswpin 5\npswpout 10\n");
    put(
        "diskstats",
        "8 0 sda 1 17 3 4 5 23 7 8 9 10 11\n8 1 sda1 1 2 3 4 5 6 7 8 9 10 11\n",
    );
    let source = procfs::Procfs(sc.dir.clone());
    assert_eq!(source.partition_count(), 1);
    assert_eq!(source.forks(), 1234);
    let mut summary = String::new();
    disksum_format(&source, &mut summary);
    assert!(summary.contains("17 merged reads") && summary.contains("23 merged writes"));
    let f = Fake::new();
    let s = source.sample();
    *f.samples.borrow_mut() = vec![
        Sample {
            uptime: 1.,
            page_kib: 4,
            ..Default::default()
        },
        s.clone(),
    ];
    let (_, out, _) = run_with(&f, &["1", "2"]);
    assert!(
        out.lines().last().unwrap().ends_with("25 20 30 10  5 10"),
        "{out}"
    );
    *f.samples.borrow_mut() = vec![s];
    let (_, out, _) = run_with(&f, &[]);
    let row: Vec<_> = out.lines().last().unwrap().split_whitespace().collect();
    assert_eq!(&row[6..10], ["2", "4", "12", "34"]);
    assert_eq!(&row[12..], ["25", "20", "30", "10", "5", "10"]);
}

#[test]
fn procfs_requires_only_the_files_used_by_the_report() {
    let mut sc = ScratchCtx::new("vmstat-partial");
    sc.env.set("WINUX_VMSTAT_PROCFS", &sc.dir.to_string_lossy());
    let invoke = |args: &[&str]| {
        let mut h = MemIo::new("");
        let rc = vmstat_cmd(&os(args), &mut h.split(), &sc.ctx()).unwrap();
        (rc, h.out(), h.err())
    };
    assert_eq!(invoke(&["--version"]).0, 0);
    assert_eq!(invoke(&["--help"]).0, 0);
    assert_eq!(invoke(&["-f"]).0, 1);
    std::fs::write(sc.path("stat"), "processes 42\n").unwrap();
    assert_eq!(invoke(&["-f"]).1.trim(), "42 forks");
    for args in [&[][..], &["-s"], &["-d"], &["-D"]] {
        let (rc, out, err) = invoke(args);
        assert_eq!(rc, 1);
        assert!(out.is_empty() && !err.is_empty());
    }
}
