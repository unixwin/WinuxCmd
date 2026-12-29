//! procps-ng 4.0.4 `ps` output fields: the format-specifier table
//! (output.c format_array), the macro/AIX/short-sort tables, the field
//! renderers and sort keys over the Windows process model, and the
//! sort/format list builder (sortformat.c).
//!
//! Every upstream specifier is accepted. Fields with a Windows source
//! render real values; Linux-only facts (namespaces, cgroups, SELinux
//! labels, signal masks, code/stack addresses) render "-", the value
//! upstream itself prints when a fact is unavailable.

use super::model::{SysInfo, Task};
use crate::date::{strftime, DateTime, TimeZone};
use crate::winproc::{filetime_to_unix, TICKS_PER_SEC};

// ---- column flags (common.h CF_*) -------------------------------------

pub const CF_USER: u32 = 1;
pub const CF_LEFT: u32 = 2;
pub const CF_RIGHT: u32 = 3;
pub const CF_UNLIMITED: u32 = 4;
pub const CF_WCHAN: u32 = 5;
pub const CF_SIGNAL: u32 = 6;
pub const CF_JUST_MASK: u32 = 0x0f;
pub const CF_PIDMAX: u32 = 0x10;
pub const CF_PRINT_THREAD_ONLY: u32 = 0x1000_0000;
pub const CF_PRINT_PROCESS_ONLY: u32 = 0x2000_0000;
pub const CF_PRINT_EVERY_TIME: u32 = 0x4000_0000;
pub const CF_PRINT_AS_NEEDED: u32 = 0x8000_0000;
pub const CF_PRINT_MASK: u32 = 0xf000_0000;

const USER: u32 = CF_USER;
const LEFT: u32 = CF_LEFT;
const RIGHT: u32 = CF_RIGHT;
const UNLIMITED: u32 = CF_UNLIMITED;
const WCHAN: u32 = CF_WCHAN;
const SIGNAL: u32 = CF_SIGNAL;
const PIDMAX: u32 = CF_PIDMAX;
const TO: u32 = CF_PRINT_THREAD_ONLY;
const PO: u32 = CF_PRINT_PROCESS_ONLY;
const ET: u32 = CF_PRINT_EVERY_TIME;
const AN: u32 = CF_PRINT_AS_NEEDED;

// ---- vendors (common.h) -------------------------------------------------

pub const U98: u8 = 0;
const XXX: u8 = 1;
const DEC: u8 = 2;
pub const AIX: u8 = 3;
const SCO: u8 = 4;
const LNX: u8 = 5;
const BSD: u8 = 6;
const SUN: u8 = 7;
const HPU: u8 = 8;
const SGI: u8 = 9;
const SOE: u8 = 10;
const TST: u8 = 11;

/// Output buffer size (common.h OUTBUF_SIZE): the "unlimited" width.
pub const OUTBUF_SIZE: usize = 2 * 64 * 1024;

/// Digits of the largest pid (procps_pid_length()). Linux reads
/// /proc/sys/kernel/pid_max (4194304 -> 7 on current distributions);
/// Windows pids are bounded by the handle table and stay well within 7
/// digits, so the PIDMAX columns keep the modern Linux width.
pub const PID_LENGTH: usize = 7;

/// What a field renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// pr_nop: "-" (unprintable upstream too; hidden from `ps L`).
    Nop,
    /// A real upstream field with no Windows source: "-".
    Dash,
    Pcpu,
    Pmem,
    TLeft,
    TLeft2,
    TRight,
    TRight2,
    TUnlimited,
    TUnlimited2,
    Args,
    Comm,
    Fname,
    Etime,
    Etimes,
    C,
    Cp,
    Cuu,
    Cuc,
    Pgid,
    Ppid,
    Time,
    Times,
    Bsdtime,
    Vsz,
    Sz,
    Size,
    MSize,
    Priority,
    Opri,
    PriFoo,
    PriBar,
    PriBaz,
    Pri,
    PriApi,
    Nice,
    Class,
    RtPrio,
    Sched,
    Wchan,
    Tty8,
    Tty4,
    Stat,
    S,
    Flag,
    Bsdstart,
    Start,
    Lstart,
    Stime,
    Majflt,
    Minflt,
    Lim,
    Psr,
    SgiP,
    Rss,
    Uss,
    Sig,
    Uid,
    User,
    Gid,
    Group,
    Rbytes,
    Wbytes,
    Rops,
    Wops,
    Wcbytes,
    Procs,
    Tasks,
    Nlwp,
    Sess,
    Tpgid,
    Supgid,
    Supgrp,
    Exe,
}

/// One format_array row.
pub struct Spec {
    pub name: &'static str,
    pub head: &'static str,
    pub kind: Kind,
    pub width: usize,
    pub vendor: u8,
    pub flags: u32,
}

const fn s(
    name: &'static str,
    head: &'static str,
    kind: Kind,
    width: usize,
    vendor: u8,
    flags: u32,
) -> Spec {
    Spec {
        name,
        head,
        kind,
        width,
        vendor,
        flags,
    }
}

use Kind as K;

