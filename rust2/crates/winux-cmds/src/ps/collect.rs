//! The Windows process table as the `ps` model (model.rs).
//!
//! Windows facts behind the Linux columns:
//! * TTY: a console is the controlling terminal. A process's console is
//!   identified by its console host (`ProcessConsoleHostProcess`: the
//!   conhost.exe / OpenConsole.exe serving it); consoles are numbered
//!   `pts/0`, `pts/1`, ... by their host's start time. No console = "?".
//! * SID (session): the topmost ancestor still on the same console - the
//!   shell a terminal started - or, without a console, the topmost ancestor
//!   in the same Windows session. Parents are only followed when they
//!   started before the child (Windows reuses pids).
//! * PGID: the console process group (RTL_USER_PROCESS_PARAMETERS
//!   .ProcessGroupId, the group GenerateConsoleCtrlEvent signals), else the
//!   pid. TPGID has no Windows source and stays -1.
//! * STAT: from the thread states (winproc::process_state_char); zombies
//!   are exited processes whose object is still referenced.
//! * NI/PRI: the priority class through WinuxCmd's nice mapping (priority.rs);
//!   the realtime class is SCHED_RR with RTPRIO = base priority - 15.
//! * UID/GID: the token user / primary group in the Cygwin id model;
//!   inaccessible tokens are uid/gid -1 shown as "?".
//! * VSZ: virtual size; RSS: working set; USS: private working set; SIZE:
//!   private committed bytes; MAJFLT: hard faults; MINFLT: soft faults.

use super::model::{comm_of_image, ProcRec, Snapshot, SysInfo, Task};
use crate::priority::{niceness_from_priority_class, REALTIME_PRIORITY_CLASS};
use crate::winproc::{self, ProcSnap};

/// What the format/sort/selection needs beyond the base table.
#[derive(Clone, Copy, Debug, Default)]
pub struct Needs {
    pub environ: bool,
    pub supgroups: bool,
}

fn priority_fields(class: Option<u32>, base_priority: i32) -> (i32, i32, i32, i32) {
    // (nice, priority, sched, rtprio)
    match class {
        Some(REALTIME_PRIORITY_CLASS) => {
            let rt = (base_priority - 15).max(1);
            (0, -1 - rt, 2, rt)
        }
        Some(c) => {
            let nice = niceness_from_priority_class(c);
            (nice, 20 + nice, 0, 0)
        }
        None => {
            // No handle: derive the class from the base priority the
            // kernel reports (4 idle, 6 below, 8 normal, 10 above, 13 high).
            let nice = match base_priority {
                ..=4 => 19,
                5..=6 => 10,
                7..=8 => 0,
                9..=10 => -5,
                11..=15 => -10,
                _ => -20,
            };
            if base_priority >= 16 {
                let rt = (base_priority - 15).max(1);
                (0, -1 - rt, 2, rt)
            } else {
                (nice, 20 + nice, 0, 0)
            }
        }
    }
}

/// Wait reason of the first sleeping thread, "-" when any thread runs.
fn wchan_of(p: &ProcSnap) -> String {
    if p.threads
        .iter()
        .any(|t| winproc::thread_state_char(t.state, t.wait_reason) == 'R')
    {
        return "-".into();
    }
    p.threads
        .iter()
        .find(|t| t.state == 5)
        .map(|t| winproc::wait_reason_name(t.wait_reason).to_string())
        .unwrap_or_else(|| "-".into())
}

