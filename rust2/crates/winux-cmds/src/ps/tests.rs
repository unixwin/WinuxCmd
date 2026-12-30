//! `ps` unit tests over a synthetic process table (no live system access).

use super::model::{comm_of_image, ProcRec, Snapshot, SysInfo, Task};
use super::*;
use crate::winproc::{FILETIME_UNIX_EPOCH, TICKS_PER_SEC};
use winux_core::test_support::{os, MemIo, ScratchCtx};

/// 2026-11-30T12:00:00Z.
const NOW: u64 = 1_796_040_000;
const UID: u32 = 197_609;

fn ft(epoch: u64) -> u64 {
    FILETIME_UNIX_EPOCH + epoch * TICKS_PER_SEC
}

fn task(pid: u32, ppid: u32, comm: &str, uid: u32, tty: u32) -> Task {
    Task {
        tgid: pid,
        tid: pid,
        ppid,
        pgid: pid,
        sid: pid,
        tpgid: -1,
        tty,
        tty_name: if tty == 7000 {
            "pts/0".into()
        } else if tty == 7100 {
            "pts/1".into()
        } else {
            "?".into()
        },
        state: 'S',
        nice: 0,
        priority: 20,
        sched: 0,
        rtprio: 0,
        nlwp: 1,
        uid,
        user: if uid == UID {
            "cmx".into()
        } else if uid == 18 {
            "SYSTEM".into()
        } else {
            "?".into()
        },
        gid: 197_121,
        group: "None".into(),
        supgids: String::new(),
        supgroups: String::new(),
        flags: 0,
        comm: comm.into(),
        cmdline: comm.into(),
        exe: format!(r"C:\bin\{comm}.exe"),
        environ: String::new(),
        start: ft(NOW - 600),
        cpu: 0,
        vsz_kib: 10_000,
        rss_kib: 4_000,
        uss_kib: 2_000,
        private_kib: 3_000,
        min_flt: 100,
        maj_flt: 5,
        read_bytes: 0,
        write_bytes: 0,
        read_ops: 0,
        write_ops: 0,
        wchan: "UserRequest".into(),
    }
}

fn rec(t: Task) -> ProcRec {
    ProcRec {
        task: t,
        threads: Vec::new(),
    }
}

fn snap() -> Snapshot {
    let mut system = task(4, 0, "System", 18, 0);
    system.cmdline = String::new();
    system.start = ft(NOW - 2 * 86_400);
    system.state = 'R';
    system.wchan = "-".into();
    system.nlwp = 200;

    let explorer = task(1000, 900, "explorer", UID, 0);
    let mut term = task(1500, 1000, "WindowsTerminal", UID, 0);
    term.sid = 1000;
    explorer_is_leader(&mut term);

    let mut bash = task(2000, 1500, "bash", UID, 7000);
    bash.cmdline = "/usr/bin/bash --login".into();
    bash.cpu = TICKS_PER_SEC;
    bash.start = ft(NOW - 100);
    bash.rss_kib = 167_773; // 1.0% of 16 GiB
    let mut bash_rec = rec(bash.clone());
    let mut t1 = bash.clone();
    t1.tid = 2004;
    t1.state = 'R';
    t1.wchan = "-".into();
    let mut t2 = bash;
    t2.tid = 2008;
    bash_rec.task.nlwp = 2;
    bash_rec.threads = vec![t1, t2];

    let mut ps = task(2100, 2000, "ps", UID, 7000);
    ps.sid = 2000;
    ps.pgid = 2100;
    ps.state = 'R';
    ps.wchan = "-".into();

    let mut vim = task(2200, 2000, "vim", UID, 7000);
    vim.sid = 2000;
    vim.nice = 10;
    vim.priority = 30;
    vim.cpu = 125 * TICKS_PER_SEC;
    vim.nlwp = 3;
    vim.cmdline = "vim notes.txt".into();

    let mut zombie = task(2300, 2000, "defunct", UID, 0);
    zombie.state = 'Z';
    zombie.nlwp = 0;

    let mut sshd = task(3000, 4, "sshd", 18, 0);
    sshd.start = ft(NOW - 3 * 86_400);
    sshd.flags = 4;

    Snapshot {
        procs: vec![
            rec(system),
            rec(explorer),
            rec(term),
            bash_rec,
            rec(ps),
            rec(vim),
            rec(zombie),
            rec(sshd),
        ],
        sys: SysInfo {
            self_uid: UID,
            self_tty: 7000,
            now: ft(NOW),
            mem_total_kib: 16_777_216,
            page_size: 4096,
        },
        ttys: vec![("pts/0".into(), 7000), ("pts/1".into(), 7100)],
    }
}

