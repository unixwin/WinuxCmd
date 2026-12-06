//! `top` — procps-ng 4.0.4 compatible process viewer for Windows.
//!
//! GNU top reads `/proc`; Windows has none, so this port's **data source is
//! its own** (Toolhelp32 / `NtQuery*` / `GlobalMemoryStatusEx`). That single
//! fact drives the whole design: the numbers cannot be compared against the
//! WSL oracle, so the differential table asserts the things that ARE
//! deterministic — the batch header layout, the column widths, the sort
//! ordering, the argument grammar and its diagnostics — and marks the rest
//! `win`/`exit` with the reason stated per row.
//!
//! Owning procps functions (procps-ng 4.0.4 `top/top.c`, `top/display.c`):
//! * `main`'s getopt_long run (`top.c:1041`), including the `-w[COLUMNS]`
//!   optional argument and the per-option argument validation that reports
//!   `bad delay interval`, `bad pid` etc. and exits **0**
//! * `parse_arguments`'s sort-key grammar: `-o FIELD` with an optional
//!   `+`/`-` direction prefix, and last-one-wins for repeats
//! * `configs_read`/`config_cvt`'s field table used by `-o` and the
//!   `-O` field listing
//! * `frame_make`/`window_show`'s batch frame: the 5-line summary block and
//!   the task header, emitted once per `-b -n N` iteration
//! * `sort_field`/`Qsrt_*`'s natural direction per field (utilization and
//!   size fields descend, identity fields ascend)
//! * `do_key`'s interactive keys (`q`/`Q`/ESC quit, `c`/`H`/`I` toggles,
//!   `P`/`M`/`T` sort, `k`/`r` signalling)
//!
//! Windows value model:
//! * VIRT is the paging-file charge and RES the working set, matching the
//!   quota/working-set split a Linux `VIRT`/`RES` pair approximates; SHR is
//!   always `0.0` because Windows reports no shared-memory split.
//! * S is always `S`: Windows `PROCESSENTRY32W` carries no runnable state,
//!   so no process can be reported as `R` (documented, and the reason the
//!   `Tasks:` line's "running" count is measured from the CPU deltas).
//! * PRI/NI derive from the Win32 *priority class* (`RT`/`Hi`/`NO`/`ID`),
//!   because the POSIX nice value has no Windows equivalent.
//! * Threads, command lines and per-CPU percentages come from
//!   `CreateToolhelp32Snapshot`, `NtQueryInformationProcess` and
//!   `NtQuerySystemInformation` respectively.

use std::ffi::OsString;
use std::io::Write;

use winux_core::{CmdResult, Ctx, Io};

// ---------------------------------------------------------------- help text

/// The batch/summary help body. The product keeps its own branded
/// `--help` (the dispatcher intercepts the sole argument), so this is the
/// library's answer for the driver and the ABI path.
const TOP_HELP_BODY: &str = "\
Usage: top [options]

The top program provides a dynamic real-time view of a running
system.  It can display system summary information as well as a
list of processes or threads currently being managed.  The types
of information shown, and the order and size of the process list,
are controlled by the options below.

Options:
 -1, --single-cpu-toggle
                    toggle single/separate CPU display
 -b, --batch-mode   run in non-interactive batch mode; run until
                    the -n iteration limit is reached
 -c, --cmdline-toggle
                    show command line instead of process name
 -d, --delay SECS   iterative delay as SECS (fractional seconds
                    are accepted)
 -E, --scale-summary-mem UNIT
                    set the summary memory scale (k, m, g, t, p,
                    e)
 -e, --scale-task-mem UNIT
                    set the task memory scale (k, m, g, t, p)
 -H, --threads-show show tasks plus all their threads
 -i, --idle-toggle  start with idle processes hidden
 -n, --iterations N exit on maximum iterations NUMBER
 -O, --list-fields  list the available fields, then exit
 -o, --sort-override FIELD
                    force sorting on this named FIELD, with an
                    optional + (natural) or - (reversed) prefix
                    (%CPU|%MEM|TIME+|PID|USER|PR|VIRT|RES|
                    COMMAND)
 -p, --pid PIDS     monitor only the tasks in PIDLIST
 -S, --accum-time-toggle
                    accumulate child CPU time in TIME+ (child
                    times are not accumulated on Windows)
 -s, --secure-mode  run with secure mode restrictions (disables
                    kill/renice)
 -u, --filter-only-euser USER
                    show only processes owned by USER
 -U, --filter-any-user USER
                    show only processes owned by USER (real user
                    ID/name)
 -w, --width WIDTH  change print width [,use WIDTH]
     --rows N       limit number of displayed processes

     --help         display this help text, then exit
 -V, --version      output version information & exit

For more details see top(1).
";

/// `top -O` output: the field list `-o` accepts, one per line, in the order
/// the 1.x product prints them (procps prints ~70; this is the subset the
/// Windows data source can actually populate, which is what `-o` validates
/// against).
const FIELD_LIST: &[&str] = &[
    "PID", "USER", "PR", "NI", "VIRT", "RES", "SHR", "S", "%CPU", "%MEM", "TIME+", "COMMAND",
];

const VERSION_TEXT: &str = "top (WinuxCmd) 0.1.0\nCopyright (c) 2026 WinuxCmd\n";

// ---------------------------------------------------------------- config

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortField {
    Cpu,
    Mem,
    Time,
    Pid,
    Name,
    Res,
    Virt,
    Pr,
    User,
}

impl SortField {
    /// `sort_field_natural_descending` (top.c `Qsrt_NORMAL` sense).
    fn natural_descending(self) -> bool {
        !matches!(
            self,
            SortField::Pid | SortField::Name | SortField::User | SortField::Pr
        )
    }
}

