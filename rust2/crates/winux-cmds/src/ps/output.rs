//! procps-ng 4.0.4 `ps` selection (select.c want_this_proc) and output
//! (display.c spew/forest logic, output.c show_one_proc column layout).

use super::format::{
    render, sort_tasks, FmtNode, RenderCtx, SortKey, SortNode, CF_JUST_MASK, CF_LEFT,
    CF_PRINT_MASK, CF_PRINT_PROCESS_ONLY, CF_PRINT_THREAD_ONLY, CF_RIGHT, CF_SIGNAL, CF_UNLIMITED,
    CF_USER, CF_WCHAN, OUTBUF_SIZE,
};
use super::model::{comm_of_image, ProcRec, Snapshot, SysInfo, Task};
use super::parse::{
    Plan, SelKind, SelVal, HEAD_MULTI, HEAD_NONE, TF_LOOSE_TASKS, TF_SHOW_BOTH, TF_SHOW_PROC,
    TF_SHOW_TASK,
};
use crate::date::TimeZone;

/// table_accept(): the simple-selection bit table.
fn table_accept(t: &Task, plan: &Plan, sys: &SysInfo) -> bool {
    let idx = u32::from(t.uid == sys.self_uid)
        | u32::from(t.sid == t.tgid) << 1
        | u32::from(t.tty == 0) << 2
        | u32::from(t.tty == sys.self_tty) << 3;
    plan.select_bits & (1 << idx) != 0
}

fn num_listed(items: &[SelVal], v: u32) -> bool {
    items.iter().any(|i| matches!(i, SelVal::Num(n) if *n == v))
}

/// proc_was_listed(). Command names compare against the accounting name,
/// tolerating the ".exe" suffix Windows users type (`-C notepad.exe`).
fn proc_was_listed(t: &Task, plan: &Plan) -> bool {
    for node in &plan.selection {
        let hit = match node.kind {
            SelKind::Ruid | SelKind::Euid => num_listed(&node.items, t.uid),
            SelKind::Rgid | SelKind::Egid => num_listed(&node.items, t.gid),
            SelKind::Pgrp => num_listed(&node.items, t.pgid),
            SelKind::Pid | SelKind::PidQuick => num_listed(&node.items, t.tgid),
            SelKind::Ppid => num_listed(&node.items, t.ppid),
            SelKind::Tty => num_listed(&node.items, t.tty),
            SelKind::Sess => num_listed(&node.items, t.sid),
            SelKind::Comm => node.items.iter().any(|i| match i {
                SelVal::Cmd(c) => comm_of_image(c) == t.comm,
                SelVal::Num(_) => false,
            }),
        };
        if hit {
            return true;
        }
    }
    false
}

/// want_this_proc(): Unix98 plus as much BSD as possible.
pub fn want_this_proc(t: &Task, plan: &Plan, sys: &SysInfo) -> bool {
    let everything = plan.all_processes
        || (plan.windows_listing && plan.selection.is_empty() && plan.simple_select == 0);
    let mut accepted = true;
    if !everything {
        accepted = ((plan.simple_select != 0 || plan.selection.is_empty())
            && table_accept(t, plan, sys))
            || proc_was_listed(t, plan);
    }
    if plan.running_only && !(t.state == 'R' || t.state == 'D') {
        accepted = false;
    }
    if plan.negate {
        !accepted
    } else {
        accepted
    }
}

/// The row writer: show_one_proc() state plus header bookkeeping.
pub struct Printer<'a> {
    pub out: Vec<u8>,
    active_cols: i64,
    wide_signals: bool,
    lines_to_next_header: i64,
    header_gap: i64,
    did_stuff: bool,
    forest_prefix: Vec<u8>,
    plan: &'a Plan,
    sys: &'a SysInfo,
    tz: &'a TimeZone,
}

const SPACE_AMOUNT: i64 = 144;

impl<'a> Printer<'a> {
    pub fn new(plan: &'a Plan, sys: &'a SysInfo, tz: &'a TimeZone, fmt: &mut [FmtNode]) -> Self {
        let mut p = Printer {
            out: Vec::new(),
            active_cols: 0,
            wide_signals: false,
            lines_to_next_header: 1,
            header_gap: -1,
            did_stuff: false,
            forest_prefix: Vec::new(),
            plan,
            sys,
            tz,
        };
        p.check_header_width(fmt);
        p.check_headers(fmt);
        p
    }