/// Session leaders and tty names over a finished process list.
pub fn link_sessions(procs: &mut [ProcRec], hosts: &[(u32, u64)]) -> Vec<(String, u32)> {
    // tty names: consoles ordered by their host's start time, then id.
    let mut ttys: Vec<u32> = procs
        .iter()
        .map(|r| r.task.tty)
        .filter(|&t| t != 0)
        .collect();
    ttys.sort_unstable();
    ttys.dedup();
    let start_of = |id: u32| {
        hosts
            .iter()
            .find(|h| h.0 == id)
            .map(|h| h.1)
            .unwrap_or(u64::MAX)
    };
    ttys.sort_by_key(|&id| (start_of(id), id));
    let names: Vec<(String, u32)> = ttys
        .iter()
        .enumerate()
        .map(|(i, &id)| (format!("pts/{i}"), id))
        .collect();

    use std::collections::HashMap;
    let index: HashMap<u32, usize> = procs
        .iter()
        .enumerate()
        .map(|(i, r)| (r.task.tgid, i))
        .collect();
    let session_of: Vec<u32> = procs.iter().map(|r| r.task.sid).collect();
    let mut sids = Vec::with_capacity(procs.len());
    for r in procs.iter() {
        let mut cur = &r.task;
        for _ in 0..256 {
            let Some(&pi) = index.get(&cur.ppid) else {
                break;
            };
            let parent = &procs[pi].task;
            let valid = parent.tgid != cur.tgid && (parent.start <= cur.start || cur.start == 0);
            let same_term = parent.tty == r.task.tty
                && (r.task.tty != 0 || session_of[pi] == session_of[index[&r.task.tgid]]);
            if !valid || !same_term {
                break;
            }
            cur = parent;
        }
        sids.push(cur.tgid);
    }
    for (r, sid) in procs.iter_mut().zip(sids) {
        r.task.tty_name = names
            .iter()
            .find(|n| n.1 == r.task.tty)
            .map(|n| n.0.clone())
            .unwrap_or_else(|| "?".into());
        r.task.sid = sid;
        for t in &mut r.threads {
            t.sid = sid;
            t.tty_name = r.task.tty_name.clone();
        }
    }
    names
}

// Preserve #2149 when a counted Windows string includes NUL padding
// or a command line contains embedded argument separators.
fn process_text(s: &str) -> String {
    s.trim_end_matches(['\0', ' ']).replace('\0', " ")
}

#[test]
fn process_text_removes_padding_and_preserves_argument_boundaries() {
    assert_eq!(process_text("a\0b \0\0"), "a b");
    assert_eq!(process_text("程序.exe\0"), "程序.exe");
}

/// Build one process record (and its thread rows) from a snapshot entry
/// and the per-process facts the caller resolved.
#[allow(clippy::too_many_arguments)]
pub fn build_record(
    p: &ProcSnap,
    boot: u64,
    owner: Option<(u32, String)>,
    group: Option<(u32, String)>,
    elevated: bool,
    tty: u32,
    cmdline: String,
    exe: String,
    class: Option<u32>,
    pgid: u32,
    environ: String,
    supgroups: Option<(String, String)>,
) -> ProcRec {
    let (uid, user) = owner.unwrap_or((u32::MAX, "?".into()));
    let (gid, groupname) = group.unwrap_or((u32::MAX, "?".into()));
    let (nice, priority, sched, rtprio) = priority_fields(class, p.base_priority);
    let comm = if p.image.is_empty() {
        format!("{}", p.pid)
    } else {
        comm_of_image(&process_text(&p.image))
    };
    let start = if p.create_time == 0 {
        boot
    } else {
        p.create_time
    };
    let (supgids, supgrps) = supgroups.unwrap_or_default();
    let task = Task {
        tgid: p.pid,
        tid: p.pid,
        ppid: p.ppid,
        pgid: if pgid == 0 { p.pid } else { pgid },
        sid: p.session,
        tpgid: -1,
        tty,
        tty_name: "?".into(),
        state: winproc::process_state_char(&p.threads),
        nice,
        priority,
        sched,
        rtprio,
        nlwp: p.threads.len() as u32,
        uid,
        user: process_text(&user),
        gid,
        group: process_text(&groupname),
        supgids,
        supgroups: supgrps,
        flags: if elevated || uid == 18 { 4 } else { 0 },
        comm,
        cmdline: process_text(&cmdline),
        exe: process_text(&exe),
        environ,
        start,
        cpu: p.user_time + p.kernel_time,
        vsz_kib: p.virtual_size / 1024,
        rss_kib: p.working_set / 1024,
        uss_kib: p.private_working_set / 1024,
        private_kib: p.private_bytes / 1024,
        min_flt: u64::from(p.page_faults.saturating_sub(p.hard_faults)),
        maj_flt: u64::from(p.hard_faults),
        read_bytes: p.read_bytes,
        write_bytes: p.write_bytes,
        read_ops: p.read_ops,
        write_ops: p.write_ops,
        wchan: wchan_of(p),
    };
    let threads = p
        .threads
        .iter()
        .map(|th| {
            let state = winproc::thread_state_char(th.state, th.wait_reason);
            Task {
                tid: th.tid,
                state,
                cpu: th.user_time + th.kernel_time,
                start: if th.create_time == 0 {
                    start
                } else {
                    th.create_time
                },
                wchan: if state == 'R' || th.state != 5 {
                    "-".into()
                } else {
                    winproc::wait_reason_name(th.wait_reason).into()
                },
                ..task.clone()
            }
        })
        .collect();
    ProcRec { task, threads }
}

