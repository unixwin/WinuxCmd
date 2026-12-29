//! Plain-data process table for `ps`: what the Windows collector produces
//! and what selection, sorting and formatting consume. Nothing here touches
//! the system, so the unit tests build tables by hand.

/// One output-row source: a process, or one of its threads.
#[derive(Clone, Debug, Default)]
pub struct Task {
    /// Process id (PID/TGID column).
    pub tgid: u32,
    /// Task id (LWP/SPID/TID column): the thread id on thread rows, the
    /// process id on process rows (Linux's main-thread convention).
    pub tid: u32,
    pub ppid: u32,
    /// Console process group (RTL_USER_PROCESS_PARAMETERS.ProcessGroupId),
    /// or the pid when unknown.
    pub pgid: u32,
    /// Session leader: the topmost ancestor sharing this task's console
    /// (or, without a console, its Windows session).
    pub sid: u32,
    /// Foreground process group of the controlling console; Windows has no
    /// source, so always -1 (Linux's value for processes without a tty).
    pub tpgid: i64,
    /// Controlling console identity (the console host's pid), 0 for none.
    pub tty: u32,
    /// "pts/N", or "?" without a console.
    pub tty_name: String,
    pub state: char,
    pub nice: i32,
    /// PIDS_PRIORITY: 20 + nice for time-sharing tasks, -1 - rtprio for the
    /// realtime class.
    pub priority: i32,
    /// Scheduling class: 0 (TS) or 2 (RR, the realtime priority class);
    /// -1 when the class is unknown.
    pub sched: i32,
    pub rtprio: i32,
    pub nlwp: u32,
    /// Token user id (Cygwin model); Windows tokens carry one user, so the
    /// real/effective/saved/filesystem ids are all this value.
    pub uid: u32,
    pub user: String,
    pub gid: u32,
    pub group: String,
    pub supgids: String,
    pub supgroups: String,
    /// F column (already the 0..7 octal digit): 4 = running with
    /// administrative privileges (elevated or SYSTEM token).
    pub flags: u32,
    /// Accounting name (image name without ".exe").
    pub comm: String,
    /// Command line; empty when unavailable (then "[comm]" is shown, the
    /// kernel-thread spelling).
    pub cmdline: String,
    pub exe: String,
    /// Environment ("NAME=value NAME=value"), empty when unknown.
    pub environ: String,
    /// Start time (FILETIME).
    pub start: u64,
    /// CPU time (user + kernel), 100 ns.
    pub cpu: u64,
    pub vsz_kib: u64,
    pub rss_kib: u64,
    pub uss_kib: u64,
    pub private_kib: u64,
    pub min_flt: u64,
    pub maj_flt: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub read_ops: u64,
    pub write_ops: u64,
    /// Wait reason of a sleeping task, "-" when running.
    pub wchan: String,
}

/// A process with its thread rows.
#[derive(Clone, Debug, Default)]
pub struct ProcRec {
    pub task: Task,
    pub threads: Vec<Task>,
}

/// System facts at snapshot time.
#[derive(Clone, Debug, Default)]
pub struct SysInfo {
    /// The caller's effective uid (cached_euid).
    pub self_uid: u32,
    /// The caller's console (cached_tty), 0 for none.
    pub self_tty: u32,
    /// Now, FILETIME.
    pub now: u64,
    pub mem_total_kib: u64,
    pub page_size: u64,
}

/// The full input of a `ps` run.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub procs: Vec<ProcRec>,
    pub sys: SysInfo,
    /// Console name -> console id, for -t/--tty.
    pub ttys: Vec<(String, u32)>,
}

impl Snapshot {
    /// Resolve a -t list member the way procps parse_tty() resolves device
    /// paths: "pts/N", a bare "N", the "/dev/pts/N" spelling, or the exact
    /// console name; "-" and "?" mean "no console". None = not found.
    pub fn tty_id(&self, name: &str) -> Option<u32> {
        if name == "-" || name == "?" {
            return Some(0);
        }
        let bare = name.strip_prefix("/dev/").unwrap_or(name);
        let candidates = [bare.to_string(), format!("pts/{bare}")];
        for (n, id) in &self.ttys {
            if candidates.iter().any(|c| c == n) {
                return Some(*id);
            }
        }
        None
    }
}

/// Strip a trailing ".exe" (any case) - the procps family's process-name
/// convention on Windows (pgrep/pidof/killall match without it).
pub fn comm_of_image(image: &str) -> String {
    let base = image.rsplit(['\\', '/']).next().unwrap_or(image);
    // `get` keeps a multibyte tail from splitting a character.
    match base
        .len()
        .checked_sub(4)
        .and_then(|i| base.get(i..).map(|s| (i, s)))
    {
        Some((i, tail)) if i > 0 && tail.eq_ignore_ascii_case(".exe") => base[..i].to_string(),
        _ => base.to_string(),
    }
}