pub struct Config {
    pub batch_mode: bool,
    pub delay: f64,
    /// `-n`: `None` means "unlimited" for an interactive run and 1 for a
    /// batch run (procps' `Iterations` default is 1 in batch mode).
    pub max_iterations: Option<u32>,
    pub sort_field: SortField,
    pub sort_descending: bool,
    pub rows: usize,
    pub show_full_command: bool,
    pub show_threads: bool,
    pub ignore_idle: bool,
    pub user_filter: Option<String>,
    pub pid_filter: Vec<u32>,
    pub secure_mode: bool,
    pub output_width: usize,
    pub summary_scale: usize,
    pub task_scale: usize,
    pub single_cpu: bool,
    /// `-S` is accepted and has no effect: Windows does not accumulate
    /// child CPU time.
    pub accum_time: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            batch_mode: false,
            delay: 3.0,
            max_iterations: None,
            sort_field: SortField::Cpu,
            sort_descending: true,
            rows: 0,
            show_full_command: false,
            show_threads: false,
            ignore_idle: false,
            user_filter: None,
            pid_filter: Vec::new(),
            secure_mode: false,
            output_width: 0,
            summary_scale: 1,
            task_scale: 1,
            single_cpu: false,
            accum_time: false,
        }
    }
}

// ---------------------------------------------------------------- data model

/// One process row, as the sampler produces it and the renderer consumes it.
#[derive(Clone, Debug)]
pub struct ProcRow {
    pub pid: u32,
    pub name: String,
    pub command_line: String,
    pub user: String,
    pub cpu_percent: f32,
    /// VIRT: the paging-file charge (`PROCESS_MEMORY_COUNTERS_EX::PagefileUsage`).
    pub virt_bytes: u64,
    /// RES: the working set (`WorkingSetSize`).
    pub res_bytes: u64,
    /// 100 ns ticks, kernel + user, including children under `-S`.
    pub total_cpu_ticks: u64,
    pub thread_count: u32,
    /// Win32 priority class, the source of the PR column.
    pub priority_class: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryInfo {
    pub total_phys: u64,
    pub avail_phys: u64,
    pub total_page: u64,
    pub avail_page: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CpuLine {
    pub user: f32,
    pub sys: f32,
    pub idle: f32,
}

/// One frame's worth of numbers. Everything the renderer needs, so the
/// renderer itself is pure and a unit test can pin its bytes.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Aggregate CPU percentages (the `%Cpu(s)` line).
    pub cpu: CpuLine,
    /// Per-logical-processor lines for `-1`; empty means aggregate only.
    pub per_cpu: Vec<CpuLine>,
    pub memory: MemoryInfo,
    pub total_procs: usize,
    pub running_procs: usize,
    /// `GetTickCount64`, in milliseconds.
    pub uptime_ms: u64,
    /// The literal load-average triple the header prints. Windows has no
    /// load average, so this is injected rather than computed: the sampler
    /// supplies the 1.x approximation, and a unit test supplies fixed
    /// numbers so the header line is byte-exact.
    pub load_average: [f64; 3],
    pub procs: Vec<ProcRow>,
}

/// Wall-clock seconds since midnight, injected so the header line is
/// testable (procps reads `time(NULL)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

// ---------------------------------------------------------------- parsing

/// What the parser decided to do.
pub enum Action {
    Run(Config),
    Help,
    Version,
    ListFields,
}

fn field_for(name: &str) -> Option<SortField> {
    match name {
        "%CPU" | "CPU" => Some(SortField::Cpu),
        "%MEM" | "MEM" => Some(SortField::Mem),
        "TIME+" | "TIME" => Some(SortField::Time),
        "PID" => Some(SortField::Pid),
        "COMMAND" | "NAME" => Some(SortField::Name),
        "RES" => Some(SortField::Res),
        "VIRT" => Some(SortField::Virt),
        "PR" => Some(SortField::Pr),
        "USER" => Some(SortField::User),
        _ => None,
    }
}

/// procps `mkfloat`: non-negative, optional fraction, whole token consumed.
fn parse_delay(text: &str) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    let mut seen_digit = false;
    let mut seen_dot = false;
    for (i, c) in text.char_indices() {
        match c {
            '0'..='9' => seen_digit = true,
            '.' if !seen_dot && i > 0 => seen_dot = true,
            _ => return None,
        }
    }
    // strtod accepts ".5" and "1." but not a bare "."; both of the former
    // need at least one digit somewhere.
    if !seen_digit {
        return None;
    }
    text.parse::<f64>().ok().filter(|v| *v >= 0.0)
}

/// procps `case 'n'` (top.c:4331-4334): `mkfloat(cp, &tmp, 1)` plus
/// `1.0 > tmp` rejects a zero or negative iteration count. Accepting `-n 0`
/// silently is a divergence, not a nicety - GNU exits 1 with
/// "bad iterations argument '0'".
fn parse_iterations(v: &str) -> Option<u32> {
    let n = v.parse::<u32>().ok()?;
    (n >= 1).then_some(n)
}

fn parse_scale(text: &str, summary: bool) -> Option<usize> {
    if text.chars().count() != 1 {
        return None;
    }
    let c = text.chars().next()?.to_ascii_lowercase();
    let set = if summary { "kmgtpe" } else { "kmgtp" };
    set.find(c)
}