/// output.c format_array (procps-ng 4.0.4), alphabetical.
pub static FORMATS: &[Spec] = &[
    s("%cpu", "%CPU", K::Pcpu, 4, BSD, ET | RIGHT),
    s("%mem", "%MEM", K::Pmem, 4, BSD, PO | RIGHT),
    s("_left", "LLLLLLLL", K::TLeft, 8, TST, ET | LEFT),
    s("_left2", "L2L2L2L2", K::TLeft2, 8, TST, ET | LEFT),
    s("_right", "RRRRRRRRRRR", K::TRight, 11, TST, ET | RIGHT),
    s("_right2", "R2R2R2R2R2R", K::TRight2, 11, TST, ET | RIGHT),
    s("_unlimited", "U", K::TUnlimited, 16, TST, ET | UNLIMITED),
    s("_unlimited2", "U2", K::TUnlimited2, 16, TST, ET | UNLIMITED),
    s("acflag", "ACFLG", K::Nop, 5, XXX, AN | RIGHT),
    s("acflg", "ACFLG", K::Nop, 5, BSD, AN | RIGHT),
    s("addr", "ADDR", K::Nop, 4, XXX, AN | RIGHT),
    s("addr_1", "ADDR", K::Nop, 1, LNX, AN | LEFT),
    s("ag_id", "AGID", K::Dash, 5, LNX, AN | RIGHT),
    s("ag_nice", "AGNI", K::Dash, 4, LNX, AN | RIGHT),
    s("alarm", "ALARM", K::Nop, 5, LNX, AN | RIGHT),
    s("argc", "ARGC", K::Nop, 4, LNX, PO | RIGHT),
    s("args", "COMMAND", K::Args, 27, U98, PO | UNLIMITED),
    s("atime", "TIME", K::Time, 8, SOE, ET | RIGHT),
    s("blocked", "BLOCKED", K::Sig, 9, BSD, TO | SIGNAL),
    s("bnd", "BND", K::Nop, 1, AIX, TO | RIGHT),
    s("bsdstart", "START", K::Bsdstart, 6, LNX, ET | RIGHT),
    s("bsdtime", "TIME", K::Bsdtime, 6, LNX, ET | RIGHT),
    s("c", "C", K::C, 2, SUN, ET | RIGHT),
    s("caught", "CAUGHT", K::Sig, 9, BSD, TO | SIGNAL),
    s("cgname", "CGNAME", K::Dash, 27, LNX, PO | UNLIMITED),
    s("cgroup", "CGROUP", K::Dash, 27, LNX, PO | UNLIMITED),
    s("cgroupns", "CGROUPNS", K::Dash, 10, LNX, ET | RIGHT),
    s("class", "CLS", K::Class, 3, XXX, TO | LEFT),
    s("cls", "CLS", K::Class, 3, HPU, TO | RIGHT),
    s("cmaj_flt", "-", K::Nop, 1, LNX, AN | RIGHT),
    s("cmd", "CMD", K::Args, 27, DEC, PO | UNLIMITED),
    s("cmin_flt", "-", K::Nop, 1, LNX, AN | RIGHT),
    s("cnswap", "-", K::Nop, 1, LNX, AN | RIGHT),
    s("comm", "COMMAND", K::Comm, 15, U98, PO | UNLIMITED),
    s("command", "COMMAND", K::Args, 27, XXX, PO | UNLIMITED),
    s("context", "CONTEXT", K::Dash, 31, LNX, ET | LEFT),
    s("cp", "CP", K::Cp, 3, DEC, ET | RIGHT),
    s("cpu", "CPU", K::Nop, 3, BSD, AN | RIGHT),
    s("cpuid", "CPUID", K::Psr, 5, BSD, TO | RIGHT),
    s("cputime", "TIME", K::Time, 8, DEC, ET | RIGHT),
    s("cputimes", "TIME", K::Times, 8, LNX, ET | RIGHT),
    s("ctid", "CTID", K::Nop, 5, SUN, ET | RIGHT),
    s("cuc", "%CUC", K::Cuc, 7, XXX, AN | RIGHT),
    s("cursig", "CURSIG", K::Nop, 6, DEC, AN | RIGHT),
    s("cutime", "-", K::Nop, 1, LNX, AN | RIGHT),
    s("cuu", "%CUU", K::Cuu, 6, XXX, AN | RIGHT),
    s("cwd", "CWD", K::Nop, 3, LNX, AN | LEFT),
    s("drs", "DRS", K::Dash, 5, LNX, PO | RIGHT),
    s("dsiz", "DSIZ", K::Dash, 4, LNX, PO | RIGHT),
    s("egid", "EGID", K::Gid, 5, LNX, ET | RIGHT),
    s("egroup", "EGROUP", K::Group, 8, LNX, ET | USER),
    s("eip", "EIP", K::Dash, 16, LNX, TO | RIGHT),
    s("emul", "EMUL", K::Nop, 13, BSD, PO | LEFT),
    s("end_code", "E_CODE", K::Nop, 16, LNX, PO | RIGHT),
    s("environ", "ENVIRONMENT", K::Nop, 11, LNX, PO | UNLIMITED),
    s("esp", "ESP", K::Dash, 16, LNX, TO | RIGHT),
    s("etime", "ELAPSED", K::Etime, 11, U98, ET | RIGHT),
    s("etimes", "ELAPSED", K::Etimes, 7, BSD, ET | RIGHT),
    s("euid", "EUID", K::Uid, 5, LNX, ET | RIGHT),
    s("euser", "EUSER", K::User, 8, LNX, ET | USER),
    s("exe", "EXE", K::Exe, 27, LNX, PO | UNLIMITED),
    s("f", "F", K::Flag, 1, XXX, ET | RIGHT),
    s("fgid", "FGID", K::Gid, 5, LNX, ET | RIGHT),
    s("fgroup", "FGROUP", K::Group, 8, LNX, ET | USER),
    s("flag", "F", K::Flag, 1, DEC, ET | RIGHT),
    s("flags", "F", K::Flag, 1, BSD, ET | RIGHT),
    s("fname", "COMMAND", K::Fname, 8, SUN, PO | LEFT),
    s("fsgid", "FSGID", K::Gid, 5, LNX, ET | RIGHT),
    s("fsgroup", "FSGROUP", K::Group, 8, LNX, ET | USER),
    s("fsuid", "FSUID", K::Uid, 5, LNX, ET | RIGHT),
    s("fsuser", "FSUSER", K::User, 8, LNX, ET | USER),
    s("fuid", "FUID", K::Uid, 5, LNX, ET | RIGHT),
    s("fuser", "FUSER", K::User, 8, LNX, ET | USER),
    s("gid", "GID", K::Gid, 5, SUN, ET | RIGHT),
    s("group", "GROUP", K::Group, 8, U98, ET | USER),
    s("ignored", "IGNORED", K::Sig, 9, BSD, TO | SIGNAL),
    s("inblk", "INBLK", K::Nop, 5, BSD, AN | RIGHT),
    s("inblock", "INBLK", K::Nop, 5, DEC, AN | RIGHT),
    s("intpri", "PRI", K::Opri, 3, HPU, TO | RIGHT),
    s("ipcns", "IPCNS", K::Dash, 10, LNX, ET | RIGHT),
    s("jid", "JID", K::Nop, 1, SGI, PO | RIGHT),
    s("jobc", "JOBC", K::Nop, 4, XXX, AN | RIGHT),
    s("ktrace", "KTRACE", K::Nop, 8, BSD, AN | RIGHT),
    s("ktracep", "KTRACEP", K::Nop, 8, BSD, AN | RIGHT),
    s("label", "LABEL", K::Dash, 31, SGI, ET | LEFT),
    s("lastcpu", "C", K::Psr, 3, BSD, TO | RIGHT),
    s("lim", "LIM", K::Lim, 5, BSD, AN | RIGHT),
    s("login", "LOGNAME", K::Nop, 8, BSD, AN | LEFT),
    s("logname", "LOGNAME", K::Nop, 8, XXX, AN | LEFT),
    s("longtname", "TTY", K::Tty8, 8, DEC, PO | LEFT),
    s("lsession", "SESSION", K::Dash, 11, LNX, ET | LEFT),
    s("lstart", "STARTED", K::Lstart, 24, XXX, ET | RIGHT),
    s("luid", "LUID", K::Dash, 5, LNX, ET | RIGHT),
    s("luser", "LUSER", K::Nop, 8, LNX, ET | USER),
    s("lwp", "LWP", K::Tasks, 5, SUN, TO | PIDMAX | RIGHT),
    s("lxc", "LXC", K::Dash, 8, LNX, ET | LEFT),
    s("m_drs", "DRS", K::Dash, 5, LNX, PO | RIGHT),
    s("m_dt", "DT", K::Nop, 4, LNX, PO | RIGHT),
    s("m_lrs", "LRS", K::Nop, 5, LNX, PO | RIGHT),
    s("m_resident", "RES", K::Nop, 5, LNX, PO | RIGHT),
    s("m_share", "SHRD", K::Nop, 5, LNX, PO | RIGHT),
    s("m_size", "SIZE", K::MSize, 5, LNX, PO | RIGHT),
    s("m_swap", "SWAP", K::Nop, 5, LNX, PO | RIGHT),
    s("m_trs", "TRS", K::Dash, 5, LNX, PO | RIGHT),
    s("machine", "MACHINE", K::Dash, 31, LNX, ET | LEFT),
    s("maj_flt", "MAJFL", K::Majflt, 6, LNX, AN | RIGHT),
    s("majflt", "MAJFLT", K::Majflt, 6, XXX, AN | RIGHT),
    s("min_flt", "MINFL", K::Minflt, 6, LNX, AN | RIGHT),
    s("minflt", "MINFLT", K::Minflt, 6, XXX, AN | RIGHT),
    s("mntns", "MNTNS", K::Dash, 10, LNX, ET | RIGHT),
    s("msgrcv", "MSGRCV", K::Nop, 6, XXX, AN | RIGHT),
    s("msgsnd", "MSGSND", K::Nop, 6, XXX, AN | RIGHT),
    s("mwchan", "MWCHAN", K::Nop, 6, BSD, TO | WCHAN),
    s("netns", "NETNS", K::Dash, 10, LNX, ET | RIGHT),
    s("ni", "NI", K::Nice, 3, BSD, TO | RIGHT),
    s("nice", "NI", K::Nice, 3, U98, TO | RIGHT),
    s("nivcsw", "IVCSW", K::Nop, 5, XXX, AN | RIGHT),
    s("nlwp", "NLWP", K::Nlwp, 4, SUN, PO | RIGHT),
    s("nsignals", "NSIGS", K::Nop, 5, DEC, AN | RIGHT),
    s("nsigs", "NSIGS", K::Nop, 5, BSD, AN | RIGHT),
    s("nswap", "NSWAP", K::Nop, 5, XXX, AN | RIGHT),
    s("numa", "NUMA", K::Dash, 4, XXX, AN | RIGHT),
    s("nvcsw", "VCSW", K::Nop, 5, XXX, AN | RIGHT),
    s("nwchan", "WCHAN", K::Nop, 6, XXX, TO | RIGHT),
    s("oom", "OOM", K::Dash, 4, XXX, TO | RIGHT),
    s("oomadj", "OOMADJ", K::Dash, 5, XXX, TO | RIGHT),
    s("opri", "PRI", K::Opri, 3, SUN, TO | RIGHT),
    s("osz", "SZ", K::Nop, 2, SUN, PO | RIGHT),
    s("oublk", "OUBLK", K::Nop, 5, BSD, AN | RIGHT),
    s("oublock", "OUBLK", K::Nop, 5, DEC, AN | RIGHT),
    s("ouid", "OWNER", K::Dash, 5, LNX, ET | LEFT),
    s("p_ru", "P_RU", K::Nop, 6, BSD, AN | RIGHT),
    s("paddr", "PADDR", K::Nop, 6, BSD, AN | RIGHT),
    s("pagein", "PAGEIN", K::Majflt, 6, XXX, AN | RIGHT),
    s("pcpu", "%CPU", K::Pcpu, 4, U98, ET | RIGHT),
    s("pending", "PENDING", K::Sig, 9, BSD, ET | SIGNAL),
    s("pgid", "PGID", K::Pgid, 5, U98, PO | PIDMAX | RIGHT),
    s("pgrp", "PGRP", K::Pgid, 5, LNX, PO | PIDMAX | RIGHT),
    s("pid", "PID", K::Procs, 5, U98, PO | PIDMAX | RIGHT),
    s("pidns", "PIDNS", K::Dash, 10, LNX, ET | RIGHT),
    s("pmem", "%MEM", K::Pmem, 4, XXX, PO | RIGHT),
    s("poip", "-", K::Nop, 1, BSD, AN | RIGHT),
    s("policy", "POL", K::Class, 3, DEC, TO | LEFT),
    s("ppid", "PPID", K::Ppid, 5, U98, PO | PIDMAX | RIGHT),
    s("pri", "PRI", K::Pri, 3, XXX, TO | RIGHT),
    s("pri_api", "API", K::PriApi, 3, LNX, TO | RIGHT),
    s("pri_bar", "BAR", K::PriBar, 3, LNX, TO | RIGHT),
    s("pri_baz", "BAZ", K::PriBaz, 3, LNX, TO | RIGHT),
    s("pri_foo", "FOO", K::PriFoo, 3, LNX, TO | RIGHT),
    s("priority", "PRI", K::Priority, 3, LNX, TO | RIGHT),
    s("prmgrp", "PRMGRP", K::Nop, 12, HPU, PO | RIGHT),
    s("prmid", "PRMID", K::Nop, 12, HPU, PO | RIGHT),
    s("project", "PROJECT", K::Nop, 12, SUN, PO | LEFT),
    s("projid", "PROJID", K::Nop, 5, SUN, PO | RIGHT),
    s("pset", "PSET", K::Nop, 4, DEC, TO | RIGHT),
    s("psr", "PSR", K::Psr, 3, DEC, TO | RIGHT),
    s("pss", "PSS", K::Dash, 5, XXX, PO | RIGHT),
    s("psxpri", "PPR", K::Nop, 3, DEC, TO | RIGHT),
    s("rbytes", "RBYTES", K::Rbytes, 5, LNX, TO | RIGHT),
    s("rchars", "RCHARS", K::Rbytes, 5, LNX, TO | RIGHT),
    s("re", "RE", K::Nop, 3, BSD, AN | RIGHT),
    s("resident", "RES", K::Nop, 5, LNX, PO | RIGHT),
    s("rgid", "RGID", K::Gid, 5, XXX, ET | RIGHT),
    s("rgroup", "RGROUP", K::Group, 8, U98, ET | USER),
    s("rlink", "RLINK", K::Nop, 8, BSD, AN | RIGHT),
    s("rops", "ROPS", K::Rops, 5, LNX, TO | RIGHT),
    s("rss", "RSS", K::Rss, 5, XXX, PO | RIGHT),
    s("rssize", "RSS", K::Rss, 5, DEC, PO | RIGHT),
    s("rsz", "RSZ", K::Rss, 5, BSD, PO | RIGHT),
    s("rtprio", "RTPRIO", K::RtPrio, 6, BSD, TO | RIGHT),
    s("ruid", "RUID", K::Uid, 5, XXX, ET | RIGHT),
    s("ruser", "RUSER", K::User, 8, U98, ET | USER),
    s("s", "S", K::S, 1, SUN, TO | LEFT),
    s("sched", "SCH", K::Sched, 3, AIX, TO | RIGHT),
    s("scnt", "SCNT", K::Nop, 4, DEC, AN | RIGHT),
    s("scount", "SC", K::Nop, 4, AIX, AN | RIGHT),
    s("seat", "SEAT", K::Dash, 11, LNX, ET | LEFT),
    s("sess", "SESS", K::Sess, 5, XXX, PO | PIDMAX | RIGHT),
    s("session", "SESS", K::Sess, 5, LNX, PO | PIDMAX | RIGHT),
    s("sgi_p", "P", K::SgiP, 1, LNX, TO | RIGHT),
    s("sgi_rss", "RSS", K::Rss, 4, LNX, PO | LEFT),
    s("sgid", "SGID", K::Gid, 5, LNX, ET | RIGHT),
    s("sgroup", "SGROUP", K::Group, 8, LNX, ET | USER),
    s("share", "-", K::Nop, 1, LNX, PO | RIGHT),
    s("sid", "SID", K::Sess, 5, XXX, PO | PIDMAX | RIGHT),
    s("sig", "PENDING", K::Sig, 9, XXX, ET | SIGNAL),
    s("sig_block", "BLOCKED", K::Sig, 9, LNX, TO | SIGNAL),
    s("sig_catch", "CATCHED", K::Sig, 9, LNX, TO | SIGNAL),
    s("sig_ignore", "IGNORED", K::Sig, 9, LNX, TO | SIGNAL),
    s("sig_pend", "SIGNAL", K::Sig, 9, LNX, ET | SIGNAL),
    s("sigcatch", "CAUGHT", K::Sig, 9, XXX, TO | SIGNAL),
    s("sigignore", "IGNORED", K::Sig, 9, XXX, TO | SIGNAL),
    s("sigmask", "BLOCKED", K::Sig, 9, XXX, TO | SIGNAL),
    s("size", "SIZE", K::Size, 5, SCO, PO | RIGHT),
    s("sl", "SL", K::Nop, 3, XXX, AN | RIGHT),
    s("slice", "SLICE", K::Dash, 31, LNX, ET | LEFT),
    s("spid", "SPID", K::Tasks, 5, SGI, TO | PIDMAX | RIGHT),
    s("stackp", "STACKP", K::Dash, 16, LNX, PO | RIGHT),
    s("start", "STARTED", K::Start, 8, XXX, ET | RIGHT),
    s("start_code", "S_CODE", K::Nop, 16, LNX, PO | RIGHT),
    s("start_stack", "STACKP", K::Dash, 16, LNX, PO | RIGHT),
    s("start_time", "START", K::Stime, 5, LNX, ET | RIGHT),
    s("stat", "STAT", K::Stat, 4, BSD, TO | LEFT),
    s("state", "S", K::S, 1, XXX, TO | LEFT),
    s("status", "STATUS", K::Nop, 6, DEC, AN | RIGHT),
    s("stime", "STIME", K::Stime, 5, XXX, ET | RIGHT),
    s("suid", "SUID", K::Uid, 5, LNX, ET | RIGHT),
    s("supgid", "SUPGID", K::Supgid, 20, LNX, PO | UNLIMITED),
    s("supgrp", "SUPGRP", K::Supgrp, 40, LNX, PO | UNLIMITED),
    s("suser", "SUSER", K::User, 8, LNX, ET | USER),
    s("svgid", "SVGID", K::Gid, 5, XXX, ET | RIGHT),
    s("svgroup", "SVGROUP", K::Group, 8, LNX, ET | USER),
    s("svuid", "SVUID", K::Uid, 5, XXX, ET | RIGHT),
    s("svuser", "SVUSER", K::User, 8, LNX, ET | USER),
    s("systime", "SYSTEM", K::Nop, 6, DEC, ET | RIGHT),
    s("sz", "SZ", K::Sz, 5, HPU, PO | RIGHT),
    s("taskid", "TASKID", K::Nop, 5, SUN, TO | PIDMAX | RIGHT),
    s("tdev", "TDEV", K::Nop, 4, XXX, AN | RIGHT),
    s("tgid", "TGID", K::Procs, 5, LNX, PO | PIDMAX | RIGHT),
    s("thcount", "THCNT", K::Nlwp, 5, AIX, PO | RIGHT),
    s("tid", "TID", K::Tasks, 5, AIX, TO | PIDMAX | RIGHT),
    s("time", "TIME", K::Time, 8, U98, ET | RIGHT),
    s("timens", "TIMENS", K::Dash, 10, LNX, ET | RIGHT),
    s("timeout", "TMOUT", K::Nop, 5, LNX, AN | RIGHT),
    s("times", "TIME", K::Times, 8, LNX, ET | RIGHT),
    s("tmout", "TMOUT", K::Nop, 5, LNX, AN | RIGHT),
    s("tname", "TTY", K::Tty8, 8, DEC, PO | LEFT),
    s("tpgid", "TPGID", K::Tpgid, 5, XXX, PO | PIDMAX | RIGHT),
    s("trs", "TRS", K::Dash, 4, AIX, PO | RIGHT),
    s("trss", "TRSS", K::Dash, 4, BSD, PO | RIGHT),
    s("tsess", "TSESS", K::Nop, 5, BSD, PO | PIDMAX | RIGHT),
    s("tsession", "TSESS", K::Nop, 5, DEC, PO | PIDMAX | RIGHT),
    s("tsid", "TSID", K::Nop, 5, BSD, PO | PIDMAX | RIGHT),
    s("tsig", "PENDING", K::Sig, 9, BSD, ET | SIGNAL),
    s("tsiz", "TSIZ", K::Dash, 4, BSD, PO | RIGHT),
    s("tt", "TT", K::Tty8, 8, BSD, PO | LEFT),
    s("tty", "TT", K::Tty8, 8, U98, PO | LEFT),
    s("tty4", "TTY", K::Tty4, 4, LNX, PO | LEFT),
    s("tty8", "TTY", K::Tty8, 8, LNX, PO | LEFT),
    s("u_procp", "UPROCP", K::Nop, 6, DEC, AN | RIGHT),
    s("ucmd", "CMD", K::Comm, 15, DEC, PO | UNLIMITED),
    s("ucomm", "COMMAND", K::Comm, 15, XXX, PO | UNLIMITED),
    s("uid", "UID", K::Uid, 5, XXX, ET | RIGHT),
    s("uid_hack", "UID", K::User, 8, XXX, ET | USER),
    s("umask", "UMASK", K::Nop, 5, DEC, AN | RIGHT),
    s("uname", "USER", K::User, 8, DEC, ET | USER),
    s("unit", "UNIT", K::Dash, 31, LNX, ET | LEFT),
    s("upr", "UPR", K::Nop, 3, BSD, TO | RIGHT),
    s("uprocp", "UPROCP", K::Nop, 8, BSD, AN | RIGHT),
    s("user", "USER", K::User, 8, U98, ET | USER),
    s("userns", "USERNS", K::Dash, 10, LNX, ET | RIGHT),
    s("usertime", "USER", K::Nop, 4, DEC, ET | RIGHT),
    s("usrpri", "UPR", K::Nop, 3, DEC, TO | RIGHT),
    s("uss", "USS", K::Uss, 5, XXX, PO | RIGHT),
    s("util", "C", K::C, 2, SGI, ET | RIGHT),
    s("utime", "UTIME", K::Nop, 6, LNX, ET | RIGHT),
    s("utsns", "UTSNS", K::Dash, 10, LNX, ET | RIGHT),
    s("uunit", "UUNIT", K::Dash, 31, LNX, ET | LEFT),
    s("vm_data", "DATA", K::Nop, 5, LNX, PO | RIGHT),
    s("vm_exe", "EXE", K::Nop, 5, LNX, PO | RIGHT),
    s("vm_lib", "LIB", K::Nop, 5, LNX, PO | RIGHT),
    s("vm_lock", "LCK", K::Nop, 3, LNX, PO | RIGHT),
    s("vm_stack", "STACK", K::Nop, 5, LNX, PO | RIGHT),
    s("vsize", "VSZ", K::Vsz, 6, DEC, PO | RIGHT),
    s("vsz", "VSZ", K::Vsz, 6, U98, PO | RIGHT),
    s("wbytes", "WBYTES", K::Wbytes, 5, LNX, TO | RIGHT),
    s("wcbytes", "WCBYTES", K::Wcbytes, 5, LNX, TO | RIGHT),
    s("wchan", "WCHAN", K::Wchan, 6, XXX, TO | WCHAN),
    s("wchars", "WCHARS", K::Wbytes, 5, LNX, TO | RIGHT),
    s("wname", "WCHAN", K::Wchan, 6, SGI, TO | WCHAN),
    s("wops", "WOPS", K::Wops, 5, LNX, TO | RIGHT),
    s("xstat", "XSTAT", K::Nop, 5, BSD, AN | RIGHT),
    s("zone", "ZONE", K::Dash, 31, SUN, ET | LEFT),
    s("zoneid", "ZONEID", K::Nop, 31, SUN, ET | RIGHT),
];