    /// check_header_width(): pick the smallest multiple of the screen
    /// width that fits every column.
    fn check_header_width(&mut self, fmt: &mut [FmtNode]) {
        let mut total: i64 = 0;
        let mut was_normal: i64 = 0;
        let mut sigs: i64 = 0;
        let n = fmt.len();
        for (i, node) in fmt.iter_mut().enumerate() {
            let has_next = i + 1 < n;
            match node.flags & CF_JUST_MASK {
                CF_SIGNAL => {
                    sigs += 1;
                    if self.plan.signal_names {
                        if node.width < 27 {
                            node.width = 27;
                        }
                        node.flags = (node.flags & !CF_JUST_MASK) | CF_UNLIMITED;
                        total += if has_next { node.width as i64 } else { 3 };
                    } else {
                        total += node.width as i64;
                    }
                    total += was_normal;
                    was_normal = 1;
                }
                CF_UNLIMITED => {
                    total += if has_next { node.width as i64 } else { 3 };
                    total += was_normal;
                    was_normal = 1;
                }
                0 => {
                    total += node.width as i64;
                    was_normal = 0;
                }
                _ => {
                    total += node.width as i64;
                    total += was_normal;
                    was_normal = 1;
                }
            }
        }
        let cols = self.plan.screen_cols as i64;
        let mut i = 0i64;
        loop {
            i += 1;
            self.active_cols = cols * i;
            if self.active_cols >= total {
                break;
            }
            if cols * i >= (OUTBUF_SIZE / 2) as i64 {
                break;
            }
        }
        self.wide_signals = total + sigs * 7 <= self.active_cols;
    }

    /// check_headers(): none, single (default) or one per page.
    fn check_headers(&mut self, fmt: &[FmtNode]) {
        if self.plan.header_type == HEAD_MULTI {
            self.header_gap = self.plan.screen_rows as i64 - 1;
            return;
        }
        if self.plan.header_type == HEAD_NONE {
            self.lines_to_next_header = -1;
            return;
        }
        let normal = fmt
            .iter()
            .filter(|n| !n.name.is_empty() && n.has_pr())
            .count();
        if normal == 0 {
            self.lines_to_next_header = -1;
        }
    }

    pub fn did_stuff(&self) -> bool {
        self.did_stuff
    }

    /// show_one_proc(NULL) at the end: a header even when nothing matched.
    pub fn finish_empty(&mut self, fmt: &[FmtNode]) {
        if self.did_stuff {
            return;
        }
        self.lines_to_next_header -= 1;
        if self.lines_to_next_header == 0 {
            self.lines_to_next_header = self.header_gap;
            self.show(None, fmt);
        }
    }

    /// show_one_proc(): one row (or the header for `None`).
    pub fn show(&mut self, task: Option<&Task>, fmt: &[FmtNode]) {
        if task.is_some() {
            self.lines_to_next_header -= 1;
            if self.lines_to_next_header == 0 {
                self.lines_to_next_header = self.header_gap;
                self.show(None, fmt);
            }
        }
        self.did_stuff = true;
        let mut correct: i64 = 0;
        let mut actual: i64 = 0;
        let mut dospace: i64 = 0;
        let n = fmt.len();
        for i in 0..n {
            let node = &fmt[i];
            let last = i + 1 == n;
            let mut legit: i64 = 0;
            let tmpspace: i64;
            let mut max_rightward: i64;
            if !last {
                max_rightward = node.width as i64;
                tmpspace = 0;
            } else {
                let ts = correct - actual;
                if ts < 1 {
                    tmpspace = dospace;
                    max_rightward = self.active_cols - actual - tmpspace;
                } else {
                    tmpspace = ts;
                    max_rightward = self.active_cols - correct.max(actual);
                }
            }
            max_rightward = max_rightward.clamp(0, OUTBUF_SIZE as i64 - 1);

            let (mut text, amount) = match task {
                Some(t) if node.has_pr() => {
                    if node.nop {
                        ("-".to_string(), 1)
                    } else {
                        let rc = RenderCtx {
                            sys: self.sys,
                            tz: self.tz,
                            max_rightward: max_rightward as usize,
                            forest_type: self.plan.forest_type,
                            forest_prefix: &self.forest_prefix,
                            bsd_c: self.plan.bsd_c,
                            bsd_e: self.plan.bsd_e,
                            unix_f: self.plan.unix_f,
                            user_is_number: self.plan.user_is_number,
                            lines_to_next_header: self.lines_to_next_header,
                            lstart_format: self.plan.lstart_format.as_deref(),
                        };
                        render(node.kind, t, &rc)
                    }
                }
                _ => (node.name.clone(), node.name.len()),
            };
            let amount = amount as i64;
            let width = node.width as i64;
            let leftpad: i64 = match node.flags & CF_JUST_MASK {
                0 | CF_LEFT => 0,
                CF_RIGHT => (width - amount).max(0),
                CF_SIGNAL => {
                    if self.wide_signals {
                        legit = 7;
                        (16 - amount).max(0)
                    } else {
                        (9 - amount).max(0)
                    }
                }
                CF_USER => {
                    if self.plan.user_is_number {
                        (width - amount).max(0)
                    } else {
                        0
                    }
                }
                CF_WCHAN => {
                    if self.plan.wchan_is_number {
                        (width - amount).max(0)
                    } else {
                        if self.active_cols - actual - tmpspace < 1 {
                            text = text.chars().take(1).collect();
                        }
                        0
                    }
                }
                _ => {
                    // CF_UNLIMITED
                    if self.active_cols - actual - tmpspace < 1 {
                        text = text.chars().take(1).collect();
                    }
                    0
                }
            };
            let mut space = correct - actual + leftpad;
            if space < 1 {
                space = dospace;
            }
            if space > SPACE_AMOUNT {
                space = SPACE_AMOUNT;
            }
            for _ in 0..space.max(0) {
                self.out.push(b' ');
            }
            self.out.extend_from_slice(text.as_bytes());
            if last {
                self.out.push(b'\n');
                break;
            }
            actual += space + amount;
            correct += width + legit;
            if node.has_pr() && fmt[i + 1].has_pr() {
                correct += 1;
                dospace = 1;
            } else {
                dospace = 0;
            }
        }
    }