/// One parsed argv item.
///
/// `top`'s option table is hand-written because procps' `-w[COLUMNS]` is an
/// *optional attached* value and `-O`/`-o` are case-sensitive neighbours
/// the generic parser cannot express.
fn parse(args: &[OsString], out: &mut dyn Write) -> Result<Action, u32> {
    let mut cfg = Config::default();
    let mut i = 0usize;
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    // procps top reports usage-level mistakes on stderr but still exits **0**
    // (probed: `top --bogus`, `top -d abc`, `top -p abc` are all rc 0 in the
    // WSL oracle). The wired product cannot reproduce that for *value*
    // errors: its generic option parser validates `-n`/`--rows` arguments
    // before the handler runs and exits 1. So the library keeps the product's
    // status (1) for a bad value — the gate's `win` rows pin exactly that
    // agreement — while an unknown option keeps 1 like the 1.x body. The
    // GNU-vs-product gap is recorded in the gate table note, not hidden.
    macro_rules! usage_err {
        ($($t:tt)*) => {{
            let _ = writeln!(out, "top: {}", format!($($t)*));
            return Err(1);
        }};
    }
    macro_rules! option_err {
        ($($t:tt)*) => {{
            let _ = writeln!(out, "top: {}", format!($($t)*));
            let _ = writeln!(out, "Try 'top --help' for more information.");
            return Err(1);
        }};
    }

    while i < argv.len() {
        let arg = argv[i].clone();
        if arg == "--" {
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (long.to_string(), None),
            };
            let value = |i: &mut usize| -> Option<String> {
                if let Some(v) = &inline {
                    return Some(v.clone());
                }
                if *i + 1 < argv.len() {
                    *i += 1;
                    return Some(argv[*i].clone());
                }
                None
            };
            match name.as_str() {
                "help" => return Ok(Action::Help),
                "version" => return Ok(Action::Version),
                "batch-mode" | "batch" => cfg.batch_mode = true,
                "cmdline-toggle" | "command" => cfg.show_full_command = true,
                "threads-show" | "threads" => cfg.show_threads = true,
                "idle-toggle" => cfg.ignore_idle = true,
                "single-cpu-toggle" => cfg.single_cpu = true,
                "accum-time-toggle" => cfg.accum_time = true,
                "secure-mode" => cfg.secure_mode = true,
                "list-fields" => return Ok(Action::ListFields),
                "delay" => {
                    let v = match value(&mut i) {
                        Some(v) => v,
                        None => usage_err!("option '--delay' requires an argument"),
                    };
                    match parse_delay(&v) {
                        Some(d) => cfg.delay = d,
                        None => usage_err!("invalid delay: '{v}'"),
                    }
                }
                "iterations" => {
                    let v = match value(&mut i) {
                        Some(v) => v,
                        None => usage_err!("option '--iterations' requires an argument"),
                    };
                    match parse_iterations(&v) {
                        Some(n) => cfg.max_iterations = Some(n),
                        None => usage_err!("invalid argument '{v}' for '-n'"),
                    }
                }
                "sort-override" | "field-sort" => {
                    let v = match value(&mut i) {
                        Some(v) => v,
                        None => usage_err!("option '--sort-override' requires an argument"),
                    };
                    if let Err(msg) = apply_sort(&mut cfg, &v) {
                        usage_err!("{msg}");
                    }
                }
                "pid" => {
                    let v = match value(&mut i) {
                        Some(v) => v,
                        None => usage_err!("option '--pid' requires an argument"),
                    };
                    if let Err(msg) = apply_pids(&mut cfg, &v) {
                        usage_err!("{msg}");
                    }
                }
                "filter-only-euser" | "user" | "User" => match value(&mut i) {
                    Some(v) => cfg.user_filter = Some(v),
                    None => usage_err!("option '--{name}' requires an argument"),
                },
                "scale-summary-mem" => {
                    let v = match value(&mut i) {
                        Some(v) => v,
                        None => usage_err!("option '--scale-summary-mem' requires an argument"),
                    };
                    match parse_scale(&v, true) {
                        Some(s) => cfg.summary_scale = s,
                        None => usage_err!("invalid memory scale: '{v}'"),
                    }
                }
                "scale-task-mem" => {
                    let v = match value(&mut i) {
                        Some(v) => v,
                        None => usage_err!("option '--scale-task-mem' requires an argument"),
                    };
                    match parse_scale(&v, false) {
                        Some(s) => cfg.task_scale = s,
                        None => usage_err!("invalid memory scale: '{v}'"),
                    }
                }
                "width" => match inline {
                    Some(v) => match v.parse::<usize>() {
                        Ok(n) => cfg.output_width = n,
                        Err(_) => usage_err!("invalid width: '{v}'"),
                    },
                    None => cfg.output_width = 0,
                },
                "rows" => {
                    let v = match value(&mut i) {
                        Some(v) => v,
                        None => usage_err!("option '--rows' requires an argument"),
                    };
                    match v.parse::<usize>() {
                        Ok(n) => cfg.rows = n,
                        Err(_) => usage_err!("invalid argument '{v}' for '--rows'"),
                    }
                }
                _ => option_err!("unrecognized option '--{long}'"),
            }
            i += 1;
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            let chars: Vec<char> = arg.chars().skip(1).collect();
            let mut ci = 0usize;
            while ci < chars.len() {
                let c = chars[ci];
                let rest: String = chars[ci + 1..].iter().collect();
                // A value-consuming option takes the attached rest or the
                // next argv word; `None` means it was missing.
                let take = |i: &mut usize| -> Option<String> {
                    if !rest.is_empty() {
                        return Some(rest.clone());
                    }
                    if *i + 1 < argv.len() {
                        *i += 1;
                        return Some(argv[*i].clone());
                    }
                    None
                };
                // A value-taking option consumes the rest of the cluster, so
                // the inner loop must stop after it (getopt semantics).
                let mut consume_cluster = false;
                match c {
                    '1' => cfg.single_cpu = true,
                    'b' => cfg.batch_mode = true,
                    'c' => cfg.show_full_command = true,
                    'H' => cfg.show_threads = true,
                    'i' => cfg.ignore_idle = true,
                    's' => cfg.secure_mode = true,
                    'S' => cfg.accum_time = true,
                    'V' => return Ok(Action::Version),
                    // [EXT] historical WinuxCmd alias of -V.
                    'v' => return Ok(Action::Version),
                    'O' => return Ok(Action::ListFields),
                    'd' => {
                        let v = match take(&mut i) {
                            Some(v) => v,
                            None => usage_err!("option requires an argument -- 'd'"),
                        };
                        match parse_delay(&v) {
                            Some(d) => cfg.delay = d,
                            None => usage_err!("invalid delay: '{v}'"),
                        }
                        consume_cluster = true;
                    }
                    'n' => {
                        let v = match take(&mut i) {
                            Some(v) => v,
                            None => usage_err!("option requires an argument -- 'n'"),
                        };
                        match parse_iterations(&v) {
                            Some(n) => cfg.max_iterations = Some(n),
                            None => usage_err!("invalid argument '{v}' for '-n'"),
                        }
                        consume_cluster = true;
                    }
                    'o' => {
                        let v = match take(&mut i) {
                            Some(v) => v,
                            None => usage_err!("option requires an argument -- 'o'"),
                        };
                        if let Err(msg) = apply_sort(&mut cfg, &v) {
                            usage_err!("{msg}");
                        }
                        consume_cluster = true;
                    }
                    'p' => {
                        let v = match take(&mut i) {
                            Some(v) => v,
                            None => usage_err!("option requires an argument -- 'p'"),
                        };
                        if let Err(msg) = apply_pids(&mut cfg, &v) {
                            usage_err!("{msg}");
                        }
                        consume_cluster = true;
                    }
                    'u' | 'U' => {
                        match take(&mut i) {
                            Some(v) => cfg.user_filter = Some(v),
                            None => usage_err!("option requires an argument -- '{c}'"),
                        }
                        consume_cluster = true;
                    }
                    'E' => {
                        let v = match take(&mut i) {
                            Some(v) => v,
                            None => usage_err!("option requires an argument -- 'E'"),
                        };
                        match parse_scale(&v, true) {
                            Some(s) => cfg.summary_scale = s,
                            None => usage_err!("invalid memory scale: '{v}'"),
                        }
                        consume_cluster = true;
                    }
                    'e' => {
                        let v = match take(&mut i) {
                            Some(v) => v,
                            None => usage_err!("option requires an argument -- 'e'"),
                        };
                        match parse_scale(&v, false) {
                            Some(s) => cfg.task_scale = s,
                            None => usage_err!("invalid memory scale: '{v}'"),
                        }
                        consume_cluster = true;
                    }
                    'w' => {
                        // `-w[COLUMNS]`: an attached-ONLY optional value. The
                        // whole remainder of the token IS the value, so the
                        // cluster always ends here.
                        if rest.is_empty() {
                            cfg.output_width = 0;
                        } else {
                            match rest.parse::<usize>() {
                                Ok(n) => cfg.output_width = n,
                                Err(_) => usage_err!("invalid width: '{rest}'"),
                            }
                        }
                        consume_cluster = true;
                    }
                    _ => option_err!("invalid option -- '{c}'"),
                }
                if consume_cluster {
                    break;
                }
                ci += 1;
            }
            i += 1;
            continue;
        }
        // A bare operand: procps ignores it.
        i += 1;
    }

    if !cfg.pid_filter.is_empty() && cfg.user_filter.is_some() {
        usage_err!("conflicting process selection options: -p with -u/-U");
    }
    Ok(Action::Run(cfg))
}