/// output.c macro_array.
static MACROS: &[(&str, &str)] = &[
    ("DFMT", "pid,tname,state,cputime,cmd"),
    ("DefBSD", "pid,tname,stat,bsdtime,args"),
    ("DefSysV", "pid,tname,time,cmd"),
    ("END_BSD", "state,tname,cputime,comm"),
    ("END_SYS5", "state,tname,time,command"),
    ("F5FMT", "uname,pid,ppid,c,start,tname,time,cmd"),
    ("FB_", "pid,tt,stat,time,command"),
    ("FB_j", "user,pid,ppid,pgid,sess,jobc,stat,tt,time,command"),
    (
        "FB_l",
        "uid,pid,ppid,cpu,pri,nice,vsz,rss,wchan,stat,tt,time,command",
    ),
    (
        "FB_u",
        "user,pid,pcpu,pmem,vsz,rss,tt,stat,start,time,command",
    ),
    (
        "FB_v",
        "pid,stat,time,sl,re,pagein,vsz,rss,lim,tsiz,pcpu,pmem,command",
    ),
    ("FD_", "pid,tty,time,comm"),
    ("FD_f", "user,pid,ppid,start_time,tty,time,comm"),
    ("FD_fj", "user,pid,ppid,start_time,tty,time,pgid,sid,comm"),
    ("FD_j", "pid,tty,time,pgid,sid,comm"),
    (
        "FD_l",
        "flags,state,uid,pid,ppid,priority,nice,vsz,wchan,tty,time,comm",
    ),
    (
        "FD_lj",
        "flags,state,uid,pid,ppid,priority,nice,vsz,wchan,tty,time,pgid,sid,comm",
    ),
    (
        "FL5FMT",
        "f,state,uid,pid,ppid,pcpu,pri,nice,rss,wchan,start,time,command",
    ),
    ("FLASK_context", "pid,context,command"),
    ("HP_", "pid,tty,time,comm"),
    ("HP_f", "user,pid,ppid,cpu,stime,tty,time,args"),
    (
        "HP_fl",
        "flags,state,user,pid,ppid,cpu,intpri,nice,addr,sz,wchan,stime,tty,time,args",
    ),
    (
        "HP_l",
        "flags,state,uid,pid,ppid,cpu,intpri,nice,addr,sz,wchan,tty,time,comm",
    ),
    ("J390", "pid,sid,pgrp,tname,atime,args"),
    (
        "JFMT",
        "user,pid,ppid,pgid,sess,jobc,state,tname,cputime,command",
    ),
    (
        "L5FMT",
        "f,state,uid,pid,ppid,c,pri,nice,addr,sz,wchan,tt,time,ucmd",
    ),
    (
        "LFMT",
        "uid,pid,ppid,cp,pri,nice,vsz,rss,wchan,state,tname,cputime,command",
    ),
    (
        "OL_X",
        "pid,start_stack,esp,eip,timeout,alarm,stat,tname,bsdtime,args",
    ),
    (
        "OL_j",
        "ppid,pid,pgid,sid,tname,tpgid,stat,uid,bsdtime,args",
    ),
    (
        "OL_l",
        "flags,uid,pid,ppid,priority,nice,vsz,rss,wchan,stat,tname,bsdtime,args",
    ),
    (
        "OL_m",
        "pid,tname,majflt,minflt,m_trs,m_drs,m_size,m_swap,rss,m_share,vm_lib,m_dt,args",
    ),
    (
        "OL_s",
        "uid,pid,pending,sig_block,sig_ignore,caught,stat,tname,bsdtime,args",
    ),
    (
        "OL_u",
        "user,pid,pcpu,pmem,vsz,rss,tname,stat,start_time,bsdtime,args",
    ),
    (
        "OL_v",
        "pid,tname,stat,bsdtime,maj_flt,m_trs,m_drs,rss,pmem,args",
    ),
    ("RD_", "pid,tname,state,bsdtime,comm"),
    ("RD_f", "uid,pid,ppid,start_time,tname,bsdtime,args"),
    (
        "RD_fj",
        "uid,pid,ppid,start_time,tname,bsdtime,pgid,sid,args",
    ),
    ("RD_j", "pid,tname,state,bsdtime,pgid,sid,comm"),
    (
        "RD_l",
        "flags,state,uid,pid,ppid,priority,nice,wchan,tname,bsdtime,comm",
    ),
    (
        "RD_lj",
        "flags,state,uid,pid,ppid,priority,nice,wchan,tname,bsdtime,pgid,sid,comm",
    ),
    (
        "RUSAGE",
        "minflt,majflt,nswap,inblock,oublock,msgsnd,msgrcv,nsigs,nvcsw,nivcsw",
    ),
    ("SCHED", "user,pcpu,pri,usrpri,nice,psxpri,psr,policy,pset"),
    (
        "SFMT",
        "uid,pid,cursig,sig,sigmask,sigignore,sigcatch,stat,tname,command",
    ),
    ("Std_f", "uid_hack,pid,ppid,c,stime,tname,time,cmd"),
    (
        "Std_fl",
        "f,s,uid_hack,pid,ppid,c,opri,ni,addr,sz,wchan,stime,tname,time,cmd",
    ),
    (
        "Std_l",
        "f,s,uid,pid,ppid,c,opri,ni,addr,sz,wchan,tname,time,ucmd",
    ),
    ("THREAD", "user,pcpu,pri,scnt,wchan,usertime,systime"),
    (
        "UFMT",
        "uname,pid,pcpu,pmem,vsz,rss,tt,state,start,time,command",
    ),
    (
        "VFMT",
        "pid,tt,state,time,sl,pagein,vsz,rss,pcpu,pmem,command",
    ),
];