fn explorer_is_leader(_t: &mut Task) {}

fn account(name: &str) -> Option<u32> {
    match name {
        "cmx" => Some(UID),
        "SYSTEM" => Some(18),
        "None" => Some(197_121),
        _ => None,
    }
}

fn run_env(args: &[&str], env: &[(&str, &str)]) -> (u32, String, String) {
    let mut sb = ScratchCtx::new("ps");
    sb.env.set("TZ", "UTC0");
    for (k, v) in env {
        sb.env.set(k, v);
    }
    let ctx = sb.ctx();
    let mut h = MemIo::new("");
    let rc = {
        let mut io = h.split();
        ps_run(&os(args), &mut io, &ctx, &|_| Some(snap()), &account).unwrap()
    };
    (rc, h.out(), h.err())
}

fn run(args: &[&str]) -> (u32, String, String) {
    run_env(args, &[])
}

fn lines(s: &str) -> Vec<&str> {
    s.lines().collect()
}

// ---- default face (#1965 item 2) and selection (items 12, 15) ----------

#[test]
fn default_is_pid_tty_time_cmd_for_same_user_and_console() {
    let (rc, out, err) = run(&[]);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(
        out,
        "    PID TTY          TIME CMD\n\
         \x20  2000 pts/0    00:00:01 bash\n\
         \x20  2100 pts/0    00:00:00 ps\n\
         \x20  2200 pts/0    00:02:05 vim\n"
    );
}

#[test]
fn dash_e_selects_every_process_in_pid_order() {
    let (rc, out, _) = run(&["-e", "-o", "pid="]);
    assert_eq!(rc, 0);
    let pids: Vec<u32> = out.lines().map(|l| l.trim().parse().unwrap()).collect();
    assert_eq!(pids, vec![4, 1000, 1500, 2000, 2100, 2200, 2300, 3000]);
}