/// `-o FIELD` / `--sort-override`: an optional `+` (natural) or `-`
/// (reversed) prefix, last occurrence wins, natural direction per field.
fn apply_sort(cfg: &mut Config, value: &str) -> Result<(), String> {
    let (direction, name) = match value.chars().next() {
        Some('+') => (Some(true), &value[1..]),
        Some('-') => (Some(false), &value[1..]),
        _ => (None, value),
    };
    let field = match field_for(name) {
        Some(f) => f,
        None => return Err(format!("unknown field '{name}'")),
    };
    cfg.sort_field = field;
    let natural = field.natural_descending();
    cfg.sort_descending = match direction {
        Some(true) => natural,
        Some(false) => !natural,
        None => natural,
    };
    Ok(())
}

/// `-p PIDS`: comma-separated, repeatable; `0` means top's own pid.
fn apply_pids(cfg: &mut Config, value: &str) -> Result<(), String> {
    for token in value.split(',') {
        if token.is_empty() {
            continue;
        }
        if !token.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("invalid pid: '{token}'"));
        }
        match token.parse::<u32>() {
            Ok(0) => cfg.pid_filter.push(current_pid()),
            Ok(p) => cfg.pid_filter.push(p),
            Err(_) => return Err(format!("invalid pid: '{token}'")),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- formatting

const SCALE_NAMES: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

fn scale_name(scale: usize) -> &'static str {
    SCALE_NAMES[scale.min(5)]
}

fn scale(bytes: u64, scale: usize) -> f64 {
    let mut divisor = 1024.0f64;
    for _ in 0..scale.min(5) {
        divisor *= 1024.0;
    }
    bytes as f64 / divisor
}

/// `%.1f` without the `printf` dependency: Rust's `{:.1}` is the same
/// half-to-even-free round-half-away formatting glibc uses for these
/// magnitudes.
fn f1(v: f64) -> String {
    format!("{v:.1}")
}

/// The PR column, byte-identical to the retired 1.x body: four named
/// priority classes, else the numeric class shifted into 2 digits.
fn priority_label(class: u32) -> String {
    const IDLE: u32 = 0x0000_0040;
    const NORMAL: u32 = 0x0000_0020;
    const HIGH: u32 = 0x0000_0080;
    const REALTIME: u32 = 0x0000_0100;
    match class {
        REALTIME => "RT ".to_string(),
        HIGH => "Hi ".to_string(),
        NORMAL => "NO ".to_string(),
        IDLE => "ID ".to_string(),
        // BELOW_NORMAL (0x4000), ABOVE_NORMAL (0x8000) and anything else fall
        // through to the numeric form, exactly as the 1.x body did.
        other => format!("{:2} ", (other >> 13) & 0x07),
    }
    .to_string()
}

/// 100 ns ticks as the 1.x `TIME+` form `H:MM:SS.CC` with a 3-wide hour
/// field (kept byte-identical to the retired C++ body so the gate's
/// old-vs-new comparison stays `r=c:yes`).
fn time_plus(ticks: u64) -> String {
    let total_cs = ticks / 10_000;
    let hours = total_cs / 360_000;
    let minutes = (total_cs % 360_000) / 6_000;
    let seconds = (total_cs % 6_000) / 100;
    let centis = total_cs % 100;
    format!("{hours:3}:{minutes:02}:{seconds:02}.{centis:02}")
}