/// output.c aix_array: %-descriptor -> (spec, header).
static AIX_CODES: &[(char, &str, &str)] = &[
    ('C', "pcpu", "%CPU"),
    ('G', "group", "GROUP"),
    ('P', "ppid", "PPID"),
    ('U', "user", "USER"),
    ('a', "args", "COMMAND"),
    ('c', "comm", "COMMAND"),
    ('g', "rgroup", "RGROUP"),
    ('n', "nice", "NI"),
    ('p', "pid", "PID"),
    ('r', "pgid", "PGID"),
    ('t', "etime", "ELAPSED"),
    ('u', "ruser", "RUSER"),
    ('x', "time", "TIME"),
    ('y', "tty", "TTY"),
    ('z', "vsz", "VSZ"),
];

/// output.c shortsort_array: O/k short sort codes.
static SHORT_SORTS: &[(char, &str)] = &[
    ('C', "pcpu"),
    ('G', "tpgid"),
    ('J', "cstime"),
    ('M', "maj_flt"),
    ('N', "cmaj_flt"),
    ('P', "ppid"),
    ('R', "resident"),
    ('S', "share"),
    ('T', "start_time"),
    ('U', "uid"),
    ('c', "cmd"),
    ('f', "flags"),
    ('g', "pgrp"),
    ('j', "cutime"),
    ('k', "utime"),
    ('m', "min_flt"),
    ('n', "cmin_flt"),
    ('o', "session"),
    ('p', "pid"),
    ('r', "rss"),
    ('s', "size"),
    ('t', "tty"),
    ('u', "user"),
    ('v', "vsize"),
    ('y', "priority"),
];