#[test]
fn unix_a_is_all_with_tty_except_session_leaders() {
    // bash (2000) leads its console session; ps and vim are on a tty.
    let (_, out, _) = run(&["-a", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["   2100", "   2200"]);
}

#[test]
fn bsd_a_includes_session_leaders_and_x_adds_ttyless() {
    let (_, out, _) = run(&["a", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["   2000", "   2100", "   2200"]);
    // a + x (+ the implicit g) is every process
    let (_, all, _) = run(&["ax", "-o", "pid="]);
    assert_eq!(all.lines().count(), 8);
}

#[test]
fn bsd_x_lists_own_processes_with_and_without_tty() {
    let (_, out, _) = run(&["x", "-o", "pid="]);
    assert_eq!(
        lines(&out),
        vec!["   1000", "   1500", "   2000", "   2100", "   2200", "   2300"]
    );
}

#[test]
fn dash_ax_retries_as_bsd() {
    // -a parses as SysV, -x needs a personality: the BSD retry reads "-ax"
    // as BSD a + x.
    let (rc, out, _) = run(&["-ax", "-o", "pid="]);
    assert_eq!(rc, 0);
    assert_eq!(out.lines().count(), 8);
}

#[test]
fn bsd_pid_operand_accepts_following_options() {
    // getopt permutes options around operands: a bare PID list followed by
    // a long option must not parse the option as another PID (the C++
    // ps_bsd_pid_operand test uses exactly this order).
    let (rc, out, err) = run(&["2000", "--no-headers"]);
    assert_eq!(rc, 0, "{err}");
    assert!(out.contains("2000"), "{out}");
    assert!(!out.contains("PID"), "{out}");
    // A -PGRP operand still takes its digits, not the option parser.
    let (rc, _, err) = run(&["-2000", "--no-headers"]);
    assert_eq!(rc, 0, "{err}");
}

#[test]
fn deselect_negates() {
    let (_, out, _) = run(&["-N", "-o", "pid="]);
    assert_eq!(
        lines(&out),
        vec!["      4", "   1000", "   1500", "   2300", "   3000"]
    );
}

#[test]
fn selection_lists() {
    let (_, out, _) = run(&["-u", "SYSTEM", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["      4", "   3000"]);
    let (_, out, _) = run(&["--ppid", "2000", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["   2100", "   2200", "   2300"]);
    let (_, out, _) = run(&["-s", "2000", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["   2000", "   2100", "   2200"]);
    let (_, out, _) = run(&["-C", "vim.exe", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["   2200"]);
    let (_, out, _) = run(&["-t", "pts/0", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["   2000", "   2100", "   2200"]);
    let (_, out, _) = run(&["-g", "None", "-o", "pid="]);
    assert_eq!(out.lines().count(), 8);
    let (_, out, _) = run(&["r", "-o", "pid="]);
    assert_eq!(lines(&out), vec!["   2100"]);
}

#[test]
fn unknown_user_and_tty_are_errors() {
    let (rc, _, err) = run(&["-u", "nosuchuser"]);
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("error: user name does not exist\n"),
        "{err}"
    );
    let (rc, _, err) = run(&["-t", "pts/9"]);
    assert_eq!(rc, 1);
    assert!(err.starts_with("error: TTY could not be found\n"), "{err}");
}

#[test]
fn pid_lists_follow_strtoul() {
    // "+N" is accepted by strtoul; 0x is hex
    let (rc, out, _) = run(&["-p", "+2000", "-o", "pid="]);
    assert_eq!(rc, 0);
    assert_eq!(out, "   2000\n");
    let (_, out, _) = run(&["-p", "0x7d0", "-o", "pid="]);
    assert_eq!(out, "   2000\n");
    let (rc, _, err) = run(&["-p", "0"]);
    assert_eq!(rc, 1);
    assert!(err.starts_with("error: process ID out of range"), "{err}");
    let (rc, _, err) = run(&["-p", "12a"]);
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("error: process ID list syntax error"),
        "{err}"
    );
}

#[test]
fn nothing_selected_prints_header_and_exits_1() {
    let (rc, out, _) = run(&["-p", "99999"]);
    assert_eq!(rc, 1);
    assert_eq!(out, "    PID TTY          TIME CMD\n");
}

#[test]
fn bsd_pid_operand_uses_bsd_defaults() {
    let (rc, out, _) = run(&["2000"]);
    assert_eq!(rc, 0);
    let l = lines(&out);
    assert_eq!(l[0], "    PID TTY      STAT   TIME COMMAND");
    assert!(
        l[1].starts_with("   2000 pts/0    Ssl    0:01 /usr/bin/bash --login"),
        "{out}"
    );
}

#[test]
fn garbage_operand_reports_the_first_pass_error() {
    let (rc, out, err) = run(&["bogus!"]);
    assert_eq!(rc, 1);
    assert!(out.is_empty());
    assert!(
        err.starts_with("error: unsupported option (BSD syntax)\n"),
        "{err}"
    );
    assert!(err.contains("\nUsage:\n ps [options]\n"), "{err}");
    assert!(err.ends_with("For more details see ps(1).\n"), "{err}");
}

// ---- formats (#1965 items 3, 4, 7) -------------------------------------

#[test]
fn full_format_columns() {
    let (_, out, _) = run(&["-f", "-p", "2200"]);
    let l = lines(&out);
    assert_eq!(
        l[0],
        "UID          PID    PPID  C STIME TTY          TIME CMD"
    );
    assert!(
        l[1].starts_with("cmx         2200    2000 20 11:50 pts/0    00:02:05 vim notes.txt"),
        "{out}"
    );
}

#[test]
fn long_format_has_f_s_pri_ni_addr_sz_wchan() {
    let (_, out, _) = run(&["-l", "-p", "2200"]);
    let l = lines(&out);
    assert_eq!(
        l[0],
        "F S   UID     PID    PPID  C PRI  NI ADDR SZ WCHAN  TTY          TIME CMD"
    );
    // NI 10 -> PRI 60+30 = 90; SZ = 10000 KiB / 4 KiB pages; WCHAN cut to 6.
    assert!(
        l[1].starts_with(
            "0 S 197609   2200    2000 20  90  10 -  2500 UserRe pts/0    00:02:05 vim"
        ),
        "{out}"
    );
}

#[test]
fn bsd_user_format_has_real_pcpu_pmem_stat() {
    let (_, out, _) = run(&["u", "-p", "2000"]);
    let l = lines(&out);
    assert_eq!(
        l[0],
        "USER         PID %CPU %MEM    VSZ   RSS TTY      STAT START   TIME COMMAND"
    );
    // 1 s of CPU over 100 s = 1.0%; 167772 KiB of 16 GiB = 1.0%
    assert!(
        l[1].starts_with("cmx         2000  1.0  1.0  10000 167773 pts/0   Ssl  11:58   0:01 /usr/bin/bash --login"),
        "{out}"
    );
}

#[test]
fn stat_flags_from_nice_session_and_threads() {
    let (_, out, _) = run(&["-e", "-o", "pid=,stat="]);
    let got: Vec<String> = out
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert!(got.contains(&"2200 SNl".to_string()), "{got:?}");
    assert!(got.contains(&"2000 Ssl".to_string()), "{got:?}"); // session leader: s
    assert!(
        got.contains(&"2300 Zs".to_string()) || got.contains(&"2300 Z".to_string()),
        "{got:?}"
    );
}

#[test]
fn header_rename_and_width_override() {
    let (_, out, _) = run(&["-p", "2000", "-o", "pid=PROCESS,user:10=WHO,comm"]);
    assert_eq!(lines(&out)[0], "PROCESS WHO        COMMAND");
    let (_, out, _) = run(&["-p", "2000", "-o", "pid,nice=NICE,tty=TERMINAL"]);
    assert_eq!(lines(&out)[0], "    PID NICE TERMINAL");
}

#[test]
fn empty_headers_suppress_the_header_line() {
    let (_, out, _) = run(&["-C", "vim", "-o", "pid="]);
    assert_eq!(out, "   2200\n");
}

#[test]
fn unknown_format_specifier_is_an_error() {
    let (rc, out, err) = run(&["-o", "pid,unknown_field"]);
    assert_eq!(rc, 1);
    assert!(out.is_empty());
    assert!(
        err.starts_with("error: unknown user-defined format specifier \"unknown_field\"\n"),
        "{err}"
    );
}

#[test]
fn linux_only_fields_render_dash() {
    let (_, out, _) = run(&["-p", "2000", "-o", "pid=,netns=,cgroup=,label=,addr="]);
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        vec!["2000", "-", "-", "-", "-"]
    );
}

#[test]
fn time_fields() {
    let (_, out, _) = run(&["-p", "2200", "-o", "etime=,etimes=,time=,times=,bsdtime="]);
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        vec!["10:00", "600", "00:02:05", "125", "2:05"]
    );
    let (_, out, _) = run(&["-p", "3000", "-o", "stime=,start=,bsdstart="]);
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        vec!["Nov27", "Nov", "27", "Nov", "27"]
    );
    let (_, out, _) = run(&["-p", "2000", "-o", "lstart="]);
    assert_eq!(out.trim(), "Mon Nov 30 11:58:20 2026");
    let (_, out, _) = run(&["-D", "%Y-%m-%d", "-p", "2000", "-o", "lstart="]);
    assert_eq!(out.trim(), "2026-11-30");
}

#[test]
fn user_names_truncate_with_plus() {
    let mut s = snap();
    s.procs[1].task.user = "Administrator".into();
    let mut sb = ScratchCtx::new("ps");
    sb.env.set("TZ", "UTC0");
    let ctx = sb.ctx();
    let mut h = MemIo::new("");
    {
        let mut io = h.split();
        ps_run(
            &os(&["-p", "1000", "-o", "user,pid"]),
            &mut io,
            &ctx,
            &|_| Some(s.clone()),
            &account,
        )
        .unwrap();
    }
    assert_eq!(lines(&h.out())[1], "Adminis+    1000");
}

#[test]
fn multibyte_command_lines_cut_on_character_boundaries() {
    let mut s = snap();
    s.procs[3].task.cmdline = "編輯器 打開 很長的檔案名稱".into();
    let mut sb = ScratchCtx::new("ps");
    sb.env.set("TZ", "UTC0");
    let ctx = sb.ctx();
    let mut h = MemIo::new("");
    {
        let mut io = h.split();
        ps_run(
            &os(&["-p", "2000", "-o", "args:7,pid"]),
            &mut io,
            &ctx,
            &|_| Some(s.clone()),
            &account,
        )
        .unwrap();
    }
    // 7 cells: three 2-cell characters fit, the fourth (a space) too.
    assert!(lines(&h.out())[1].starts_with("編輯器 "), "{}", h.out());
}

#[test]
fn columns_env_limits_the_last_column() {
    let (_, out, _) = run_env(&["-p", "2000", "-o", "pid,args"], &[("COLUMNS", "20")]);
    assert_eq!(lines(&out)[1], "   2000 /usr/bin/bas");
}

#[test]
fn zombie_args_and_kernel_like_processes() {
    let (_, out, _) = run(&["-p", "2300,4", "-o", "pid=,args="]);
    assert_eq!(
        lines(&out),
        vec!["      4 [System]", "   2300 [defunct] <defunct>"]
    );
}

// ---- sorting (#1965 item 8) ----------------------------------------------

#[test]
fn sort_keys_multi_and_reverse() {
    let (_, out, _) = run(&["-e", "--sort=-pid", "-o", "pid="]);
    let pids: Vec<u32> = out.lines().map(|l| l.trim().parse().unwrap()).collect();
    assert_eq!(pids, vec![3000, 2300, 2200, 2100, 2000, 1500, 1000, 4]);
    // primary uid, secondary -pid
    let (_, out, _) = run(&["-e", "--sort", "uid,-pid", "-o", "pid="]);
    let pids: Vec<u32> = out.lines().map(|l| l.trim().parse().unwrap()).collect();
    assert_eq!(pids, vec![3000, 4, 2300, 2200, 2100, 2000, 1500, 1000]);
    // BSD k and O short codes
    let (_, out, _) = run(&["ax", "k", "-cputime", "-o", "pid="]);
    assert_eq!(lines(&out)[0], "   2200");
}

#[test]
fn unknown_sort_key_is_an_error() {
    let (rc, out, err) = run(&["--sort=bogus"]);
    assert_eq!(rc, 1);
    assert!(out.is_empty());
    assert!(err.starts_with("error: unknown sort specifier\n"), "{err}");
}

// ---- forest and threads (#1965 items 10, 11) -----------------------------

#[test]
fn forest_draws_the_process_tree() {
    let (_, out, _) = run(&["-e", "--forest", "-o", "pid=,args="]);
    let l = lines(&out);
    let bash = l.iter().position(|x| x.contains("/usr/bin/bash")).unwrap();
    assert!(l[bash].contains(" \\_ /usr/bin/bash"), "{out}");
    assert!(l[bash + 1].contains("     \\_ ps"), "{out}");
    assert!(l[bash + 2].contains("     \\_ vim notes.txt"), "{out}");
}

#[test]
fn bsd_f_is_forest_not_full_format() {
    let (_, out, _) = run(&["f", "-p", "2000"]);
    assert!(
        lines(&out)[0].starts_with("    PID TTY      STAT   TIME COMMAND"),
        "{out}"
    );
}

#[test]
fn thread_rows_with_lwp() {
    let (_, out, _) = run(&["-L", "-p", "2000"]);
    let l = lines(&out);
    assert_eq!(l[0], "    PID     LWP TTY          TIME CMD");
    assert_eq!(l.len(), 3);
    assert!(l[1].starts_with("   2000    2004 pts/0"), "{out}");
    assert!(l[2].starts_with("   2000    2008 pts/0"), "{out}");
}

#[test]
fn threads_after_processes_with_m() {
    let (_, out, _) = run(&["-m", "-p", "2000", "-o", "pid,tid,stat"]);
    let l = lines(&out);
    assert_eq!(l.len(), 4); // header, process row, two threads
    assert!(
        l[1].trim_end().ends_with("- Sl") || l[1].contains("   2000       -"),
        "{out}"
    );
    assert!(l[2].contains("2004"), "{out}");
}

#[test]
fn thread_flag_conflicts() {
    let (rc, _, err) = run(&["-L", "-T"]);
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("error: thread flags conflict; can't use both -L and -T"),
        "{err}"
    );
    let (rc, _, err) = run(&["-L", "--forest"]);
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("error: thread display conflicts with forest display"),
        "{err}"
    );
}