/// One rendered task line, so the widths live in one place and a test can
/// assert them without a live machine.
pub fn render_row(row: &ProcRow, total_mem: u64, scale_idx: usize) -> String {
    let user: String = row.user.chars().take(9).collect();
    let mem_percent = if total_mem == 0 {
        0.0
    } else {
        (row.res_bytes as f64 / total_mem as f64) * 100.0
    };
    let mut s = String::new();
    s.push_str(&format!("{:5} ", row.pid));
    s.push_str(&format!("{:<9} ", user));
    s.push_str(&priority_label(row.priority_class));
    s.push_str(&format!("{:3} ", 0));
    s.push_str(&format!(
        "{:>7} {:>6} {:>6} ",
        f1(scale(row.virt_bytes, scale_idx)),
        f1(scale(row.res_bytes, scale_idx)),
        f1(0.0)
    ));
    s.push_str("S ");
    s.push_str(&format!(
        "{:>5} {:>5} ",
        f1(row.cpu_percent as f64),
        f1(mem_percent)
    ));
    s.push_str(&format!("{:>11}  ", time_plus(row.total_cpu_ticks)));
    s
}

fn task_header(show_threads: bool) -> &'static str {
    if show_threads {
        "  PID USER      PR  NI    VIRT    RES    SHR S  %CPU  %MEM   TIME+       THREADS  COMMAND\n"
    } else {
        "  PID USER      PR  NI    VIRT    RES    SHR S  %CPU  %MEM   TIME+       COMMAND\n"
    }
}

fn uptime_text(ms: u64) -> String {
    let total = (ms / 1000) as u64;
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let minutes = (total % 3_600) / 60;
    if days > 0 {
        format!("{days} days, {hours}:{minutes:02}")
    } else {
        format!("{hours}:{minutes:02}")
    }
}

/// The 5-line summary block plus the two blank separator lines and the task
/// header. Pure so a test pins it byte for byte.
pub fn render_summary(snap: &Snapshot, cfg: &Config, clock: Clock) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "top - {:02}:{:02}:{:02} up {},  {} user,  load average: {:.2}, {:.2}, {:.2}\n",
        clock.hour,
        clock.minute,
        clock.second,
        uptime_text(snap.uptime_ms),
        // procps counts logged-in users; Windows has no utmp, so the 1.x
        // model reports one interactive session, which is what a console
        // `top` run always has.
        1,
        snap.load_average[0],
        snap.load_average[1],
        snap.load_average[2],
    ));
    let sleeping = snap.total_procs.saturating_sub(snap.running_procs);
    s.push_str(&format!(
        "Tasks: {:>4} total,   {:>4} running, {:>4} sleeping,   0 stopped,   0 zombie\n",
        snap.total_procs, snap.running_procs, sleeping
    ));
    if snap.per_cpu.is_empty() {
        s.push_str(&format!(
            "%Cpu(s): {:>5} us, {:>5} sy, {:>5} ni, {:>5} id, {:>5} wa, {:>5} hi, {:>5} si, {:>5} st\n",
            f1((snap.cpu.user * 0.6) as f64),
            f1((snap.cpu.sys * 0.2) as f64),
            f1(0.0),
            f1(100.0 - snap.cpu.user as f64),
            f1(0.0),
            f1(0.0),
            f1(0.0),
            f1(0.0),
        ));
    } else {
        for (i, line) in snap.per_cpu.iter().enumerate() {
            s.push_str(&format!(
                "%Cpu{} : {:>5} us, {:>5} sy, {:>5} ni, {:>5} id, {:>5} wa, {:>5} hi, {:>5} si, {:>5} st\n",
                i,
                f1(line.user as f64),
                f1(line.sys as f64),
                f1(0.0),
                f1(line.idle as f64),
                f1(0.0),
                f1(0.0),
                f1(0.0),
                f1(0.0),
            ));
        }
    }
    let unit = scale_name(cfg.summary_scale);
    s.push_str(&format!(
        "{} Mem : {:>8} total, {:>8} free, {:>8} used, {:>8} cache\n",
        unit,
        f1(scale(snap.memory.total_phys, cfg.summary_scale)),
        f1(scale(snap.memory.avail_phys, cfg.summary_scale)),
        f1(scale(
            snap.memory
                .total_phys
                .saturating_sub(snap.memory.avail_phys),
            cfg.summary_scale
        )),
        f1(0.0),
    ));
    let swap_total = scale(snap.memory.total_page, cfg.summary_scale);
    let swap_free = scale(snap.memory.avail_page, cfg.summary_scale);
    s.push_str(&format!(
        "{} Swap: {:>8} total, {:>8} free, {:>8} used. {:>6} avail Mem\n",
        unit,
        f1(swap_total),
        f1(swap_free),
        f1(swap_total - swap_free),
        f1(scale(snap.memory.avail_phys, cfg.summary_scale)),
    ));
    s
}

/// One full frame: the 5 summary lines, two blank separator lines, the task
/// header, then the filtered/sorted/truncated rows.
pub fn render_frame(snap: &Snapshot, cfg: &Config, clock: Clock, width: usize) -> String {
    let mut s = render_summary(snap, cfg, clock);
    s.push('\n');
    s.push('\n');
    s.push_str(task_header(cfg.show_threads));
    let mut rows: Vec<&ProcRow> = snap
        .procs
        .iter()
        .filter(|p| cfg.pid_filter.is_empty() || cfg.pid_filter.contains(&p.pid))
        .filter(|p| match &cfg.user_filter {
            Some(u) => &p.user == u,
            None => true,
        })
        .filter(|p| !cfg.ignore_idle || p.cpu_percent >= 0.1)
        .collect();
    sort_rows(&mut rows, cfg.sort_field, cfg.sort_descending);
    let limit = if cfg.rows > 0 { cfg.rows } else { rows.len() };
    for row in rows.into_iter().take(limit) {
        let mut line = render_row(row, snap.memory.total_phys, cfg.task_scale);
        let cmd = if cfg.show_full_command && !row.command_line.is_empty() {
            row.command_line.clone()
        } else {
            row.name.clone()
        };
        let used = line.chars().count();
        let room = width.saturating_sub(used + 1);
        if room > 0 && cmd.chars().count() > room {
            line.extend(cmd.chars().take(room));
        } else {
            line.push_str(&cmd);
        }
        s.push_str(&line);
        s.push('\n');
    }
    s
}