pub fn search_format(name: &str) -> Option<&'static Spec> {
    FORMATS.iter().find(|s| s.name == name)
}

pub fn search_macro(name: &str) -> Option<&'static str> {
    MACROS.iter().find(|m| m.0 == name).map(|m| m.1)
}

/// `ps L`: every printable specifier and its header (print_format_specifiers).
pub fn format_specifier_listing() -> String {
    let mut out = String::new();
    for s in FORMATS {
        if s.kind == Kind::Nop {
            continue;
        }
        let name: String = s.name.chars().take(12).collect();
        let head: String = s.head.chars().take(8).collect();
        out.push_str(&format!("{name:<12} {head:<8}\n"));
    }
    out
}

/// One output column (format_node).
#[derive(Clone, Debug)]
pub struct FmtNode {
    pub name: String,
    pub kind: Kind,
    pub width: usize,
    /// format_struct.vendor; upstream reads it only in defer_sf_option's
    /// advisory Unix98 check, whose verdict is ignored.
    #[allow(dead_code)]
    pub vendor: u8,
    pub flags: u32,
    /// AIX literal text (format_node.pr == NULL).
    pub filler: bool,
    /// Thread/process split replaced the printer by pr_nop.
    pub nop: bool,
}

impl FmtNode {
    pub fn has_pr(&self) -> bool {
        !self.filler
    }
}

/// What a sort key compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    None,
    Pcpu,
    Rss,
    Uss,
    Vsz,
    Private,
    Cmdline,
    Comm,
    Elapsed,
    Cpu,
    Pgid,
    Ppid,
    Tgid,
    Tid,
    Sid,
    Tpgid,
    Nlwp,
    Priority,
    Nice,
    Sched,
    RtPrio,
    Wchan,
    TtyName,
    State,
    Flags,
    Start,
    MajFlt,
    MinFlt,
    Uid,
    User,
    Gid,
    Group,
    ReadBytes,
    WriteBytes,
    ReadOps,
    WriteOps,
    Exe,
    Supgid,
    Supgrp,
}

/// The sort item of a specifier (format_struct.sr).
pub fn sort_key_of(spec: &Spec) -> SortKey {
    match spec.name {
        "resident" | "m_resident" => return SortKey::Rss,
        "vm_data" => return SortKey::Private,
        "utime" | "cutime" => return SortKey::Cpu,
        _ => {}
    }
    match spec.kind {
        K::Pcpu | K::C | K::Cp | K::Cuu | K::Cuc => SortKey::Pcpu,
        K::Pmem | K::Rss => SortKey::Rss,
        K::Uss => SortKey::Uss,
        K::Args => SortKey::Cmdline,
        K::Comm | K::Fname => SortKey::Comm,
        K::Etime | K::Etimes => SortKey::Elapsed,
        K::Time | K::Times | K::Bsdtime => SortKey::Cpu,
        K::Pgid => SortKey::Pgid,
        K::Ppid => SortKey::Ppid,
        K::Procs => SortKey::Tgid,
        K::Tasks => SortKey::Tid,
        K::Sess => SortKey::Sid,
        K::Tpgid => SortKey::Tpgid,
        K::Nlwp => SortKey::Nlwp,
        K::Vsz | K::Sz | K::MSize => SortKey::Vsz,
        K::Size => SortKey::Private,
        K::Priority | K::Opri | K::PriFoo | K::PriBar | K::PriBaz | K::Pri | K::PriApi => {
            SortKey::Priority
        }
        K::Nice => SortKey::Nice,
        K::Class | K::Sched => SortKey::Sched,
        K::RtPrio => SortKey::RtPrio,
        K::Wchan => SortKey::Wchan,
        K::Tty8 | K::Tty4 => SortKey::TtyName,
        K::Stat | K::S | K::SgiP => SortKey::State,
        K::Flag => SortKey::Flags,
        K::Bsdstart | K::Start | K::Lstart | K::Stime => SortKey::Start,
        K::Majflt => SortKey::MajFlt,
        K::Minflt => SortKey::MinFlt,
        K::Uid => SortKey::Uid,
        K::User => SortKey::User,
        K::Gid => SortKey::Gid,
        K::Group => SortKey::Group,
        K::Rbytes => SortKey::ReadBytes,
        K::Wbytes | K::Wcbytes => SortKey::WriteBytes,
        K::Rops => SortKey::ReadOps,
        K::Wops => SortKey::WriteOps,
        K::Exe => SortKey::Exe,
        K::Supgid => SortKey::Supgid,
        K::Supgrp => SortKey::Supgrp,
        _ => SortKey::None,
    }
}

/// One sort level (sort_node).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortNode {
    pub key: SortKey,
    pub reverse: bool,
}

fn elapsed_ticks(t: &Task, sys: &SysInfo) -> u64 {
    if t.start == 0 || sys.now <= t.start {
        0
    } else {
        sys.now - t.start
    }
}

/// %CPU over the task's lifetime in per-mille (value_this_proc_pcpu).
fn pcpu_permille(t: &Task, sys: &SysInfo) -> u64 {
    let elapsed = elapsed_ticks(t, sys);
    if elapsed == 0 {
        0
    } else {
        (u128::from(t.cpu) * 1000 / u128::from(elapsed)) as u64
    }
}

/// Compare two tasks by one key (ascending).
pub fn compare(key: SortKey, a: &Task, b: &Task, sys: &SysInfo) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match key {
        SortKey::None => Ordering::Equal,
        SortKey::Pcpu => pcpu_permille(a, sys).cmp(&pcpu_permille(b, sys)),
        SortKey::Rss => a.rss_kib.cmp(&b.rss_kib),
        SortKey::Uss => a.uss_kib.cmp(&b.uss_kib),
        SortKey::Vsz => a.vsz_kib.cmp(&b.vsz_kib),
        SortKey::Private => a.private_kib.cmp(&b.private_kib),
        SortKey::Cmdline => cmdline_text(a).cmp(&cmdline_text(b)),
        SortKey::Comm => a.comm.cmp(&b.comm),
        SortKey::Elapsed => elapsed_ticks(a, sys).cmp(&elapsed_ticks(b, sys)),
        SortKey::Cpu => a.cpu.cmp(&b.cpu),
        SortKey::Pgid => a.pgid.cmp(&b.pgid),
        SortKey::Ppid => a.ppid.cmp(&b.ppid),
        SortKey::Tgid => a.tgid.cmp(&b.tgid),
        SortKey::Tid => a.tid.cmp(&b.tid),
        SortKey::Sid => a.sid.cmp(&b.sid),
        SortKey::Tpgid => a.tpgid.cmp(&b.tpgid),
        SortKey::Nlwp => a.nlwp.cmp(&b.nlwp),
        SortKey::Priority => a.priority.cmp(&b.priority),
        SortKey::Nice => a.nice.cmp(&b.nice),
        SortKey::Sched => a.sched.cmp(&b.sched),
        SortKey::RtPrio => a.rtprio.cmp(&b.rtprio),
        SortKey::Wchan => a.wchan.cmp(&b.wchan),
        SortKey::TtyName => a.tty_name.cmp(&b.tty_name),
        SortKey::State => a.state.cmp(&b.state),
        SortKey::Flags => a.flags.cmp(&b.flags),
        SortKey::Start => a.start.cmp(&b.start),
        SortKey::MajFlt => a.maj_flt.cmp(&b.maj_flt),
        SortKey::MinFlt => a.min_flt.cmp(&b.min_flt),
        SortKey::Uid => a.uid.cmp(&b.uid),
        SortKey::User => a.user.cmp(&b.user),
        SortKey::Gid => a.gid.cmp(&b.gid),
        SortKey::Group => a.group.cmp(&b.group),
        SortKey::ReadBytes => a.read_bytes.cmp(&b.read_bytes),
        SortKey::WriteBytes => a.write_bytes.cmp(&b.write_bytes),
        SortKey::ReadOps => a.read_ops.cmp(&b.read_ops),
        SortKey::WriteOps => a.write_ops.cmp(&b.write_ops),
        SortKey::Exe => a.exe.cmp(&b.exe),
        SortKey::Supgid => a.supgids.cmp(&b.supgids),
        SortKey::Supgrp => a.supgroups.cmp(&b.supgroups),
    }
}