// ---- headers, help, version (#1965 items 11, 13, 14) ---------------------

#[test]
fn headers_repeat_per_page() {
    let (_, out, _) = run_env(&["-e", "--headers", "-o", "pid"], &[("LINES", "4")]);
    let headers = out.lines().filter(|l| l.trim() == "PID").count();
    assert_eq!(headers, 3, "{out}");
}

#[test]
fn help_is_the_upstream_six_section_help() {
    let (rc, out, _) = run(&["--help"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("\nUsage:\n ps [options]\n"), "{out}");
    assert!(out.contains(" Try 'ps --help <simple|list|output|threads|misc|all>'\n"));
    // The WinuxCmd Windows note rides the default, misc and all
    // faces (help.rs WINDOWS) so the -W listing stays discoverable;
    // the six upstream sections above it are upstream-verbatim.
    assert!(out.contains("-W, --windows"), "{out}");
    assert!(out.contains("Windows:"), "{out}");
    for section in ["all", "misc"] {
        assert!(run(&["--help", section]).1.contains("Windows:"));
    }
    let (_, all, _) = run(&["--help", "all"]);
    for section in [
        "Basic options:",
        "Selection by list:",
        "Output formats:",
        "Show threads:",
        "Miscellaneous options:",
    ] {
        assert!(all.contains(section), "{section}");
    }
    let (_, threads, _) = run(&["--help=t"]);
    assert!(threads.contains("Show threads:") && !threads.contains("Basic options:"));
}

#[test]
fn version_is_procps_ng() {
    for args in [&["-V"][..], &["V"][..], &["--version"][..]] {
        let (rc, out, _) = run(args);
        assert_eq!(rc, 0);
        assert_eq!(out, "ps from procps-ng 4.0.4\n");
    }
    let (rc, _, err) = run(&["-V", "-e"]);
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("error: the option is exclusive: -V\n"),
        "{err}"
    );
}