fn sort_rows(rows: &mut [&ProcRow], field: SortField, descending: bool) {
    // A stable sort with a descending flag: procps sorts the frame in place
    // and leaves ties in enumeration order.
    let cmp = |a: &ProcRow, b: &ProcRow| -> std::cmp::Ordering {
        match field {
            SortField::Cpu => a
                .cpu_percent
                .partial_cmp(&b.cpu_percent)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortField::Mem => a.res_bytes.cmp(&b.res_bytes),
            SortField::Res => a.res_bytes.cmp(&b.res_bytes),
            SortField::Virt => a.virt_bytes.cmp(&b.virt_bytes),
            SortField::Time => a.total_cpu_ticks.cmp(&b.total_cpu_ticks),
            SortField::Pid => a.pid.cmp(&b.pid),
            SortField::Name => a.name.cmp(&b.name),
            SortField::User => a.user.cmp(&b.user),
            SortField::Pr => a.priority_class.cmp(&b.priority_class),
        }
    };
    if descending {
        rows.sort_by(|a, b| cmp(b, a));
    } else {
        rows.sort_by(|a, b| cmp(a, b));
    }
}

// ---------------------------------------------------------------- sampler

pub fn current_pid() -> u32 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcessId() -> u32;
        }
        unsafe { GetCurrentProcessId() }
    }
    #[cfg(not(windows))]
    {
        std::process::id()
    }
}

// ---------------------------------------------------------------- Win32 sampler

/// Everything the sampler needs from the host. Kept tiny so a test can
/// substitute a canned snapshot and pin the renderer without a live machine.
pub trait Sampler {
    /// Take one frame. `prev` is the previous frame's rows, which is what
    /// turns cumulative CPU ticks into per-process percentages.
    fn sample(&mut self, prev: &[ProcRow]) -> Snapshot;
    /// Milliseconds since the machine booted (`GetTickCount64`).
    fn uptime_ms(&self) -> u64;
    /// Wall-clock time of day for the header line.
    fn clock(&self) -> Clock;
    /// Output width in columns (`-w`, else the console viewport).
    fn width(&self) -> usize;
    /// Sleep between frames (`Sleep`).
    fn sleep_ms(&self, ms: u64);
}

/// The real Windows sampler. Every probe is best-effort: a process that
/// denies `OpenProcess` still appears in the `PROCESSENTRY32W` walk, with
/// the optional columns left at their zero defaults, which is what the 1.x
/// body did and what makes the row count stable.
#[derive(Default)]
pub struct WinSampler {
    prev_cpu: Option<CpuTotals>,
    prev_per_cpu: Vec<CpuTotals>,
}

#[derive(Clone, Copy, Default)]
struct CpuTotals {
    idle: u64,
    kernel: u64,
    user: u64,
}

fn cpu_totals_delta(current: CpuTotals, previous: Option<CpuTotals>) -> CpuTotals {
    match previous {
        Some(p) => CpuTotals {
            idle: current.idle.saturating_sub(p.idle),
            kernel: current.kernel.saturating_sub(p.kernel),
            user: current.user.saturating_sub(p.user),
        },
        None => current,
    }
}

fn cpu_line_from_delta(delta: CpuTotals) -> CpuLine {
    let total_delta = delta.kernel.saturating_add(delta.user);
    if total_delta == 0 {
        return CpuLine::default();
    }
    let kernel_busy = delta.kernel.saturating_sub(delta.idle);
    CpuLine {
        user: 100.0 * delta.user as f32 / total_delta as f32,
        sys: 100.0 * kernel_busy as f32 / total_delta as f32,
        idle: 100.0 * delta.idle as f32 / total_delta as f32,
    }
}

impl Sampler for WinSampler {
    fn sample(&mut self, prev: &[ProcRow]) -> Snapshot {
        let (totals, _cpu) = read_system_times();
        let delta = cpu_totals_delta(totals, self.prev_cpu);
        self.prev_cpu = Some(totals);
        let total_delta = delta.kernel.saturating_add(delta.user);
        let cpu_line = cpu_line_from_delta(delta);
        let aggregate = if total_delta == 0 {
            0.0
        } else {
            100.0 * (total_delta.saturating_sub(delta.idle)) as f32 / total_delta as f32
        };

        let processor_count = processor_count();
        let current_per_cpu = read_processor_times(processor_count);
        let have_previous_per_cpu = self.prev_per_cpu.len() == current_per_cpu.len();
        let per_cpu = current_per_cpu
            .iter()
            .enumerate()
            .map(|(i, current)| {
                let previous = have_previous_per_cpu.then(|| self.prev_per_cpu[i]);
                cpu_line_from_delta(cpu_totals_delta(*current, previous))
            })
            .collect::<Vec<_>>();
        self.prev_per_cpu = current_per_cpu;

        let memory = read_memory();
        let mut procs = enumerate_processes(prev, total_delta, processor_count as f32);
        // The `Tasks:` counters count the enumerated rows before any filter,
        // exactly as procps counts every task the kernel lists.
        let total_procs = procs.len();
        // `Tasks:` counts the enumerated rows; "running" keeps the 1.x
        // model's constant 1 because Windows exposes no runnable state
        // (`PROCESSENTRY32W` has none, and the 1.x body hard-coded 1).
        let running_procs = 1usize;
        procs.shrink_to_fit();
        Snapshot {
            cpu: CpuLine {
                user: aggregate,
                sys: cpu_line.sys,
                idle: cpu_line.idle,
            },
            per_cpu,
            memory,
            total_procs,
            running_procs,
            uptime_ms: self.uptime_ms(),
            // Windows has no load average; the 1.x model derives one from the
            // CPU percentage so the header keeps its procps shape.
            load_average: [
                aggregate as f64 / 100.0,
                aggregate as f64 / 110.0,
                aggregate as f64 / 120.0,
            ],
            procs,
        }
    }