    /// show_tree(): one process and, recursively, its children (the array
    /// is sorted by ppid so siblings are adjacent).
    fn show_tree(
        &mut self,
        me: usize,
        procs: &[&Task],
        level: usize,
        have_sibling: bool,
        fmt: &[FmtNode],
    ) {
        if level > 0 {
            if self.forest_prefix.len() < level {
                self.forest_prefix.resize(level, b' ');
            }
            self.forest_prefix[level - 1] = if have_sibling { b'+' } else { b'L' };
        }
        self.forest_prefix.truncate(level);
        self.show(Some(procs[me]), fmt);
        let n = procs.len();
        let Some(mut i) = (0..n).find(|&i| procs[i].ppid == procs[me].tgid) else {
            return;
        };
        if level > 0 {
            if self.forest_prefix.len() < level {
                self.forest_prefix.resize(level, b' ');
            }
            self.forest_prefix[level - 1] = if have_sibling { b'|' } else { b' ' };
        }
        self.forest_prefix.truncate(level);
        while i < n {
            let self_pid = procs[me].tgid;
            let more = i + 1 < n && procs[i + 1].ppid == self_pid;
            let child_level = if self_pid == 1 && self.plan.forest_type != b'u' {
                level
            } else {
                level + 1
            };
            // Guard against a pid/ppid cycle (a reused pid adopting its own
            // ancestor): a child cannot be the process itself.
            if i != me && child_level < 4096 {
                self.show_tree(i, procs, child_level, more, fmt);
            }
            i += 1;
            if !more {
                break;
            }
        }
        self.forest_prefix.truncate(level);
    }

    /// show_forest(): every process whose parent is not listed is a root.
    fn show_forest(&mut self, procs: &[&Task], fmt: &[FmtNode]) {
        let n = procs.len();
        for i in (0..n).rev() {
            let root = !procs.iter().any(|p| p.tgid == procs[i].ppid);
            if root {
                self.show_tree(i, procs, 0, false, fmt);
            }
        }
    }
}

/// lists_and_needs(): with m/-m, process rows blank the thread-only
/// columns and thread rows blank the process-only ones.
pub fn split_lists(fmt: &[FmtNode], thread_flags: u32) -> (Vec<FmtNode>, Vec<FmtNode>) {
    if thread_flags & TF_SHOW_BOTH == 0 {
        return (fmt.to_vec(), fmt.to_vec());
    }
    let mut procs = fmt.to_vec();
    let mut tasks = fmt.to_vec();
    for (p, t) in procs.iter_mut().zip(tasks.iter_mut()) {
        match p.flags & CF_PRINT_MASK {
            CF_PRINT_THREAD_ONLY => p.nop = true,
            CF_PRINT_PROCESS_ONLY => t.nop = true,
            _ => {}
        }
    }
    (procs, tasks)
}

/// The thread rows of a process (the process row itself when it has
/// none - a zombie keeps one line, like Linux's NLWP==0 exception).
fn task_rows(rec: &ProcRec) -> Vec<&Task> {
    if rec.threads.is_empty() {
        vec![&rec.task]
    } else {
        rec.threads.iter().collect()
    }
}