#[test]
fn bsd_l_lists_format_specifiers() {
    let (rc, out, _) = run(&["L"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("%cpu         %CPU    \n"), "{out}");
    assert!(!out.contains("acflag"), "pr_nop specifiers are hidden");
}

#[test]
fn quick_pid_conflicts() {
    let (rc, out, err) = run(&["-q", "2000", "--sort", "pid"]);
    assert_eq!(rc, 1);
    assert!(out.is_empty());
    assert_eq!(
        err,
        "q/-q,--quick-pid cannot be used together with sort options.\n"
    );
    let (rc, out, _) = run(&["-q", "2000", "-o", "pid="]);
    assert_eq!(rc, 0);
    assert_eq!(out, "   2000\n");
}

// ---- WinuxCmd -W listing (niubash#993 S5) --------------------------------

#[test]
fn windows_listing_keeps_the_cygwin_face() {
    let (rc, out, _) = run(&["-W"]);
    assert_eq!(rc, 0);
    let l = lines(&out);
    assert_eq!(
        l[0],
        "      PID    PPID    PGID     WINPID   TTY         UID    STIME COMMAND"
    );
    assert_eq!(l.len(), 9);
    let (long_rc, long_out, long_err) = run(&["--windows"]);
    assert_eq!(long_rc, 0, "{long_err}");
    assert_eq!(
        long_out, out,
        "--windows must retain every -W column and row"
    );
    let (_, out, _) = run(&["-W", "-p", "2000", "--no-headers"]);
    let row = out.trim_end();
    assert!(
        row.starts_with("     2000    1500    2000       2000  pts/0     197609"),
        "{row}"
    );
    // an explicit format wins over the face
    let (_, out, _) = run(&["-W", "-o", "pid="]);
    assert_eq!(out.lines().count(), 8);
}

// ---- model helpers ---------------------------------------------------------

#[test]
fn image_names_lose_exe_safely() {
    assert_eq!(comm_of_image("bash.exe"), "bash");
    assert_eq!(comm_of_image(r"C:\Windows\explorer.EXE"), "explorer");
    assert_eq!(comm_of_image("System"), "System");
    assert_eq!(comm_of_image(".exe"), ".exe");
    assert_eq!(comm_of_image("編輯器"), "編輯器");
    assert_eq!(comm_of_image("編.exe"), "編");
}

#[test]
fn tty_names_resolve_like_parse_tty() {
    let s = snap();
    assert_eq!(s.tty_id("pts/0"), Some(7000));
    assert_eq!(s.tty_id("0"), Some(7000));
    assert_eq!(s.tty_id("/dev/pts/1"), Some(7100));
    assert_eq!(s.tty_id("-"), Some(0));
    assert_eq!(s.tty_id("?"), Some(0));
    assert_eq!(s.tty_id("pts/7"), None);
}

#[test]
fn session_leaders_follow_the_console_ancestry() {
    let mk = |pid, ppid, tty, start| {
        let mut t = task(pid, ppid, "x", UID, tty);
        t.sid = 1; // Windows session
        t.start = ft(start);
        rec(t)
    };
    let mut procs = vec![
        mk(100, 50, 0, 10),  // explorer (parent gone)
        mk(200, 100, 0, 20), // terminal
        mk(300, 200, 9, 30), // shell on console host 9
        mk(400, 300, 9, 40), // child on the same console
        mk(500, 400, 0, 50), // GUI child of the console job
        mk(600, 900, 9, 60), // console process whose parent pid was reused...
        mk(900, 100, 0, 70), // ...by a younger process
    ];
    let ttys = collect::link_sessions(&mut procs, &[(9, 25)]);
    assert_eq!(ttys, vec![("pts/0".to_string(), 9)]);
    let sid = |pid| procs.iter().find(|r| r.task.tgid == pid).unwrap().task.sid;
    assert_eq!(sid(100), 100);
    assert_eq!(sid(200), 100);
    assert_eq!(sid(300), 300);
    assert_eq!(sid(400), 300);
    assert_eq!(sid(500), 500);
    assert_eq!(sid(600), 600);
    let name = |pid| {
        procs
            .iter()
            .find(|r| r.task.tgid == pid)
            .unwrap()
            .task
            .tty_name
            .clone()
    };
    assert_eq!(name(400), "pts/0");
    assert_eq!(name(500), "?");
}

#[test]
fn format_lists_follow_procps_rules() {
    use super::format::format_parse;
    assert_eq!(
        format_parse("pid,").unwrap().len(),
        1,
        "one trailing separator is allowed"
    );
    assert!(format_parse(",pid").is_err());
    assert!(format_parse("pid,,comm").is_err());
    assert!(format_parse("pid:0").is_err());
    assert!(format_parse("DefSysV:9").is_err(), "no width for a macro");
    assert_eq!(format_parse("DefSysV").unwrap().len(), 4);
    let aix = format_parse("%p %c").unwrap();
    assert_eq!(aix.len(), 3);
    assert_eq!(aix[0].name, "PID");
}