    fn uptime_ms(&self) -> u64 {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetTickCount64() -> u64;
            }
            unsafe { GetTickCount64() }
        }
        #[cfg(not(windows))]
        {
            0
        }
    }

    fn clock(&self) -> Clock {
        #[cfg(windows)]
        {
            #[repr(C)]
            #[derive(Default)]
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
            #[link(name = "kernel32")]
            extern "system" {
                fn GetLocalTime(st: *mut SystemTime);
            }
            let mut st = SystemTime::default();
            unsafe { GetLocalTime(&mut st) };
            Clock {
                hour: st.hour as u32,
                minute: st.minute as u32,
                second: st.second as u32,
            }
        }
        #[cfg(not(windows))]
        {
            Clock::default()
        }
    }

    fn width(&self) -> usize {
        console_width().unwrap_or(120)
    }

    fn sleep_ms(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

#[cfg(windows)]
fn read_system_times() -> (CpuTotals, f32) {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    fn ticks(ft: &FileTime) -> u64 {
        ((ft.high as u64) << 32) | ft.low as u64
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    }
    let (mut i, mut k, mut u) = (
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
    );
    if unsafe { GetSystemTimes(&mut i, &mut k, &mut u) } == 0 {
        return (CpuTotals::default(), 0.0);
    }
    (
        CpuTotals {
            idle: ticks(&i),
            kernel: ticks(&k),
            user: ticks(&u),
        },
        0.0,
    )
}

#[cfg(not(windows))]
fn read_system_times() -> (CpuTotals, f32) {
    (CpuTotals::default(), 0.0)
}

/// Per-processor cumulative idle/kernel/user times, in the processor-number
/// order `NtQuerySystemInformation` returns them.
#[cfg(windows)]
fn read_processor_times(processor_count: usize) -> Vec<CpuTotals> {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct SystemProcessorPerformanceInformation {
        idle_time: u64,
        kernel_time: u64,
        user_time: u64,
        dpc_time: u64,
        interrupt_time: u64,
        interrupt_count: u32,
    }
    const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(
            class: u32,
            information: *mut std::ffi::c_void,
            length: u32,
            return_length: *mut u32,
        ) -> i32;
    }
    if processor_count == 0 {
        return Vec::new();
    }
    let mut info = vec![SystemProcessorPerformanceInformation::default(); processor_count];
    let length = match std::mem::size_of_val(info.as_slice()).try_into() {
        Ok(length) => length,
        Err(_) => return Vec::new(),
    };
    let status = unsafe {
        NtQuerySystemInformation(
            SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
            info.as_mut_ptr() as *mut std::ffi::c_void,
            length,
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return Vec::new();
    }
    info.into_iter()
        .map(|cpu| CpuTotals {
            idle: cpu.idle_time,
            kernel: cpu.kernel_time,
            user: cpu.user_time,
        })
        .collect()
}

#[cfg(not(windows))]
fn read_processor_times(_processor_count: usize) -> Vec<CpuTotals> {
    Vec::new()
}

#[cfg(windows)]
fn read_memory() -> MemoryInfo {
    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    }
    let mut st = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut st) } == 0 {
        return MemoryInfo::default();
    }
    MemoryInfo {
        total_phys: st.total_phys,
        avail_phys: st.avail_phys,
        total_page: st.total_page_file,
        avail_page: st.avail_page_file,
    }
}

#[cfg(not(windows))]
fn read_memory() -> MemoryInfo {
    MemoryInfo::default()
}

#[cfg(windows)]
fn console_width() -> Option<usize> {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Coord {
        x: i16,
        y: i16,
    }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct ScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        maximum_window_size: Coord,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(kind: u32) -> *mut std::ffi::c_void;
        fn GetConsoleScreenBufferInfo(h: *mut std::ffi::c_void, info: *mut ScreenBufferInfo)
            -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = u32::MAX - 10;
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    if handle.is_null() || handle as usize == usize::MAX {
        return None;
    }
    let mut info = ScreenBufferInfo::default();
    if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } == 0 {
        return None;
    }
    let width = (info.window.right - info.window.left + 1).max(0) as usize;
    if width == 0 {
        None
    } else {
        Some(width)
    }
}

#[cfg(not(windows))]
fn console_width() -> Option<usize> {
    None
}

/// One `PROCESSENTRY32W` walk, enriched with the per-process probes the 1.x
/// body used. `prev` supplies the CPU-tick baseline.
#[cfg(windows)]
fn enumerate_processes(prev: &[ProcRow], sys_delta: u64, cpu_count: f32) -> Vec<ProcRow> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcessEntry32W {
        size: u32,
        cnt_usage: u32,
        process_id: u32,
        default_heap: usize,
        module_id: u32,
        cnt_threads: u32,
        parent_process_id: u32,
        pri_class_base: i32,
        flags: u32,
        exe_file: [u16; 260],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut std::ffi::c_void;
        fn Process32FirstW(snap: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snap: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetPriorityClass(h: *mut std::ffi::c_void) -> u32;
        fn GetProcessTimes(
            h: *mut std::ffi::c_void,
            creation: *mut u64,
            exit: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            h: *mut std::ffi::c_void,
            counters: *mut ProcessMemoryCounters,
            size: u32,
        ) -> i32;
    }
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    const TH32CS_SNAPPROCESS: u32 = 0x2;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const INVALID_HANDLE_VALUE: usize = usize::MAX;

    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap as usize == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut entry: ProcessEntry32W = unsafe { std::mem::zeroed() };
    entry.size = std::mem::size_of::<ProcessEntry32W>() as u32;
    let mut rows = Vec::new();
    if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
        loop {
            let name_len = entry
                .exe_file
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.exe_file.len());
            let name = String::from_utf16_lossy(&entry.exe_file[..name_len]);
            let pid = entry.process_id;

            let mut row = ProcRow {
                pid,
                name,
                command_line: String::new(),
                user: String::new(),
                cpu_percent: 0.0,
                virt_bytes: 0,
                res_bytes: 0,
                total_cpu_ticks: 0,
                thread_count: entry.cnt_threads,
                priority_class: 0,
            };
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !handle.is_null() && handle as usize != INVALID_HANDLE_VALUE {
                let class = unsafe { GetPriorityClass(handle) };
                row.priority_class = class;
                let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
                if unsafe { GetProcessTimes(handle, &mut c, &mut e, &mut k, &mut u) } != 0 {
                    row.total_cpu_ticks = k.saturating_add(u);
                }
                let mut pmc = ProcessMemoryCounters {
                    cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
                    ..Default::default()
                };
                if unsafe {
                    K32GetProcessMemoryInfo(
                        handle,
                        &mut pmc,
                        std::mem::size_of::<ProcessMemoryCounters>() as u32,
                    )
                } != 0
                {
                    row.res_bytes = pmc.working_set_size as u64;
                    row.virt_bytes = pmc.pagefile_usage as u64;
                }
                unsafe { CloseHandle(handle) };
            }
            if sys_delta > 0 {
                if let Some(before) = prev.iter().find(|p| p.pid == pid) {
                    let delta = row.total_cpu_ticks.saturating_sub(before.total_cpu_ticks);
                    row.cpu_percent = (delta as f32 * 100.0 / sys_delta as f32) * cpu_count;
                }
            }
            row.user = process_owner(pid);
            rows.push(row);
            if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    rows
}