/// Stable multi-key sort: `keys` most significant first (the order the
/// user wrote them), applied least significant first like upstream's
/// sequence of procps_pids_sort calls.
pub fn sort_tasks<T>(
    items: &mut [T],
    keys: &[SortNode],
    sys: &SysInfo,
    task: impl Fn(&T) -> &Task,
) {
    for node in keys.iter().rev() {
        items.sort_by(|a, b| {
            let o = compare(node.key, task(a), task(b), sys);
            if node.reverse {
                o.reverse()
            } else {
                o
            }
        });
    }
}

/// The command line as `args` shows it: "[comm]" when unavailable,
/// "[comm] <defunct>" for a zombie.
pub fn cmdline_text(t: &Task) -> String {
    if t.state == 'Z' {
        format!("[{}] <defunct>", t.comm)
    } else if t.cmdline.is_empty() {
        format!("[{}]", t.comm)
    } else {
        t.cmdline.clone()
    }
}

// ---- rendering ----------------------------------------------------------

/// Display cells of one character (wcwidth approximation, the same model
/// as ls.rs display_width).
pub fn char_cells(c: char) -> usize {
    let u = c as u32;
    if (0x300..=0x36f).contains(&u) {
        0
    } else if u >= 0x1100
        && (u <= 0x115f
            || (0x2e80..=0xa4cf).contains(&u)
            || (0xac00..=0xd7a3).contains(&u)
            || (0xf900..=0xfaff).contains(&u)
            || (0xfe30..=0xfe6f).contains(&u)
            || (0xff00..=0xff60).contains(&u)
            || (0xffe0..=0xffe6).contains(&u)
            || (0x1f300..=0x1f64f).contains(&u)
            || (0x20000..=0x2fffd).contains(&u)
            || (0x30000..=0x3fffd).contains(&u))
    {
        2
    } else {
        1
    }
}

pub fn str_cells(s: &str) -> usize {
    s.chars().map(char_cells).sum()
}

/// escape_str_utf8: non-printable characters become '?', the copy stops
/// when the next character would exceed `maxcells`. Returns the text and
/// the cells used.
pub fn escape_str(src: &str, maxcells: usize) -> (String, usize) {
    let mut out = String::new();
    let mut cells = 0usize;
    for c in src.chars() {
        let (ch, w) = if c.is_control() {
            ('?', 1)
        } else {
            (c, char_cells(c))
        };
        if cells + w > maxcells {
            break;
        }
        out.push(ch);
        cells += w;
    }
    (out, cells)
}

/// Per-row rendering context (the output.c globals a pr_* function reads).
pub struct RenderCtx<'a> {
    pub sys: &'a SysInfo,
    pub tz: &'a TimeZone,
    pub max_rightward: usize,
    pub forest_type: u8,
    pub forest_prefix: &'a [u8],
    pub bsd_c: bool,
    pub bsd_e: bool,
    pub unix_f: bool,
    pub user_is_number: bool,
    pub lines_to_next_header: i64,
    pub lstart_format: Option<&'a str>,
}

impl RenderCtx<'_> {
    fn local(&self, epoch: i64) -> DateTime {
        let (offset, name) = self.tz.at(epoch);
        DateTime::from_epoch(epoch, offset, name)
    }

    fn now_epoch(&self) -> i64 {
        filetime_to_unix(self.sys.now)
    }
}

/// forest_helper(): the ASCII-art prefix of the args/comm/fname columns.
fn forest_helper(rc: &RenderCtx) -> (String, usize) {
    let mut out = String::new();
    let mut rightward = rc.max_rightward.min(OUTBUF_SIZE - 1);
    if rc.forest_prefix.is_empty() {
        return (out, 0);
    }
    let unixy = rc.forest_type == b'u';
    for &c in rc.forest_prefix {
        let piece = if unixy {
            if rightward < 2 {
                break;
            }
            "  "
        } else {
            if rightward < 4 {
                break;
            }
            match c {
                b'L' | b'+' => " \\_ ",
                b'|' => " |  ",
                _ => "    ",
            }
        };
        out.push_str(piece);
        rightward -= piece.len();
    }
    let n = out.len();
    (out, n)
}

fn fmt_dhms(total: u64, days_prefix: bool) -> String {
    let ss = total % 60;
    let mut t = total / 60;
    let mm = t % 60;
    t /= 60;
    let hh = t % 24;
    let dd = t / 24;
    let mut out = String::new();
    if days_prefix {
        // etime: [[dd-]hh:]mm:ss
        if dd > 0 {
            out.push_str(&format!("{dd}-"));
        }
        if dd > 0 || hh > 0 {
            out.push_str(&format!("{hh:02}:"));
        }
        out.push_str(&format!("{mm:02}:{ss:02}"));
    } else {
        // time: [dd-]hh:mm:ss
        if dd > 0 {
            out.push_str(&format!("{dd}-"));
        }
        out.push_str(&format!("{hh:02}:{mm:02}:{ss:02}"));
    }
    out
}

/// ctime(3) of an epoch in the render zone: "Www Mmm dd hh:mm:ss yyyy".
fn ctime(rc: &RenderCtx, epoch: i64) -> String {
    let dt = rc.local(epoch);
    strftime(&dt, "%a %b %e %H:%M:%S %Y")
}

fn name_or_id(rc: &RenderCtx, name: &str, id: u32) -> (String, usize) {
    if !rc.user_is_number && !name.is_empty() {
        let (text, cells) = escape_str(name, OUTBUF_SIZE);
        if cells <= rc.max_rightward {
            return (text, cells);
        }
        // Truncate with '+' unless the cut falls on a multibyte character.
        let chars: Vec<char> = text.chars().collect();
        let mut kept = String::new();
        let mut used = 0usize;
        for &c in &chars {
            let w = char_cells(c);
            if used + w > rc.max_rightward.saturating_sub(1) {
                break;
            }
            kept.push(c);
            used += w;
        }
        if rc.max_rightward >= 1 && kept.is_ascii() {
            kept.push('+');
            return (kept, used + 1);
        }
    }
    let s = id.to_string();
    let n = s.len();
    (s, n)
}

fn plain(s: String) -> (String, usize) {
    let n = str_cells(&s);
    (s, n)
}