#[cfg(windows)]
pub fn snapshot(needs: Needs) -> Option<Snapshot> {
    use winproc::sys;

    let table = sys::snapshot()?;
    let now = sys::now_filetime();
    let boot = sys::boot_filetime().unwrap_or_else(|| {
        table
            .iter()
            .filter(|p| p.create_time > 0)
            .map(|p| p.create_time)
            .min()
            .unwrap_or(now)
    });
    let mem_total_kib = sys::memory_status()
        .map(|m| m.total_phys / 1024)
        .unwrap_or(0);
    let page_size = u64::from(crate::winsys::imp::page_size().max(1));
    let self_pid = sys::current_pid();
    let mut names = winproc::NameCache::default();
    let mut procs = Vec::with_capacity(table.len());
    let mut hosts: Vec<(u32, u64)> = Vec::new();
    for p in table.iter().filter(|p| p.pid != 0) {
        let handle = sys::Proc::open(
            p.pid,
            sys::PROCESS_QUERY_LIMITED_INFORMATION | sys::PROCESS_VM_READ,
        )
        .or_else(|| sys::Proc::open(p.pid, sys::PROCESS_QUERY_LIMITED_INFORMATION));
        let (mut owner, mut group, mut elevated, mut tty) = (None, None, false, 0u32);
        let (mut cmdline, mut exe, mut class, mut pgid) =
            (String::new(), String::new(), None, 0u32);
        let (mut environ, mut supgroups) = (String::new(), None);
        if let Some(h) = &handle {
            owner = sys::token_user(h, &mut names).map(|a| (a.id, a.name));
            group = sys::token_group(h, &mut names).map(|a| (a.id, a.name));
            elevated = sys::token_elevated(h);
            tty = sys::console_host_pid(h);
            exe = sys::image_path(h).unwrap_or_default();
            cmdline = sys::command_line(h).unwrap_or_default();
            class = sys::priority_class(h);
            if let Some(params) = sys::process_parameters(h, needs.environ) {
                pgid = params.process_group;
                environ = params.environment.join(" ");
            }
            if needs.supgroups {
                let groups = sys::token_groups(h, &mut names);
                let ids: Vec<String> = groups.iter().map(|g| g.id.to_string()).collect();
                let group_names: Vec<String> = groups.iter().map(|g| g.name.clone()).collect();
                supgroups = Some((ids.join(","), group_names.join(",")));
            }
        }
        if cmdline.is_empty() && !exe.is_empty() {
            // Access to the command line was denied but the image path is
            // known: argv[0] is the best remaining answer.
            cmdline = exe.clone();
        }
        let rec = build_record(
            p, boot, owner, group, elevated, tty, cmdline, exe, class, pgid, environ, supgroups,
        );
        if tty != 0 {
            if let Some(host) = table.iter().find(|h| h.pid == tty) {
                hosts.push((tty, host.create_time));
            }
        }
        procs.push(rec);
    }
    let ttys = link_sessions(&mut procs, &hosts);
    let me = procs.iter().find(|r| r.task.tgid == self_pid);
    let sys_info = SysInfo {
        self_uid: me.map(|r| r.task.uid).unwrap_or(u32::MAX),
        self_tty: me.map(|r| r.task.tty).unwrap_or(0),
        now,
        mem_total_kib,
        page_size,
    };
    Some(Snapshot {
        procs,
        sys: sys_info,
        ttys,
    })
}

#[cfg(not(windows))]
pub fn snapshot(_needs: Needs) -> Option<Snapshot> {
    None
}
