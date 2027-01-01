use super::*;
use winux_core::test_support::MemIo;

fn run(args: &[&str]) -> (u32, String, String) {
    let mut io = MemIo::new("");
    let sc = winux_core::test_support::ScratchCtx::new("top");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = top_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

/// A small canned snapshot so the renderer's bytes are deterministic.
fn snap() -> Snapshot {
    Snapshot {
        cpu: CpuLine {
            user: 10.0,
            sys: 4.0,
            idle: 86.0,
        },
        per_cpu: Vec::new(),
        memory: MemoryInfo {
            total_phys: 8 * 1024 * 1024 * 1024,
            avail_phys: 2 * 1024 * 1024 * 1024,
            total_page: 4 * 1024 * 1024 * 1024,
            avail_page: 1024 * 1024 * 1024,
        },
        total_procs: 3,
        running_procs: 1,
        uptime_ms: (2 * 86_400 + 3 * 3_600 + 4 * 60) * 1000,
        load_average: [0.10, 0.20, 0.30],
        procs: vec![
            ProcRow {
                pid: 100,
                name: "b.exe".to_string(),
                command_line: "b.exe --x".to_string(),
                user: "cmx".to_string(),
                cpu_percent: 5.0,
                virt_bytes: 1024 * 1024,
                res_bytes: 512 * 1024,
                total_cpu_ticks: 10_000_000 * 61,
                thread_count: 3,
                priority_class: 0x0000_0020,
            },
            ProcRow {
                pid: 50,
                name: "a.exe".to_string(),
                command_line: "a.exe".to_string(),
                user: "cmx".to_string(),
                cpu_percent: 90.0,
                virt_bytes: 2 * 1024 * 1024,
                res_bytes: 1024 * 1024,
                total_cpu_ticks: 10_000_000 * 125,
                thread_count: 2,
                priority_class: 0x0000_0100,
            },
            ProcRow {
                pid: 7,
                name: "c.exe".to_string(),
                command_line: "c.exe".to_string(),
                user: "other".to_string(),
                cpu_percent: 0.05,
                virt_bytes: 0,
                res_bytes: 0,
                total_cpu_ticks: 0,
                thread_count: 1,
                priority_class: 0x0000_0040,
            },
        ],
    }
}

fn clock() -> Clock {
    Clock {
        hour: 1,
        minute: 2,
        second: 3,
    }
}

/// The batch header: five summary lines, two blank lines, one task
/// header. This is the row shape every `-b` gate case pins.
#[test]
fn batch_header_shape() {
    let cfg = Config {
        batch_mode: true,
        max_iterations: Some(1),
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let lines: Vec<&str> = out.split('\n').collect();
    assert_eq!(
        lines[0],
        "top - 01:02:03 up 2 days, 3:04,  1 user,  load average: 0.10, 0.20, 0.30"
    );
    assert_eq!(
        lines[1],
        "Tasks:    3 total,      1 running,    2 sleeping,   0 stopped,   0 zombie"
    );
    assert!(lines[2].starts_with("%Cpu(s): "));
    assert_eq!(
        lines[3],
        "MiB Mem :   8192.0 total,   2048.0 free,   6144.0 used,      0.0 cache"
    );
    assert_eq!(
        lines[4],
        "MiB Swap:   4096.0 total,   1024.0 free,   3072.0 used. 2048.0 avail Mem"
    );
    assert_eq!(lines[5], "");
    assert_eq!(lines[6], "");
    assert_eq!(
        lines[7],
        "  PID USER      PR  NI    VIRT    RES    SHR S  %CPU  %MEM   TIME+       COMMAND"
    );
}

/// Default sort is %CPU descending; -o PID ascends; `-o -PID` reverses.
#[test]
fn sort_orders() {
    let cfg = Config {
        batch_mode: true,
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let pids: Vec<&str> = out
        .lines()
        .skip(8)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(pids, vec!["50", "100", "7"], "%CPU descends");

    let cfg = Config {
        batch_mode: true,
        sort_field: SortField::Pid,
        sort_descending: SortField::Pid.natural_descending(),
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let pids: Vec<&str> = out
        .lines()
        .skip(8)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(pids, vec!["7", "50", "100"], "PID ascends (natural)");

    let cfg = Config {
        batch_mode: true,
        sort_field: SortField::Pid,
        sort_descending: !SortField::Pid.natural_descending(),
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let pids: Vec<&str> = out
        .lines()
        .skip(8)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(pids, vec!["100", "50", "7"], "-PID reverses");
}

/// `-p` and `-u` filter; `-i` drops idle rows; `--rows` caps the count.
#[test]
fn filters_and_row_limit() {
    let cfg = Config {
        batch_mode: true,
        pid_filter: vec![100],
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let rows: Vec<&str> = out
        .lines()
        .skip(8)
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains("b.exe"));

    let cfg = Config {
        batch_mode: true,
        user_filter: Some("other".to_string()),
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let rows: Vec<&str> = out
        .lines()
        .skip(8)
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains("c.exe"));

    let cfg = Config {
        batch_mode: true,
        ignore_idle: true,
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let rows: Vec<&str> = out
        .lines()
        .skip(8)
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(rows.len(), 2, "-i drops the 0.05%% row");

    let cfg = Config {
        batch_mode: true,
        rows: 2,
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let rows: Vec<&str> = out
        .lines()
        .skip(8)
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(rows.len(), 2);
}

/// The exact column widths of one task row, which is what a layout bug
/// would break.
#[test]
fn task_row_columns() {
    let row = &snap().procs[1]; // pid 50, RT, 90.0
    let line = render_row(row, 8 * 1024 * 1024 * 1024, 1);
    assert_eq!(
        line,
        "   50 cmx       RT   0     2.0    1.0    0.0 S  90.0   0.0   0:20:50.00  "
    );
}

/// The WHOLE frame, byte for byte over a fixed Snapshot.
///
/// This is the measurement that matters for a TUI: the gate cannot compare
/// live numbers, so if nothing pins the exact frame text then a
/// column-width or header-spacing regression would land unnoticed. The
/// per-line tests above would each still pass if a column moved by one
/// space in a line they do not cover.
#[test]
fn whole_frame_is_byte_golden() {
    let cfg = Config {
        batch_mode: true,
        max_iterations: Some(1),
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    // The bytes below are the engine's own output over the fixed Snapshot
    // above; every column width, the two blank separator lines and the
    // task-header spacing are therefore pinned exactly.
    let expected = "\
top - 01:02:03 up 2 days, 3:04,  1 user,  load average: 0.10, 0.20, 0.30
Tasks:    3 total,      1 running,    2 sleeping,   0 stopped,   0 zombie
%Cpu(s):   6.0 us,   0.8 sy,   0.0 ni,  90.0 id,   0.0 wa,   0.0 hi,   0.0 si,   0.0 st
MiB Mem :   8192.0 total,   2048.0 free,   6144.0 used,      0.0 cache
MiB Swap:   4096.0 total,   1024.0 free,   3072.0 used. 2048.0 avail Mem


  PID USER      PR  NI    VIRT    RES    SHR S  %CPU  %MEM   TIME+       COMMAND
   50 cmx       RT   0     2.0    1.0    0.0 S  90.0   0.0   0:20:50.00  a.exe
  100 cmx       NO   0     1.0    0.5    0.0 S   5.0   0.0   0:10:10.00  b.exe
    7 other     ID   0     0.0    0.0    0.0 S   0.1   0.0   0:00:00.00  c.exe
";
    assert_eq!(out, expected, "the batch frame must be byte-identical");
}

/// The production sampler must fill the per-processor data itself;
/// renderer pinning cannot catch an empty product-path vector.
#[cfg(windows)]
#[test]
fn windows_sampler_collects_per_cpu_lines() {
    let mut sampler = WinSampler::default();
    let snap = sampler.sample(&[]);
    assert_eq!(snap.per_cpu.len(), processor_count());
    assert!(!snap.per_cpu.is_empty());
}

/// `-1` swaps the aggregate CPU line for one line per processor.
#[test]
fn per_cpu_lines() {
    let mut s = snap();
    s.per_cpu = vec![
        CpuLine {
            user: 10.0,
            sys: 5.0,
            idle: 85.0,
        },
        CpuLine {
            user: 20.0,
            sys: 6.0,
            idle: 74.0,
        },
    ];
    let cfg = Config::default();
    let out = render_summary(&s, &cfg, clock());
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[2].starts_with("%Cpu0 : "));
    assert!(lines[3].starts_with("%Cpu1 : "));
    assert!(!out.contains("%Cpu(s)"));
}

/// `-E`/`-e` choose the summary and task memory units independently.
#[test]
fn memory_scales() {
    let cfg = Config {
        summary_scale: 0,
        task_scale: 2,
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    assert!(out.contains("KiB Mem : "));
    assert!(out.contains("KiB Swap: "));
    // The VIRT column is 1.0 KiB at scale 2 (GiB) for 1 MiB of VIRT.
    assert!(out.lines().skip(8).any(|l| l.contains("     0.0")));
}

/// `-c` shows the command line instead of the process name.
#[test]
fn cmdline_toggle() {
    let cfg = Config {
        batch_mode: true,
        show_full_command: true,
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    assert!(out.contains("b.exe --x"));
    let cfg = Config {
        batch_mode: true,
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    assert!(out.contains("b.exe"));
    assert!(!out.contains("b.exe --x"));
}

/// `-H` widens the header and adds the THREADS column.
#[test]
fn threads_header() {
    let cfg = Config {
        batch_mode: true,
        show_threads: true,
        ..Config::default()
    };
    let out = render_frame(&snap(), &cfg, clock(), 200);
    let header = out.lines().nth(7).unwrap();
    assert!(header.contains("THREADS"));
    assert!(header.contains("COMMAND"));
}

/// `--width` bounds the command column only: the fixed numeric prefix
/// stays intact, exactly as the 1.x renderer clamped `remainingWidth`
/// rather than the whole line. When the prefix alone already exceeds the
/// width there is no room and the name is printed whole (the product's
/// `remainingWidth > 0` guard has the same effect).
#[test]
fn width_truncation() {
    let mut s = snap();
    s.procs[1].name = "averyverylongcommandname.exe".to_string();
    s.procs[1].command_line.clear();
    let cfg = Config {
        batch_mode: true,
        sort_field: SortField::Pid,
        ..Config::default()
    };

    // The fixed prefix of one row, so the chosen widths are meaningful.
    let prefix = render_row(&s.procs[1], s.memory.total_phys, cfg.task_scale)
        .chars()
        .count();
    assert!(prefix > 40);

    // No room at all: the whole name is printed.
    let out = render_frame(&s, &cfg, clock(), 40);
    let row = out
        .lines()
        .skip(8)
        .find(|l| l.trim_start().starts_with("50"))
        .expect("pid 50 row");
    assert!(row.ends_with("averyverylongcommandname.exe"));

    // The budget is `width - (prefix + 1)`, so a prefix+1 width leaves
    // nothing and prefix+4 leaves three columns.
    let out = render_frame(&s, &cfg, clock(), prefix + 4);
    let row = out
        .lines()
        .skip(8)
        .find(|l| l.trim_start().starts_with("50"))
        .expect("pid 50 row");
    assert!(row.ends_with("ave"), "clipped to the width budget: {row:?}");
    assert!(!row.contains("averyverylongcommandname.exe"));
}

/// The `-O` field list, in the order `-o` validates against.
#[test]
fn list_fields() {
    let (rc, out, err) = run(&["-O"]);
    assert_eq!(rc, 0);
    assert_eq!(err, "");
    assert_eq!(
        out,
        "PID\nUSER\nPR\nNI\nVIRT\nRES\nSHR\nS\n%CPU\n%MEM\nTIME+\nCOMMAND\n"
    );
}

/// Version and help are the library's own text (the product brands its
/// own). `-v` is the historical alias.
#[test]
fn version_and_help() {
    let (rc, out, _) = run(&["-V"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "top (WinuxCmd) 0.1.0\nCopyright (c) 2026 WinuxCmd\n");
    let (rc, out, _) = run(&["-v"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "top (WinuxCmd) 0.1.0\nCopyright (c) 2026 WinuxCmd\n");
    let (rc, out, _) = run(&["--version"]);
    assert_eq!(rc, 0);
    assert!(out.contains("top (WinuxCmd) 0.1.0"));
    let (rc, out, _) = run(&["--help"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("Usage: top [options]\n"));
    assert!(out.ends_with("For more details see top(1).\n"));
}

/// Argument-parse rules, each pinned: `-w` is attached-only, `-d` takes a
/// fraction, `-o` accepts a +/- prefix, `-p` splits on commas.
#[test]
fn argument_grammar() {
    let mut out = Vec::new();
    let cfg = match parse(&[OsString::from("-w"), OsString::from("40")], &mut out).unwrap() {
        Action::Run(c) => c,
        _ => panic!("expected Run"),
    };
    assert_eq!(cfg.output_width, 0, "-w does not consume a separate word");

    let mut out = Vec::new();
    let cfg = match parse(&[OsString::from("-w40")], &mut out).unwrap() {
        Action::Run(c) => c,
        _ => panic!("expected Run"),
    };
    assert_eq!(cfg.output_width, 40);

    let mut out = Vec::new();
    let cfg = match parse(&[OsString::from("-d"), OsString::from("1.5")], &mut out).unwrap() {
        Action::Run(c) => c,
        _ => panic!("expected Run"),
    };
    assert!((cfg.delay - 1.5).abs() < f64::EPSILON);

    // The `+`/`-` prefix rides the VALUE, so it needs the separate-word
    // spelling: `-o-PID` would be read as a cluster (`-o -P -I -D`) by
    // any getopt-shaped parser, this one and the product's included.
    let mut out = Vec::new();
    let cfg = match parse(&[OsString::from("-o"), OsString::from("-PID")], &mut out).unwrap() {
        Action::Run(c) => c,
        _ => panic!("expected Run"),
    };
    assert_eq!(cfg.sort_field, SortField::Pid);
    assert!(
        cfg.sort_descending,
        "-PID reverses PID's ascending natural order"
    );

    // Same cluster caveat as `-o`: the comma list needs its own word,
    // because `-p1,2,3` would be scanned as further option characters.
    let mut out = Vec::new();
    let cfg = match parse(&[OsString::from("-p"), OsString::from("1,2,3")], &mut out).unwrap() {
        Action::Run(c) => c,
        _ => panic!("expected Run"),
    };
    assert_eq!(cfg.pid_filter, vec![1, 2, 3]);
}

/// Cluster scanning: a value-taking option ends the cluster, so `-w40`
/// is width 40 and `-bn1` is batch + one iteration — while `-w 40`
/// leaves 40 as an operand. Each of these was a real bug (`-w40` was
/// scanned as `-w` `-4` `-0` and rejected).
#[test]
fn cluster_scanning() {
    let cases: &[(&[&str], usize, Option<u32>)] = &[
        (&["-w40"], 40, None),
        (&["-w", "40"], 0, None),
        (&["-bn1"], 0, Some(1)),
        (&["-bp", "0"], 0, None),
        (&["-E", "k"], 0, None),
        (&["-Ek"], 0, None),
    ];
    for (args, width, iters) in cases {
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let mut out = Vec::new();
        let cfg = match parse(&owned, &mut out).expect("parses") {
            Action::Run(c) => c,
            _ => panic!("expected Run for {args:?}"),
        };
        assert_eq!(cfg.output_width, *width, "width for {args:?}");
        assert_eq!(cfg.max_iterations, *iters, "iterations for {args:?}");
    }
}

/// The diagnostics the gate's `exit` rows compare, byte for byte.
#[test]
fn argument_diagnostics() {
    let (rc, out, err) = run(&["--bogus"]);
    assert_eq!(rc, 1);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "top: unrecognized option '--bogus'\nTry 'top --help' for more information.\n"
    );

    let (rc, _, err) = run(&["-d", "abc"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "top: invalid delay: 'abc'\n");

    let (rc, _, err) = run(&["-p", "abc"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "top: invalid pid: 'abc'\n");

    let (rc, _, err) = run(&["-o", "BOGUS"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "top: unknown field 'BOGUS'\n");

    let (rc, _, err) = run(&["-E", "x"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "top: invalid memory scale: 'x'\n");

    let (rc, _, err) = run(&["-n", "abc"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "top: invalid argument 'abc' for '-n'\n");

    let (rc, _, err) = run(&["-u", "a", "-p", "1"]);
    assert_eq!(rc, 1);
    assert_eq!(
        err,
        "top: conflicting process selection options: -p with -u/-U\n"
    );
}

/// `-n 0` is REJECTED, not a silent no-op. procps top.c:4331-4334 gates on
/// `mkfloat(cp, &tmp, 1)` plus `1.0 > tmp`, so GNU exits 1 with
/// "bad iterations argument '0'". The port used to accept it and print
/// nothing, which the gate caught once the row stopped being `win`.
#[test]
fn zero_iterations_rejected() {
    let cases: [&[&str]; 2] = [&["-b", "-n", "0"], &["-n", "0"]];
    for args in cases {
        let (rc, out, err) = run(&args);
        assert_eq!(rc, 1, "rc for {args:?}");
        assert_eq!(out, "", "stdout for {args:?}");
        assert_eq!(err, "top: invalid argument '0' for '-n'\n");
    }
    // A positive count still runs.
    let (rc, _, _) = run(&["-b", "-n", "1", "--rows", "1"]);
    assert_eq!(rc, 0);
}

/// Every batch frame is exactly one header block: `-b -n 1` cannot emit a
/// second frame, and the frame always ends with a newline.
#[test]
fn single_batch_frame() {
    let (rc, out, _) = run(&["-b", "-n", "1", "--rows", "1"]);
    assert_eq!(rc, 0);
    assert!(out.ends_with('\n'));
    assert_eq!(out.matches("Tasks:").count(), 1);
    assert_eq!(out.matches("top - ").count(), 1);
    assert!(out.contains("%Cpu(s)"));
}

/// The exact product path the C++ test exercises: `-1` must not receive
/// an empty per-processor vector from the Windows sampler.
#[cfg(windows)]
#[test]
fn single_cpu_batch_frame_uses_product_sampler() {
    let (rc, out, _) = run(&["-b", "-n", "1", "-1", "--rows", "1"]);
    assert_eq!(rc, 0);
    assert!(out.contains("%Cpu0"));
    assert!(!out.contains("%Cpu(s)"));
    assert_eq!(out.matches("%Cpu").count(), processor_count());
}