/// Run the selection and print every row. Returns (output, rows printed).
pub fn spew(snap: &Snapshot, plan: &Plan, tz: &TimeZone) -> (Vec<u8>, bool) {
    let mut fmt = plan.format_list.clone();
    let mut printer = Printer::new(plan, &snap.sys, tz, &mut fmt);
    let (proc_fmt, task_fmt) = split_lists(&fmt, plan.thread_flags);
    let sys = &snap.sys;
    // /proc readdir order: ascending pid.
    let mut recs: Vec<&ProcRec> = snap.procs.iter().collect();
    recs.sort_by_key(|r| r.task.tgid);

    let tf = plan.thread_flags & (TF_SHOW_PROC | TF_LOOSE_TASKS | TF_SHOW_TASK);
    if plan.forest_type != 0 || !plan.sort_list.is_empty() {
        // fancy_spew(): threads only for the loose (H) style.
        let mut rows: Vec<&Task> = Vec::new();
        for r in &recs {
            if plan.thread_flags & TF_LOOSE_TASKS != 0 {
                rows.extend(task_rows(r));
            } else {
                rows.push(&r.task);
            }
        }
        rows.retain(|t| want_this_proc(t, plan, sys));
        if !rows.is_empty() {
            let mut keys: Vec<SortNode> = plan.sort_list.clone();
            if plan.forest_type != 0 {
                if keys.is_empty() {
                    keys.push(SortNode {
                        key: SortKey::Ppid,
                        reverse: false,
                    });
                }
                keys.push(SortNode {
                    key: SortKey::Start,
                    reverse: false,
                });
            }
            sort_tasks(&mut rows, &keys, sys, |t| *t);
            if plan.forest_type != 0 {
                printer.show_forest(&rows, &fmt);
            } else {
                for t in &rows {
                    printer.show(Some(t), &proc_fmt);
                }
            }
        }
    } else if tf == TF_SHOW_TASK || tf == (TF_SHOW_PROC | TF_LOOSE_TASKS) {
        for r in &recs {
            for t in task_rows(r) {
                if want_this_proc(t, plan, sys) {
                    printer.show(Some(t), &task_fmt);
                }
            }
        }
    } else if tf == (TF_SHOW_PROC | TF_SHOW_TASK) {
        for r in &recs {
            if want_this_proc(&r.task, plan, sys) {
                printer.show(Some(&r.task), &proc_fmt);
                for t in &r.threads {
                    printer.show(Some(t), &task_fmt);
                }
            }
        }
    } else {
        for r in &recs {
            if want_this_proc(&r.task, plan, sys) {
                printer.show(Some(&r.task), &proc_fmt);
            }
        }
    }
    let printed = printer.did_stuff();
    printer.finish_empty(&fmt);
    (printer.out, printed)
}

/// The Cygwin/Git-Bash listing face of `ps -W` (niubash#993 S5):
/// PID PPID PGID WINPID TTY UID STIME COMMAND, PID == WINPID (WinuxCmd has
/// no second pid namespace), STIME as HH:MM:SS for same-day starts and
/// "Mon DD" otherwise, COMMAND the shell-mount spelling of the image path.
pub fn cygwin_spew(
    snap: &Snapshot,
    plan: &Plan,
    tz: &TimeZone,
    command_of: &dyn Fn(&Task) -> String,
) -> (Vec<u8>, bool) {
    let sys = &snap.sys;
    let mut recs: Vec<&Task> = snap.procs.iter().map(|r| &r.task).collect();
    recs.sort_by_key(|t| t.tgid);
    recs.retain(|t| want_this_proc(t, plan, sys));
    sort_tasks(&mut recs, &plan.sort_list, sys, |t| *t);
    let mut out = String::new();
    if plan.header_type != HEAD_NONE {
        out.push_str("      PID    PPID    PGID     WINPID   TTY         UID    STIME COMMAND\n");
    }
    let now = crate::winproc::filetime_to_unix(sys.now);
    let (noff, nname) = tz.at(now);
    let today = crate::date::DateTime::from_epoch(now, noff, nname);
    for t in &recs {
        let start = crate::winproc::filetime_to_unix(t.start);
        let (off, name) = tz.at(start);
        let st = crate::date::DateTime::from_epoch(start, off, name);
        let stime = if (st.year, st.month, st.day) == (today.year, today.month, today.day) {
            crate::date::strftime(&st, "%H:%M:%S")
        } else {
            crate::date::strftime(&st, "%b %e")
        };
        out.push_str(&format!(
            "{:9} {:7} {:7} {:10}  {:<8} {:7} {:>8} {}\n",
            t.tgid,
            t.ppid,
            t.pgid,
            t.tgid,
            t.tty_name,
            t.uid as i32,
            stime,
            command_of(t)
        ));
    }
    let printed = !recs.is_empty();
    (out.into_bytes(), printed)
}