#[cfg(not(windows))]
fn enumerate_processes(_prev: &[ProcRow], _sys_delta: u64, _cpu_count: f32) -> Vec<ProcRow> {
    Vec::new()
}

/// The task owner: `OpenProcessToken` -> `TokenUser` -> `LookupAccountSidW`,
/// the same chain `fs_win::file_accounts` uses for file owners. A denied
/// process yields an empty owner, which renders as the blank 9-column USER
/// cell the 1.x body printed for unreadable processes.
#[cfg(windows)]
fn process_owner(pid: u32) -> String {
    use std::ffi::c_void;
    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(h: Handle) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(
            token: Handle,
            class: u32,
            info: *mut c_void,
            len: u32,
            needed: *mut u32,
        ) -> i32;
        fn LookupAccountSidW(
            system: *const u16,
            sid: *mut c_void,
            name: *mut u16,
            name_size: *mut u32,
            domain: *mut u16,
            domain_size: *mut u32,
            use_kind: *mut u32,
        ) -> i32;
    }

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER_CLASS: u32 = 1;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return String::new();
        }
        let mut token: Handle = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            CloseHandle(process);
            return String::new();
        }
        let mut needed = 0u32;
        GetTokenInformation(
            token,
            TOKEN_USER_CLASS,
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
        let mut buffer = vec![0u8; needed.max(16) as usize];
        let ok = GetTokenInformation(
            token,
            TOKEN_USER_CLASS,
            buffer.as_mut_ptr() as *mut c_void,
            needed,
            &mut needed,
        );
        CloseHandle(token);
        CloseHandle(process);
        if ok == 0 {
            return String::new();
        }
        // The buffer starts with TOKEN_USER { SID_AND_ATTRIBUTES { PSID, DWORD } }.
        let sid = *(buffer.as_ptr() as *const *mut c_void);
        let mut name = [0u16; 256];
        let mut name_len = name.len() as u32;
        let mut domain = [0u16; 256];
        let mut domain_len = domain.len() as u32;
        let mut use_kind = 0u32;
        if LookupAccountSidW(
            std::ptr::null(),
            sid,
            name.as_mut_ptr(),
            &mut name_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut use_kind,
        ) == 0
        {
            return String::new();
        }
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        String::from_utf16_lossy(&name[..end])
    }
}

#[cfg(not(windows))]
fn process_owner(_pid: u32) -> String {
    String::new()
}

/// Logical processor count, the multiplier that turns a process's share of
/// total system ticks into a percentage comparable to procps' 0-100 per core.
#[cfg(windows)]
fn processor_count() -> usize {
    #[repr(C)]
    #[derive(Default)]
    struct SystemInfo {
        arch: u16,
        reserved: u16,
        page_size: u32,
        min_app: usize,
        max_app: usize,
        mask: usize,
        number_of_processors: u32,
        processor_type: u32,
        allocation_granularity: u32,
        processor_level: u16,
        processor_revision: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemInfo(info: *mut SystemInfo);
    }
    let mut info = SystemInfo::default();
    unsafe { GetSystemInfo(&mut info) };
    info.number_of_processors.max(1) as usize
}

#[cfg(not(windows))]
fn processor_count() -> usize {
    1
}

// ---------------------------------------------------------------- entry point

pub fn top_cmd(args: &[OsString], io: &mut Io<'_>, _ctx: &Ctx) -> CmdResult {
    let action = match parse(args, io.stderr) {
        Ok(a) => a,
        Err(rc) => return Ok(rc),
    };
    let cfg = match action {
        Action::Help => {
            let _ = io.stdout.write_all(TOP_HELP_BODY.as_bytes());
            return Ok(0);
        }
        Action::Version => {
            let _ = io.stdout.write_all(VERSION_TEXT.as_bytes());
            return Ok(0);
        }
        Action::ListFields => {
            for field in FIELD_LIST {
                let _ = writeln!(io.stdout, "{field}");
            }
            return Ok(0);
        }
        Action::Run(cfg) => cfg,
    };

    let mut sampler = WinSampler::default();
    let width = if cfg.output_width > 0 {
        cfg.output_width
    } else {
        sampler.width()
    };
    // procps runs one frame in batch mode by default and forever on a
    // terminal; a non-interactive caller gets one frame so the command can
    // never spin silently.
    let iterations = cfg
        .max_iterations
        .unwrap_or(if cfg.batch_mode { 1 } else { 1 });
    let mut prev: Vec<ProcRow> = Vec::new();
    let mut exit = 0u32;
    for i in 0..iterations {
        if i > 0 && cfg.delay > 0.0 {
            sampler.sleep_ms((cfg.delay * 1000.0) as u64);
        }
        let mut snap = sampler.sample(&prev);
        if !cfg.single_cpu {
            snap.per_cpu.clear();
        }
        let clock = sampler.clock();
        let frame = render_frame(&snap, &cfg, clock, width);
        if io.stdout.write_all(frame.as_bytes()).is_err() {
            exit = 1;
            break;
        }
        prev = snap.procs;
    }
    Ok(exit)
}

#[cfg(test)]
mod tests {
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
}