/// Render one field of one task. Returns (text, cells).
pub fn render(kind: Kind, t: &Task, rc: &RenderCtx) -> (String, usize) {
    let sys = rc.sys;
    match kind {
        K::Nop | K::Dash | K::Psr | K::Sig => plain("-".into()),
        K::Lim => plain("xx".into()),
        K::Pcpu => {
            let p = pcpu_permille(t, sys);
            if p > 999 {
                plain(format!("{}", p / 10))
            } else {
                plain(format!("{}.{}", p / 10, p % 10))
            }
        }
        K::C => {
            let elapsed = elapsed_ticks(t, sys);
            let mut p = if elapsed == 0 {
                0
            } else {
                (u128::from(t.cpu) * 100 / u128::from(elapsed)) as u64
            };
            if p > 99 {
                p = 99;
            }
            plain(format!("{p:2}"))
        }
        K::Cp => {
            let p = pcpu_permille(t, sys).min(999);
            plain(format!("{p:3}"))
        }
        K::Cuu | K::Cuc => {
            let elapsed = elapsed_ticks(t, sys);
            let mut cu = if elapsed == 0 {
                0.0
            } else {
                t.cpu as f64 * 100.0 / elapsed as f64
            };
            if cu > 99.0 {
                cu = 99.999;
            }
            plain(format!("{cu:.3}"))
        }
        K::Pmem => {
            let p = (t.rss_kib * 1000)
                .checked_div(sys.mem_total_kib)
                .map_or(0, |v| v.min(999));
            plain(format!("{:2}.{}", p / 10, p % 10))
        }
        K::TLeft | K::TLeft2 | K::TRight | K::TRight2 | K::TUnlimited | K::TUnlimited2 => {
            test_field(kind, rc)
        }
        K::Args => {
            let (mut out, mut used) = forest_helper(rc);
            let mut rightward = rc.max_rightward.saturating_sub(used);
            let body = if rc.bsd_c {
                t.comm.clone()
            } else {
                cmdline_text(t)
            };
            let (text, cells) = escape_str(&body, rightward);
            out.push_str(&text);
            used += cells;
            rightward -= cells;
            append_environ(&mut out, &mut used, &mut rightward, t, rc);
            (out, used)
        }
        K::Comm => {
            let (mut out, mut used) = forest_helper(rc);
            let mut rightward = rc.max_rightward.saturating_sub(used);
            let body = if rc.unix_f {
                cmdline_text(t)
            } else {
                t.comm.clone()
            };
            let (text, cells) = escape_str(&body, rightward);
            out.push_str(&text);
            used += cells;
            rightward -= cells;
            append_environ(&mut out, &mut used, &mut rightward, t, rc);
            (out, used)
        }
        K::Fname => {
            let (mut out, used) = forest_helper(rc);
            let room = rc.max_rightward.saturating_sub(used).min(8);
            let (text, cells) = escape_str(&t.comm, room);
            out.push_str(&text);
            (out, used + cells)
        }
        K::Etime => plain(fmt_dhms(elapsed_ticks(t, sys) / TICKS_PER_SEC, true)),
        K::Etimes => plain(format!("{}", elapsed_ticks(t, sys) / TICKS_PER_SEC)),
        K::Time => plain(fmt_dhms(t.cpu / TICKS_PER_SEC, false)),
        K::Times => plain(format!("{}", t.cpu / TICKS_PER_SEC)),
        K::Bsdtime => {
            let u = t.cpu / TICKS_PER_SEC;
            plain(format!("{:3}:{:02}", u / 60, u % 60))
        }
        K::Pgid => plain(t.pgid.to_string()),
        K::Ppid => plain(t.ppid.to_string()),
        K::Vsz => plain(t.vsz_kib.to_string()),
        K::Sz => {
            let per = (sys.page_size / 1024).max(1);
            plain((t.vsz_kib / per).to_string())
        }
        K::Size => plain(t.private_kib.to_string()),
        K::MSize => plain((t.vsz_kib * 1024).to_string()),
        K::Priority => plain(t.priority.to_string()),
        K::Opri => plain((60 + t.priority).to_string()),
        K::PriFoo => plain((t.priority - 20).to_string()),
        K::PriBar => plain((t.priority + 1).to_string()),
        K::PriBaz => plain((t.priority + 100).to_string()),
        K::Pri => plain((39 - t.priority).to_string()),
        K::PriApi => plain((-1 - t.priority).to_string()),
        K::Nice => {
            if t.sched != 0 && t.sched != 3 && t.sched != -1 {
                plain("-".into())
            } else {
                plain(t.nice.to_string())
            }
        }
        K::Class => plain(
            match t.sched {
                -1 => "-",
                0 => "TS",
                1 => "FF",
                2 => "RR",
                3 => "B",
                4 => "ISO",
                5 => "IDL",
                6 => "DLN",
                _ => "?",
            }
            .into(),
        ),
        K::RtPrio => {
            if t.sched == 0 || t.sched == -1 {
                plain("-".into())
            } else {
                plain(t.rtprio.to_string())
            }
        }
        K::Sched => {
            if t.sched == -1 {
                plain("-".into())
            } else {
                plain(t.sched.to_string())
            }
        }
        K::Wchan => {
            let w: String = t.wchan.chars().take(rc.max_rightward).collect();
            plain(w)
        }
        K::Tty8 => plain(t.tty_name.clone()),
        K::Tty4 => plain(
            t.tty_name
                .strip_prefix("pts/")
                .unwrap_or(&t.tty_name)
                .to_string(),
        ),
        K::Stat => {
            let mut st = String::new();
            st.push(t.state);
            if t.nice < 0 {
                st.push('<');
            }
            if t.nice > 0 {
                st.push('N');
            }
            if t.sid == t.tgid {
                st.push('s');
            }
            if t.nlwp > 1 {
                st.push('l');
            }
            if i64::from(t.pgid) == t.tpgid {
                st.push('+');
            }
            plain(st)
        }
        K::S => plain(t.state.to_string()),
        K::Flag => plain(format!("{:o}", t.flags & 7)),
        K::Bsdstart => {
            let start = filetime_to_unix(t.start);
            let ago = (rc.now_epoch() - start).max(0);
            let c = ctime(rc, start);
            let text: String = if ago > 3600 * 24 {
                c.chars().skip(4).take(6).collect()
            } else {
                c.chars().skip(10).take(6).collect()
            };
            (text, 6)
        }
        K::Start => {
            let start = filetime_to_unix(t.start);
            let mut c: Vec<char> = ctime(rc, start).chars().collect();
            if c.len() > 11 {
                if c[8] == ' ' {
                    c[8] = '0';
                }
                if c[11] == ' ' {
                    c[11] = '0';
                }
            }
            let text: String = if start + 60 * 60 * 24 > rc.now_epoch() {
                c.iter().skip(11).take(8).collect()
            } else {
                let day: String = c.iter().skip(4).take(6).collect();
                format!("  {day}")
            };
            plain(text)
        }
        K::Lstart => {
            let dt = rc.local(filetime_to_unix(t.start));
            plain(strftime(
                &dt,
                rc.lstart_format.unwrap_or("%a %b %e %H:%M:%S %Y"),
            ))
        }
        K::Stime => {
            let now = rc.local(rc.now_epoch());
            let st = rc.local(filetime_to_unix(t.start));
            let now_yday = (now.month, now.day);
            let fmt = if now.year != st.year {
                "%Y"
            } else if now_yday != (st.month, st.day) {
                "%b%d"
            } else {
                "%H:%M"
            };
            plain(strftime(&st, fmt))
        }
        K::Majflt => plain(t.maj_flt.to_string()),
        K::Minflt => plain(t.min_flt.to_string()),
        K::SgiP => plain(if t.state == 'R' { "-" } else { "*" }.into()),
        K::Rss => plain(t.rss_kib.to_string()),
        K::Uss => plain(t.uss_kib.to_string()),
        K::Uid => plain(t.uid.to_string()),
        K::Gid => plain(t.gid.to_string()),
        K::User => name_or_id(rc, &t.user, t.uid),
        K::Group => name_or_id(rc, &t.group, t.gid),
        K::Rbytes => plain(t.read_bytes.to_string()),
        K::Wbytes => plain(t.write_bytes.to_string()),
        K::Rops => plain(t.read_ops.to_string()),
        K::Wops => plain(t.write_ops.to_string()),
        K::Wcbytes => plain("0".into()),
        K::Procs => plain(t.tgid.to_string()),
        K::Tasks => plain(t.tid.to_string()),
        K::Nlwp => plain(t.nlwp.to_string()),
        K::Sess => plain(t.sid.to_string()),
        K::Tpgid => plain(t.tpgid.to_string()),
        K::Supgid => {
            let (text, cells) = escape_str(&t.supgids, rc.max_rightward);
            (text, cells)
        }
        K::Supgrp => escape_str(&t.supgroups, rc.max_rightward),
        K::Exe => escape_str(&t.exe, rc.max_rightward),
    }
}

/// bsd_e: append " " + environment when room remains.
fn append_environ(
    out: &mut String,
    used: &mut usize,
    rightward: &mut usize,
    t: &Task,
    rc: &RenderCtx,
) {
    if rc.bsd_e && *rightward > 1 && !t.environ.is_empty() && t.environ != "-" {
        out.push(' ');
        *used += 1;
        *rightward -= 1;
        let (text, cells) = escape_str(&t.environ, *rightward);
        out.push_str(&text);
        *used += cells;
        *rightward -= cells;
    }
}

/// The TST specifiers (pr_t_left & co.) cycle fixed values by row.
fn test_field(kind: Kind, rc: &RenderCtx) -> (String, usize) {
    let n = rc.lines_to_next_header.rem_euclid(1 << 20) as usize;
    let v: &str = match kind {
        K::TLeft => ["tty7", "pts/9999", "iseries/vtty42", "ttySMX0", "3270/tty4"][n % 5],
        K::TLeft2 => ["tty7", "pts/9999", "ttySMX0", "3270/tty4"][n % 4],
        K::TRight => ["999-23:59:59", "99-23:59:59", "9-23:59:59", "59:59"][n % 4],
        K::TRight2 => ["999-23:59:59", "99-23:59:59", "9-23:59:59"][n % 3],
        K::TUnlimited => ["[123456789-12345] <defunct>", "ps", "123456789-123456"][n % 3],
        _ => [
            "unlimited",
            "[123456789-12345] <defunct>",
            "ps",
            "123456789-123456",
        ][n % 4],
    };
    if matches!(kind, K::TUnlimited | K::TUnlimited2) {
        let text: String = v.chars().take(rc.max_rightward).collect();
        return plain(text);
    }
    plain(v.to_string())
}

// ---- sort/format option processing (sortformat.c) ----------------------

/// A deferred -o/-O/o/O/--format/--sort/k argument (sf_node).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SfArg {
    pub text: String,
    pub code: SfCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SfCode {
    UO,
    Uo,
    BO,
    Bo,
    Bm,
    GSort,
    GFormat,
}

fn new_node(spec: &Spec, head: Option<&str>) -> FmtNode {
    let w1 = if spec.flags & CF_PIDMAX != 0 {
        PID_LENGTH.max(spec.head.len())
    } else {
        spec.width
    };
    let (width, name) = match head {
        Some(h) => (w1.max(h.len()), h.to_string()),
        None => (w1, spec.head.to_string()),
    };
    FmtNode {
        name,
        kind: spec.kind,
        width,
        vendor: spec.vendor,
        flags: spec.flags,
        filler: false,
        nop: false,
    }
}

/// do_one_spec(): a specifier or a macro, in display order.
pub fn do_one_spec(spec: &str, head: Option<&str>) -> Option<Vec<FmtNode>> {
    if let Some(s) = search_format(spec) {
        return Some(vec![new_node(s, head)]);
    }
    let m = search_macro(spec)?;
    let mut out = Vec::new();
    for part in m.split([',', ' ']).filter(|p| !p.is_empty()) {
        out.extend(do_one_spec(part, head)?);
    }
    Some(out)
}

/// Split a list on " ,\t\n" with procps's item rules: no empty items, one
/// trailing delimiter allowed. Err(true) = empty list, Err(false) = improper.
fn split_items(text: &str) -> Result<Vec<&str>, bool> {
    let bytes = text.as_bytes();
    let is_sep = |b: u8| matches!(b, b' ' | b',' | b'\t' | b'\n');
    if bytes.is_empty() {
        return Err(true);
    }
    // need_item scan exactly as upstream (an empty string is "improper"
    // only when it is the first byte check; a leading separator is improper)
    let mut items = Vec::new();
    let mut start: Option<usize> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if is_sep(b) {
            match start {
                Some(s) => {
                    items.push(&text[s..i]);
                    start = None;
                }
                None => return Err(false),
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        items.push(&text[s..]);
    }
    if items.is_empty() {
        return Err(true);
    }
    Ok(items)
}

/// format_parse(): Err(message) on a bad list (then AIX parsing is tried
/// when the text has a '%').
pub fn format_parse(text: &str) -> Result<Vec<FmtNode>, String> {
    let result = format_parse_inner(text);
    match result {
        Ok(v) => Ok(v),
        Err(e) => {
            if text.contains('%') {
                aix_format_parse(text)
            } else {
                Err(e)
            }
        }
    }
}

fn format_parse_inner(text: &str) -> Result<Vec<FmtNode>, String> {
    // Unlike split_items, a header override may contain separators when
    // it is the LAST item ("pid,nice=NICE,tty=TERMINAL" keeps the rest).
    let bytes = text.as_bytes();
    let is_sep = |b: u8| matches!(b, b' ' | b',' | b'\t' | b'\n');
    // sanity check and count items (need_item scan)
    let mut need_item = true;
    let mut items = 0usize;
    for &b in bytes {
        if is_sep(b) {
            if need_item {
                return Err("improper format list".into());
            }
            need_item = true;
        } else {
            if need_item {
                items += 1;
            }
            need_item = false;
        }
    }
    if items == 0 {
        return Err("empty format list".into());
    }
    let trimmed = if need_item {
        &text[..text.len() - 1]
    } else {
        text
    };
    let mut out = Vec::new();
    let mut walk = Some(trimmed);
    let mut left = items;
    while left > 0 {
        left -= 1;
        let Some(w) = walk else {
            break;
        };
        let sep = w.find([' ', ',', '\t', '\n']);
        let (item, rest) = match sep {
            Some(i) if left > 0 => (&w[..i], Some(&w[i + 1..])),
            _ => (w, None),
        };
        let (spec_part, head) = match item.find('=') {
            Some(i) => (&item[..i], Some(&item[i + 1..])),
            None => (item, None),
        };
        let (spec_name, width) = match spec_part.find(':') {
            Some(i) => {
                let wtext = &spec_part[i + 1..];
                if wtext.is_empty()
                    || !wtext.bytes().all(|b| b.is_ascii_digit())
                    || wtext.starts_with('0')
                {
                    return Err("column widths must be unsigned decimal numbers".into());
                }
                let n: usize = wtext
                    .parse()
                    .map_err(|_| "column widths must be unsigned decimal numbers".to_string())?;
                (&spec_part[..i], Some(n))
            }
            None => (spec_part, None),
        };
        let Some(mut nodes) = do_one_spec(spec_name, head) else {
            return Err(format!(
                "unknown user-defined format specifier \"{spec_name}\""
            ));
        };
        if let Some(n) = width {
            if nodes.len() > 1 {
                return Err("can not set width for a macro (multi-column) format specifier".into());
            }
            nodes[0].width = n;
        }
        out.extend(nodes);
        walk = rest;
    }
    Ok(out)
}

/// aix_format_parse(): "%p %c" descriptors mixed with literal text.
fn aix_format_parse(text: &str) -> Result<Vec<FmtNode>, String> {
    let chars: Vec<char> = text.chars().collect();
    // sanity check (state machine of aix_format_parse)
    let mut i = 0usize;
    loop {
        let c = chars.get(i).copied();
        i += 1;
        match c {
            None => break,
            Some('%') => {
                let d = chars.get(i).copied();
                i += 1;
                match d {
                    None | Some(' ') => return Err("missing AIX field descriptor".into()),
                    Some(_) => continue,
                }
            }
            Some(_) => {
                // literal text: spaces and more text until '%'
                loop {
                    match chars.get(i).copied() {
                        Some('%') | None => break,
                        Some(' ') => i += 1,
                        Some(_) => return Err("improper AIX field descriptor".into()),
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '%' {
            let d = chars[i + 1];
            if d == '%' {
                return Err("missing AIX field descriptor".into());
            }
            let Some(&(_, spec, head)) = AIX_CODES.iter().find(|a| a.0 == d) else {
                return Err("unknown AIX field descriptor".into());
            };
            out.extend(do_one_spec(spec, Some(head)).ok_or("AIX field descriptor processing bug")?);
            i += 2;
        } else {
            let mut lit = String::new();
            while i < chars.len() && chars[i] != '%' {
                lit.push(chars[i]);
                i += 1;
            }
            out.push(FmtNode {
                width: lit.chars().count(),
                name: lit,
                kind: Kind::Nop,
                vendor: AIX,
                flags: CF_PRINT_EVERY_TIME,
                filler: true,
                nop: false,
            });
        }
    }
    Ok(out)
}

fn do_one_sort_spec(spec: &str) -> Option<SortNode> {
    let (reverse, name) = if let Some(r) = spec.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = spec.strip_prefix('+') {
        (false, r)
    } else {
        (false, spec)
    };
    let s = search_format(name)?;
    Some(SortNode {
        key: sort_key_of(s),
        reverse,
    })
}

/// long_sort_parse(): keys most significant first.
pub fn long_sort_parse(text: &str) -> Result<Vec<SortNode>, String> {
    let items = split_items(text).map_err(|empty| {
        if empty {
            "empty sort list".to_string()
        } else {
            "improper sort list".to_string()
        }
    })?;
    items
        .iter()
        .map(|i| do_one_sort_spec(i).ok_or_else(|| "unknown sort specifier".to_string()))
        .collect()
}

/// verify_short_sort(): may "O" text be short sort codes?
pub fn verify_short_sort(text: &str, forest: bool) -> Result<(), String> {
    const ALL: &str = "CGJKMNPRSTUcfgjkmnoprstuvy+-";
    if !text.chars().all(|c| ALL.contains(c)) {
        return Err("bad sorting code".into());
    }
    let chars: Vec<char> = text.chars().collect();
    let mut seen = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '+' | '-' => {
                let next = chars.get(i + 1).copied();
                if matches!(next, None | Some('+') | Some('-')) {
                    return Err("bad sorting code".into());
                }
            }
            _ => {
                if c == 'P' && forest {
                    return Err("PPID sort and forest output conflict".into());
                }
                if seen.contains(&c) {
                    return Err("bad sorting code".into());
                }
                seen.push(c);
            }
        }
    }
    Ok(())
}

/// short_sort_parse(): keys most significant first.
pub fn short_sort_parse(text: &str) -> Result<Vec<SortNode>, String> {
    let mut out = Vec::new();
    let mut reverse = false;
    for c in text.chars() {
        match c {
            '+' => reverse = false,
            '-' => reverse = true,
            _ => {
                let Some(&(_, spec)) = SHORT_SORTS.iter().find(|s| s.0 == c) else {
                    return Err("unknown sort specifier".into());
                };
                let mut node = do_one_sort_spec(spec).ok_or("unknown sort specifier")?;
                node.reverse = reverse;
                out.push(node);
                reverse = false;
            }
        }
    }
    Ok(out)
}

/// fmt_add_after(): insert after the column whose header is `find`.
pub fn fmt_add_after(list: &mut Vec<FmtNode>, find: &str, put: Vec<FmtNode>) -> bool {
    if let Some(i) = list.iter().position(|n| n.name == find) {
        for (k, node) in put.into_iter().enumerate() {
            list.insert(i + 1 + k, node);
        }
        true
    } else {
        false
    }
}

/// fmt_delete(): drop the first column whose header is `find`.
pub fn fmt_delete(list: &mut Vec<FmtNode>, find: &str) -> bool {
    if let Some(i) = list.iter().position(|n| n.name == find) {
        list.remove(i);
        true
    } else {
        false
    }
}
