//! `lsof` - list open files with lsof 4.99.7 semantics (#1488, WinuxCmd
//! #1966).
//!
//! The command surface follows lsof-org/lsof 4.99.7: src/main.c (GetOpt,
//! the option switch, the consistency checks, the repeat loop and the
//! search-failure exit status), src/arg.c (selection syntax), lib/proc.c
//! (process and file selection), src/print.c (column listing, -F fields,
//! -J/-j JSON) and src/usage.c (usage, help, -F? and -v).
//!
//! The dialect is "Windows": IPv6, parent PIDs (-R), TCP state selection
//! (-s), file-system exemption (-e); tasks (-K), endpoints (-E),
//! no device cache (-D), kernel name cache (-C), file-struct
//! flags (+f[cfgGn]), zones or SELinux contexts.
//!
//! What the Windows collector (lsof/win.rs) reports:
//! * FD: the handle value, with r/w/u from the granted access; `cwd` (the
//!   process parameters), `txt` (the image), `mem` (mapped images and data
//!   files); `unk` for a TCP/UDP endpoint whose handle could not be read.
//! * TYPE: REG, DIR, CHR, FIFO (named pipes and mailslots), IPv4, IPv6,
//!   unix, sock (a socket the stack would not describe), unknown.
//! * DEVICE: the volume serial number of a file, else the kernel object
//!   address. NODE: the file index, or the protocol of a socket.
//! * USER: the token owner (its Cygwin-model uid with -l).
//!
//! The pre-2.0 long spellings stay accepted: --pid, --descriptor,
//! --internet[=SPEC], --field, --user and --no-port-translation map onto
//! the upstream options; --no-headers drops the column header and
//! --timeout-ms=N bounds each handle query (default 80 ms).

#[cfg(test)]
mod tests;
#[cfg(windows)]
mod win;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt::Display;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use winux_core::{i18n, tr, CmdResult, Ctx, Io};

// ---- model ------------------------------------------------------------------

/// A file descriptor: a handle value or one of lsof's named kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fd {
    Num(u32),
    Cwd,
    Txt,
    Mem,
    #[default]
    Unk,
}

impl Fd {
    fn text(&self) -> String {
        match self {
            Fd::Num(n) => n.to_string(),
            Fd::Cwd => "cwd".to_string(),
            Fd::Txt => "txt".to_string(),
            Fd::Mem => "mem".to_string(),
            Fd::Unk => "unk".to_string(),
        }
    }

    fn name(&self) -> Option<&'static str> {
        match self {
            Fd::Num(_) => None,
            Fd::Cwd => Some("cwd"),
            Fd::Txt => Some("txt"),
            Fd::Mem => Some("mem"),
            Fd::Unk => Some("unk"),
        }
    }

    /// Listing order within a process: cwd, txt, mem, the numbered
    /// descriptors in ascending order, then endpoints without a handle.
    fn rank(&self) -> (u8, u32) {
        match self {
            Fd::Cwd => (0, 0),
            Fd::Txt => (1, 0),
            Fd::Mem => (2, 0),
            Fd::Num(n) => (3, *n),
            Fd::Unk => (4, 0),
        }
    }
}

/// An Internet socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inet {
    pub v6: bool,
    pub tcp: bool,
    pub laddr: IpAddr,
    pub lport: u16,
    pub remote: Option<(IpAddr, u16)>,
    /// TCP state, Linux lsof spelling (one of [`TCP_STATES`]).
    pub state: Option<&'static str>,
}

/// One open file of a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LFile {
    pub fd: Fd,
    /// 'r', 'w', 'u' or ' '.
    pub access: char,
    /// Native file and descriptor flags (granted access, handle attributes).
    /// Absent for synthetic descriptors and sockets without a known handle.
    pub flags: Option<(u32, u32)>,
    pub ftype: String,
    /// Device number: the volume serial number of a file.
    pub dev: Option<u32>,
    /// Device character code: a kernel object address.
    pub dev_ch: Option<String>,
    pub size: Option<u64>,
    pub offset: Option<u64>,
    pub inode: Option<u64>,
    pub nlink: Option<u64>,
    /// Name of a non-Internet file.
    pub name: String,
    pub inet: Option<Inet>,
    pub unix: bool,
    pub peer_pid: Option<u32>,
    pub peer_fd: Option<(Fd, char)>,
    /// A file on a network share (\\server\share).
    pub network: bool,
    /// FILE_REMOTE_PROTOCOL_INFO.Protocol, zero when unknown.
    pub remote_protocol: u32,
}

impl Default for LFile {
    fn default() -> Self {
        LFile {
            fd: Fd::Unk,
            access: ' ',
            flags: None,
            ftype: String::new(),
            dev: None,
            dev_ch: None,
            size: None,
            offset: None,
            inode: None,
            nlink: None,
            name: String::new(),
            inet: None,
            unix: false,
            peer_pid: None,
            peer_fd: None,
            network: false,
            remote_protocol: 0,
        }
    }
}

/// The uid of a process whose owner could not be read.
pub const UNKNOWN_UID: u32 = u32::MAX;

/// One process with its open files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LProc {
    pub pid: u32,
    pub ppid: u32,
    pub pgid: u32,
    /// Cygwin-model uid, [`UNKNOWN_UID`] when the owner is unknown.
    pub uid: u32,
    pub login: Option<String>,
    /// Command name: the image name without ".exe".
    pub cmd: String,
    pub tasks: Vec<u32>,
    pub files: Vec<LFile>,
}

/// What the collector gathers.
#[derive(Clone, Debug, Default)]
pub struct Gather {
    /// Only Internet sockets are selected (upstream Selinet).
    pub sockets_only: bool,
    pub endpoints: bool,
    pub query_protocol: bool,
    /// Per-handle query bound (--timeout-ms).
    pub name_timeout_ms: u32,
    /// Path query bound (-S).
    pub stat_timeout_ms: u32,
    /// -b: no path or handle metadata queries that might block.
    pub avoid_stat: bool,
    /// -O: run path queries inline, accepting the risk of blocking.
    pub direct_stat: bool,
    /// -e: path keys of file systems whose files are not queried.
    pub exempt: Vec<String>,
}

/// stat(2) facts about a name operand or directory entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathInfo {
    /// [`path_key`] of the absolute path.
    pub key: String,
    pub is_dir: bool,
    /// A volume root (a mount point).
    pub is_mount: bool,
    /// A reparse point that was not followed.
    pub is_link: bool,
    pub dev: Option<u32>,
    pub inode: Option<u64>,
}

/// The strerror text path queries report for a missing file.
pub const ENOENT: &str = "No such file or directory";

/// The system lsof observes: the live Windows one, or a test double.
pub trait Collector {
    /// Processes and their files; `want` rejects a process before its
    /// files are gathered.
    fn gather(&self, g: &Gather, want: &dyn Fn(&LProc) -> bool) -> Vec<LProc>;
    fn host_name(&self, ip: &IpAddr) -> Option<String>;
    /// Resolve these addresses ahead of printing, so the per-address
    /// lookups the print pass needs are warm. The print pass still calls
    /// host_name for every address; a prefetch implementation may overlap
    /// slow lookups, but each address's printed form is unchanged.
    fn prefetch_hosts(&self, ips: &[IpAddr]) {
        for ip in ips {
            self.host_name(ip);
        }
    }
    fn rpc_names(&self) -> HashMap<u16, String> {
        HashMap::new()
    }
    fn service_name(&self, port: u16, tcp: bool) -> Option<String>;
    /// getservbyname(name, proto).
    fn service_port(&self, name: &str, proto: &str) -> Option<u16>;
    fn host_addrs(&self, name: &str) -> Vec<IpAddr>;
    fn user_id(&self, login: &str) -> Option<u32>;
    /// stat(2) (`follow`) or lstat(2) of a path; Err carries the reason.
    fn path_info(&self, path: &str, follow: bool) -> Result<PathInfo, String>;
    /// Entry names of a directory.
    fn read_dir(&self, path: &str) -> Result<Vec<String>, String>;
    fn sleep(&self, secs: u64);
    /// Seconds since the epoch.
    fn now(&self) -> i64;
}

/// Comparison key of a Windows path: backslashes, no \\?\ prefix, no
/// trailing separator except on a root, lower case.
pub fn path_key(p: &str) -> String {
    let mut s = p.replace('/', "\\");
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.len() == 2 && s.ends_with(':') {
        s.push('\\');
    }
    s.to_lowercase()
}

/// TCP state names (Linux lsof spelling).
pub const TCP_STATES: &[&str] = &[
    "ESTABLISHED",
    "SYN_SENT",
    "SYN_RECV",
    "FIN_WAIT1",
    "FIN_WAIT2",
    "TIME_WAIT",
    "CLOSE",
    "CLOSE_WAIT",
    "LAST_ACK",
    "LISTEN",
    "CLOSING",
];

// ---- constants --------------------------------------------------------------

const VERSION: &str = "4.99.7";
const CMDL: usize = 9;
const RPTTM: u64 = 15;
const TMLIMIT: u32 = 15;
const TMLIMMIN: u32 = 2;
const OFFDECDIG: usize = 8;
const DEFAULT_NAME_TIMEOUT_MS: u32 = 80;

/// main.c's option mask for this dialect.
const RULES: &str = "?abc:D:d:e:f:F:g:hHi:JjK:lL:EMXnNo:Op:QPr:Rs:S:tT:u:UvVwx:";

/// Field ids -F accepts (FieldSel[] without file structs).
const FIELD_IDS: &str = "acdDfGikKMLlmnopgPrRsStTuzZ0";
/// select_default_fields(): all but raw device, zone and context.
const DEFAULT_FIELDS: &str = "acdDfGikKMLlmnopgPRsStTu";

// selection flags (lib/common.h SEL*)
const SELCMD: u32 = 0x0001;
const SELFD: u32 = 0x0004;
const SELNA: u32 = 0x0008;
const SELNET: u32 = 0x0010;
const SELNFS: u32 = 0x0020;
const SELNLINK: u32 = 0x0040;
const SELNM: u32 = 0x0080;
const SELPGID: u32 = 0x0100;
const SELPID: u32 = 0x0200;
const SELUID: u32 = 0x0400;
const SELUNX: u32 = 0x0800;
const SELALL: u32 = SELCMD
    | SELFD
    | SELNA
    | SELNET
    | SELNFS
    | SELNLINK
    | SELNM
    | SELPGID
    | SELPID
    | SELUID
    | SELUNX;

/// -d names arg.c knows; only cwd, txt, mem and unk occur on Windows.
const FD_NAMES: &[&str] = &[
    "unk", "cwd", "err", "NOFD", "rtd", "pd", "txt", "ltx", "mem", "DEL", "fp", "twd", "ctty",
    "jd.", "v86", "m86", "mmap",
];

const USAGE: &str = concat!(
    "lsof 4.99.7\n",
    " latest revision: https://github.com/lsof-org/lsof\n",
    " latest FAQ: https://github.com/lsof-org/lsof/blob/master/00FAQ\n",
    " latest (non-formatted) man page: https://github.com/lsof-org/lsof/blob/master/Lsof.8\n",
    " usage: [-?abEhHKlMnNoOPRtUvVX] [+|-c c] [+|-d s] [+D D] [+|-e s] [+|-f]\n",
    " [-F [f]] [-g [s]] [-i [i]] [+|-L [l]] [-o [o]] [-p s]\n",
    " [+|-r [t]] [-s [p:s]] [-S [t]] [-T [t]] [-u s] [+|-w] [-x [fl]] [--] [names]\n",
);

const USAGE_HINT: &str = "Use the ``-h'' option to get more help information.\n";

const HELP: &str = concat!(
    "Defaults in parentheses; comma-separated set (s) items; dash-separated ranges.\n",
    "  -?|-h list help          -a AND selections (OR)     -b avoid kernel blocks\n",
    "  -c c  cmd c ^c /c/[bix]  +c w  COMMAND width (9)    +d s  dir s files\n",
    "  -d s  select by FD set   +D D  dir D tree *SLOW?*   +|-e s  exempt s *RISKY*\n",
    "  -i select IPv[46] files  -l list UID numbers        -n no host names\n",
    "  -N select NFS files      -o list file offset        -O no overhead *RISKY*\n",
    "  -P no port names         -Q allow failed search     -R list paRent PID\n",
    "  -s list file size        -t terse listing           -T disable TCP/TPI info\n",
    "  -U select Unix socket    -v list version info       -V verbose search\n",
    "  +|-w  Warnings (+)       -H human readable size     -- end option scan\n",
    "  +f|-f  +filesystem or -file names   \n",
    "  -F [f] select fields; -F? for help  \n",
    "  +|-L [l] list (+) suppress (-) link counts < l (0 = all; default = 0)\n",
    "                                        -o o   o 0t offset digits (8)\n",
    "  -p s   exclude(^)|select PIDs         -S [t] t second stat timeout (15)\n",
    "  -T  s TCP/TPI St (s) info\n",
    "  -K [i] list|(i)gn tasKs    -X skip TCP&UDP* files\n",
    "  +|-E display endpoint info (+ also selects peers)\n  +|-M local RPC port names\n",
    "  -g [s] exclude(^)|select and print process group IDs\n",
    "  -i i   select by IPv[46] address: [46][proto][@host|addr][:svc_list|port_list]\n",
    "  +|-r [t[m<fmt>]] repeat every t seconds (15);  + until no files, - forever.\n",
    "       An optional suffix to t is m<fmt>; m must separate t from <fmt> and\n",
    "      <fmt> is an strftime(3) format for the marker line.\n",
    "  -s p:s  exclude(^)|select protocol (p = TCP|UDP) states by name(s).\n",
    "  -u s   exclude(^)|select login|UID set s\n",
    "  -x [fl] cross over +d|+D File systems or symbolic Links\n",
    "  names  select named files or files on named file systems\n",
    "Anyone can list all files; /dev warnings disabled; kernel ID check disabled.\n",
);

const FIELD_HELP: &str = concat!(
    "lsof:\tID    field description\n",
    "\t a    access: r = read; w = write; u = read/write\n",
    "\t c    command name\n",
    "\t d    device character code\n",
    "\t D    major/minor device number as 0x<hex>\n",
    "\t f    file descriptor\n",
    "\t G    file flaGs\n",
    "\t i    inode number\n",
    "\t k    link count\n",
    "\t K    task ID (TID)\n",
    "\t M    task comMand name\n",
    "\t l    lock: r/R = read; w/W = write; u = read/write\n",
    "\t L    login name\n",
    "\t m    marker between repeated output\n",
    "\t n    comment, name, Internet addresses\n",
    "\t o    file offset as 0t<dec> or 0x<hex>\n",
    "\t p    process ID (PID)\n",
    "\t g    process group ID (PGID)\n",
    "\t P    protocol name\n",
    "\t r    raw device number as 0x<hex>\n",
    "\t R    paRent PID\n",
    "\t s    file size\n",
    "\t S    stream module and device names\n",
    "\t t    file type\n",
    "\t T    TCP/TPI info\n",
    "\t u    user ID (UID)\n",
    "\t 0    (zero) use NUL field terminator instead of NL\n",
);

const VERSION_TEXT: &str = concat!(
    "lsof version information:\n",
    "    revision: 4.99.7\n",
    "    copyright notice: Copyright 1998 Purdue Research Foundation. All rights reserved.\n",
    "    latest revision: https://github.com/lsof-org/lsof\n",
    "    latest FAQ: https://github.com/lsof-org/lsof/blob/master/00FAQ\n",
    "    latest (non-formatted) man page: https://github.com/lsof-org/lsof/blob/master/Lsof.8\n",
    "    system info: Windows (WinuxCmd)\n",
    "    features enabled: ipv6\n",
    "    Anyone can list all files.\n",
    "    /dev warnings are disabled.\n",
    "    Kernel ID check is disabled.\n",
);

// ---- option state -------------------------------------------------------------

#[derive(Clone, Debug)]
struct IdSel {
    id: u32,
    excl: bool,
}

#[derive(Clone, Debug)]
struct UidSel {
    uid: u32,
    login: Option<String>,
    excl: bool,
}

#[derive(Clone, Debug)]
struct CmdSel {
    name: String,
    excl: bool,
}

struct CmdRx {
    rx: winux_regex::Regex,
    exp: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FdSpec {
    Range(u32, u32),
    Named(&'static str),
}

/// One -i address (struct nwad).
#[derive(Clone, Debug)]
struct Nwad {
    arg: String,
    /// 0, 4 or 6.
    af: u8,
    proto: Option<String>,
    addr: Option<IpAddr>,
    ports: Option<(u32, u32)>,
}

/// A searched-for file or file system (struct sfile).
#[derive(Clone, Debug)]
struct NameSel {
    aname: String,
    key: String,
    fs: bool,
    dev: Option<u32>,
    inode: Option<u64>,
}

struct Opts {
    and: bool,
    cmd_lim: usize,
    cmds: Vec<CmdSel>,
    cmd_rx: Vec<CmdRx>,
    fds: Vec<FdSpec>,
    fd_excl: Option<bool>,
    pids: Vec<IdSel>,
    pgids: Vec<IdSel>,
    uids: Vec<UidSel>,
    tasks: bool,
    endpoints: bool,
    expand: bool,
    rpc: bool,
    skip_net: bool,
    fnet: bool,
    fnet_ty: u8,
    nwads: Vec<Nwad>,
    funix: bool,
    fnfs: bool,
    names: Vec<NameSel>,
    exempt: Vec<String>,
    tcp_in: Vec<&'static str>,
    tcp_ex: Vec<&'static str>,
    fpgid: bool,
    fppid: bool,
    futol: bool,
    fhost: bool,
    fport: bool,
    foffset: bool,
    fsize: bool,
    off_dig: usize,
    fhuman: bool,
    fterse: bool,
    fwarn: bool,
    fverbose: bool,
    fsearch_err: bool,
    ftcp_state: bool,
    fnlink: bool,
    nlink: u64,
    ffield: bool,
    fields: Vec<char>,
    terminator: char,
    json: bool,
    jsonl: bool,
    fhelp: bool,
    fh: bool,
    version: bool,
    rpt: u64,
    rpt_plus: bool,
    rpt_max: u64,
    rpt_fmt: Option<String>,
    ffilesys: u8,
    xover: bool,
    fxover_fs: bool,
    fxover_link: bool,
    avoid_stat: bool,
    direct_stat: bool,
    stat_timeout_ms: u32,
    name_timeout_ms: u32,
    no_headers: bool,
    selflags: u32,
    all_proc: bool,
    err_stat: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            and: false,
            cmd_lim: CMDL,
            cmds: Vec::new(),
            cmd_rx: Vec::new(),
            fds: Vec::new(),
            fd_excl: None,
            pids: Vec::new(),
            pgids: Vec::new(),
            uids: Vec::new(),
            tasks: false,
            endpoints: false,
            expand: false,
            rpc: false,
            skip_net: false,
            fnet: false,
            fnet_ty: 0,
            nwads: Vec::new(),
            funix: false,
            fnfs: false,
            names: Vec::new(),
            exempt: Vec::new(),
            tcp_in: Vec::new(),
            tcp_ex: Vec::new(),
            fpgid: false,
            fppid: false,
            futol: true,
            fhost: true,
            fport: true,
            foffset: false,
            fsize: false,
            off_dig: OFFDECDIG,
            fhuman: false,
            fterse: false,
            fwarn: false,
            fverbose: false,
            fsearch_err: true,
            ftcp_state: true,
            fnlink: false,
            nlink: 0,
            ffield: false,
            fields: Vec::new(),
            terminator: '\n',
            json: false,
            jsonl: false,
            fhelp: false,
            fh: false,
            version: false,
            rpt: 0,
            rpt_plus: false,
            rpt_max: 0,
            rpt_fmt: None,
            ffilesys: 0,
            xover: false,
            fxover_fs: false,
            fxover_link: false,
            avoid_stat: false,
            direct_stat: false,
            stat_timeout_ms: TMLIMIT * 1000,
            name_timeout_ms: DEFAULT_NAME_TIMEOUT_MS,
            no_headers: false,
            selflags: 0,
            all_proc: false,
            err_stat: false,
        }
    }
}

impl Opts {
    /// FieldSel[].st: the PID and marker fields are always on.
    fn has(&self, f: char) -> bool {
        f == 'p' || f == 'm' || self.fields.contains(&f)
    }
}

/// Selecting a field also sets the option it implies (FieldSel opt/ov).
fn select_field(o: &mut Opts, f: char) {
    if !o.fields.contains(&f) {
        o.fields.push(f);
    }
    match f {
        'k' => o.fnlink = true,
        'g' => o.fpgid = true,
        'R' => o.fppid = true,
        'T' => o.ftcp_state = true,
        _ => {}
    }
}

fn select_default_fields(o: &mut Opts) {
    for f in DEFAULT_FIELDS.chars() {
        select_field(o, f);
    }
}

// ---- GetOpt -------------------------------------------------------------------

/// main.c GetOpt(): `-`/`+` clusters; a rule letter followed by ':' may
/// take a value (attached, or the next argument unless it is "--"); the
/// caller may push the value back to be read again as options.
struct GetOpt<'a> {
    argv: &'a [String],
    x1: usize,
    x2: usize,
    bk: (usize, usize),
    prefix: char,
}

enum Next {
    Opt(char, char, Option<String>),
    Colon,
    Illegal(char),
}

impl<'a> GetOpt<'a> {
    fn new(argv: &'a [String]) -> Self {
        GetOpt {
            argv,
            x1: 0,
            x2: 0,
            bk: (0, 0),
            prefix: '-',
        }
    }

    fn next(&mut self) -> Option<Next> {
        if self.x2 == 0 {
            let a = self.argv.get(self.x1)?;
            if !(a.starts_with('-') || a.starts_with('+')) || a.chars().count() < 2 {
                return None;
            }
            if a == "--" || a == "++" {
                self.x1 += 1;
                return None;
            }
            self.prefix = if a.starts_with('+') { '+' } else { '-' };
            self.x2 = 1;
        }
        let cur: Vec<char> = self.argv[self.x1].chars().collect();
        let c = cur[self.x2];
        let rule = if c == ':' { None } else { RULES.find(c) };
        let Some(at) = rule else {
            self.x2 += 1;
            if self.x2 >= cur.len() {
                self.x1 += 1;
                self.x2 = 0;
            }
            return Some(if c == ':' {
                Next::Colon
            } else {
                Next::Illegal(c)
            });
        };
        if RULES[at + c.len_utf8()..].starts_with(':') {
            let value = if self.x2 + 1 < cur.len() {
                self.bk = (self.x1, self.x2 + 1);
                let v: String = cur[self.x2 + 1..].iter().collect();
                self.x1 += 1;
                Some(v)
            } else {
                self.x1 += 1;
                match self.argv.get(self.x1) {
                    Some(v) if v != "--" => {
                        self.bk = (self.x1, 0);
                        self.x1 += 1;
                        Some(v.clone())
                    }
                    _ => None,
                }
            };
            self.x2 = 0;
            Some(Next::Opt(self.prefix, c, value))
        } else {
            self.x2 += 1;
            if self.x2 >= cur.len() {
                self.x2 = 0;
                self.x1 += 1;
            }
            Some(Next::Opt(self.prefix, c, None))
        }
    }

    /// GOx1 = GObk[0]; GOx2 = GObk[1] + skip.
    fn push_back(&mut self, skip: usize) {
        self.x1 = self.bk.0;
        self.x2 = self.bk.1 + skip;
        if self.x2 > 0 && self.x2 >= self.argv[self.x1].chars().count() {
            self.x1 += 1;
            self.x2 = 0;
        }
    }

    fn rest(&self) -> &'a [String] {
        &self.argv[self.x1.min(self.argv.len())..]
    }
}

/// Diagnostics, printed in order once parsing ends.
struct Diag<'a> {
    ctx: &'a Ctx<'a>,
    lines: Vec<String>,
    /// Error(): exit at once, without the usage text.
    fatal: bool,
}

impl Diag<'_> {
    fn say(&mut self, msg: String) {
        self.lines.push(format!("lsof: {msg}"));
    }
}

enum Parsed {
    Run(Box<Opts>, Vec<String>),
    Usage(Box<Opts>, bool),
    Fatal,
}

fn starts_opt(v: Option<&str>) -> bool {
    v.is_some_and(|s| s.starts_with('-') || s.starts_with('+'))
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// The leading decimal digits of `s` (saturating) and their count.
fn leading_number(s: &str) -> (u64, usize) {
    let n = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    let v = s.as_bytes()[..n].iter().fold(0u64, |a, b| {
        a.saturating_mul(10).saturating_add(u64::from(b - b'0'))
    });
    (v, n)
}

/// C's `id = id * 10 + digit` on an int-sized id.
fn wrapping_id(digits: &str) -> u32 {
    digits.bytes().fold(0u32, |a, b| {
        a.wrapping_mul(10).wrapping_add(u32::from(b - b'0'))
    })
}

/// Pre-2.0 long spellings, up to a "--".
fn translate_legacy(args: &[String], o: &mut Opts, d: &mut Diag, err: &mut bool) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            out.extend(args[i..].iter().cloned());
            break;
        }
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) if a.starts_with("--") => (n, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let short = match name {
            "--pid" => Some("-p"),
            "--descriptor" => Some("-d"),
            "--user" => Some("-u"),
            _ => None,
        };
        if let Some(short) = short {
            match inline {
                Some(v) => out.push(format!("{short}{v}")),
                None => {
                    out.push(short.to_string());
                    if let Some(v) = args.get(i + 1) {
                        out.push(v.clone());
                        i += 1;
                    }
                }
            }
            i += 1;
            continue;
        }
        match name {
            "--internet" => out.push(format!("-i{}", inline.unwrap_or_default())),
            "--field" => out.push("-F".to_string()),
            "--no-port-translation" => out.push("-P".to_string()),
            "--no-headers" => o.no_headers = true,
            "--timeout-ms" => {
                let v = match inline {
                    Some(v) => Some(v),
                    None => {
                        i += 1;
                        args.get(i).cloned()
                    }
                };
                match v.as_deref().and_then(|s| s.parse::<u32>().ok()) {
                    Some(ms) if ms > 0 => o.name_timeout_ms = ms,
                    _ => {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.timeout",
                            "invalid --timeout-ms value: {value}",
                            value = v.unwrap_or_default()
                        ));
                        *err = true;
                    }
                }
            }
            "--help" => out.push("-h".to_string()),
            "--version" => out.push("-v".to_string()),
            _ => out.push(a.clone()),
        }
        i += 1;
    }
    out
}

fn parse(args: &[String], d: &mut Diag, c: &dyn Collector) -> Parsed {
    let ctx = d.ctx;
    let mut o = Opts::default();
    let mut err = false;
    let argv = translate_legacy(args, &mut o, d, &mut err);
    let mut g = GetOpt::new(&argv);
    while let Some(next) = g.next() {
        let (p, ch, v) = match next {
            Next::Colon => {
                d.say(i18n::text(
                    ctx,
                    "command.lsof.error.colon_option",
                    "colon is an illegal option character.",
                ));
                err = true;
                continue;
            }
            Next::Illegal(ch) => {
                d.say(tr!(
                    ctx,
                    "command.lsof.error.illegal_option",
                    "illegal option character: {option}",
                    option = ch
                ));
                err = true;
                continue;
            }
            Next::Opt(p, ch, v) => (p, ch, v),
        };
        let plus = p == '+';
        let val = v.as_deref();
        let dashed = starts_opt(val);
        match ch {
            'K' => {
                o.tasks = val != Some("i");
                if o.tasks && val.is_some() {
                    g.push_back(0);
                }
            }
            'X' => o.skip_net = !o.skip_net,
            'E' => {
                o.endpoints = true;
                o.expand = plus;
            }
            'M' => o.rpc = plus,
            'a' => o.and = true,
            'b' => o.avoid_stat = true,
            'c' if plus => match val {
                Some(s) if s.starts_with(|ch: char| ch.is_ascii_digit()) => {
                    o.cmd_lim = leading_number(s).0.min(usize::MAX as u64) as usize;
                }
                _ => {
                    d.say(i18n::text(
                        ctx,
                        "command.lsof.error.c_width",
                        "+c not followed by width number",
                    ));
                    err = true;
                    if val.is_some() {
                        g.push_back(0);
                    }
                }
            },
            'c' => {
                let ok = match val {
                    Some(s) if s.starts_with('/') => enter_cmd_regex(&mut o, d, s),
                    _ => enter_cmd(&mut o, d, val),
                };
                err |= !ok;
            }
            'd' | 'D' if plus => {
                if enter_dir(&mut o, d, c, val, ch == 'D') {
                    o.xover = true;
                } else {
                    err = true;
                }
            }
            'd' => err |= !enter_fd(&mut o, d, val),
            'D' => {
                d.say(i18n::text(
                    ctx,
                    "command.lsof.error.d_unsupported",
                    "unsupported option: -D",
                ));
                err = true;
            }
            'e' => err |= !enter_efsys(&mut o, d, c, val),
            'f' => {
                if val.is_none() || dashed {
                    o.ffilesys = if plus { 2 } else { 1 };
                    if val.is_some() {
                        g.push_back(0);
                    }
                } else {
                    d.say(tr!(
                        ctx,
                        "command.lsof.error.f_string",
                        "unknown string for {prefix}f: {value}",
                        prefix = p,
                        value = val.unwrap_or_default()
                    ));
                    err = true;
                }
            }
            'F' => {
                if val.is_none() || dashed || val == Some("0") {
                    if dashed {
                        g.push_back(0);
                    } else if val == Some("0") {
                        o.terminator = '\0';
                    }
                    select_default_fields(&mut o);
                    o.ffield = true;
                } else if val == Some("?") {
                    o.fh = true;
                } else {
                    for f in val.unwrap_or_default().chars() {
                        if FIELD_IDS.contains(f) {
                            select_field(&mut o, f);
                            match f {
                                '0' => o.terminator = '\0',
                                'o' => o.foffset = true,
                                _ => {}
                            }
                        } else {
                            d.say(tr!(
                                ctx,
                                "command.lsof.error.unknown_field",
                                "unknown field: {field}",
                                field = f
                            ));
                            err = true;
                        }
                    }
                    o.ffield = true;
                }
            }
            'g' => {
                if let Some(s) = val {
                    if dashed {
                        g.push_back(0);
                    } else {
                        err |= !enter_id(&mut o, d, s, true);
                    }
                }
                o.fpgid = true;
            }
            'H' => o.fhuman = true,
            'h' | '?' => o.fhelp = true,
            'J' | 'j' => {
                if plus {
                    d.say(tr!(
                        ctx,
                        "command.lsof.error.plus_json",
                        "+{option} is not supported",
                        option = ch
                    ));
                    err = true;
                } else {
                    if ch == 'J' {
                        o.json = true;
                    } else {
                        o.jsonl = true;
                    }
                    o.ffield = true;
                }
            }
            'i' => {
                if val.is_none() || dashed {
                    o.fnet = true;
                    o.fnet_ty = 0;
                    if val.is_some() {
                        g.push_back(0);
                    }
                } else {
                    err |= !enter_network_address(&mut o, d, c, val.unwrap_or_default());
                }
            }
            'l' => o.futol = false,
            'L' => {
                o.fnlink = plus;
                match val {
                    None => o.nlink = 0,
                    Some(_) if dashed => {
                        o.nlink = 0;
                        g.push_back(0);
                    }
                    Some(s) => {
                        let (num, n) = leading_number(s);
                        if n > 0 {
                            if plus {
                                o.nlink = num;
                                o.selflags |= SELNLINK;
                            } else {
                                d.say(i18n::text(
                                    ctx,
                                    "command.lsof.error.l_number",
                                    "no number may follow -L",
                                ));
                                err = true;
                            }
                        } else {
                            o.nlink = 0;
                        }
                        if n < s.len() {
                            g.push_back(n);
                        }
                    }
                }
            }
            'n' => o.fhost = plus,
            'N' => o.fnfs = true,
            'o' => match val {
                None => o.foffset = true,
                Some(_) if dashed => {
                    o.foffset = true;
                    g.push_back(0);
                }
                Some(s) => {
                    let (num, n) = leading_number(s);
                    if n > 0 {
                        o.off_dig = num.min(64) as usize;
                    } else {
                        o.foffset = true;
                    }
                    if n < s.len() {
                        g.push_back(n);
                    }
                }
            },
            'O' => o.direct_stat = true,
            'p' => match val {
                Some(s) => err |= !enter_id(&mut o, d, s, false),
                None => {
                    d.say(i18n::text(
                        ctx,
                        "command.lsof.error.no_pid",
                        "no process ID specified",
                    ));
                    err = true;
                }
            },
            'Q' => o.fsearch_err = false,
            'P' => o.fport = plus,
            'r' => {
                if plus {
                    o.rpt_plus = true;
                }
                match val {
                    None => o.rpt = RPTTM,
                    Some(_) if dashed => {
                        o.rpt = RPTTM;
                        g.push_back(0);
                    }
                    Some(s) => {
                        let (num, n) = leading_number(s);
                        o.rpt = if n > 0 { num } else { RPTTM };
                        let mut rest = s[n..].trim_start_matches(' ');
                        if !s[n..].is_empty() {
                            if let Some(r) = rest.strip_prefix('c') {
                                let (cnt, k) = leading_number(r);
                                o.rpt_max = cnt;
                                rest = &r[k..];
                            }
                            if let Some(fmt) = rest.strip_prefix('m') {
                                if marker_text(ctx, c.now(), fmt).is_empty() {
                                    d.say(tr!(
                                        ctx,
                                        "command.lsof.error.r_format",
                                        "illegal <fmt>: \"{fmt}\"",
                                        fmt = fmt
                                    ));
                                    err = true;
                                } else {
                                    o.rpt_fmt = Some(fmt.to_string());
                                }
                            } else if !rest.is_empty() {
                                g.push_back(n);
                            }
                        }
                    }
                }
            }
            'R' => o.fppid = true,
            's' => {
                if val.is_none() || dashed {
                    o.fsize = true;
                    if val.is_some() {
                        g.push_back(0);
                    }
                } else {
                    err |= !enter_state_spec(&mut o, d, val.unwrap_or_default());
                }
            }
            'S' => match val {
                None => o.stat_timeout_ms = TMLIMIT * 1000,
                Some(_) if dashed => {
                    o.stat_timeout_ms = TMLIMIT * 1000;
                    g.push_back(0);
                }
                Some(s) => {
                    let (num, n) = leading_number(s);
                    let mut secs = if n > 0 {
                        num.min(u64::from(u32::MAX)) as u32
                    } else {
                        TMLIMIT
                    };
                    if n < s.len() {
                        g.push_back(n);
                    }
                    if secs < TMLIMMIN {
                        d.say(tr!(
                            ctx,
                            "command.lsof.error.s_time",
                            "WARNING: -S time ({time}) changed to {min}",
                            time = secs,
                            min = TMLIMMIN
                        ));
                        secs = TMLIMMIN;
                    }
                    o.stat_timeout_ms = secs.saturating_mul(1000);
                }
            },
            't' => {
                o.fterse = true;
                o.fwarn = true;
            }
            'T' => match val {
                None => o.ftcp_state = plus,
                Some(_) if dashed => {
                    o.ftcp_state = plus;
                    g.push_back(0);
                }
                Some(s) => {
                    o.ftcp_state = false;
                    for f in s.chars() {
                        if f == 's' {
                            o.ftcp_state = true;
                        } else {
                            d.say(tr!(
                                ctx,
                                "command.lsof.error.t_selection",
                                "unsupported TCP/TPI info selection: {selection}",
                                selection = f
                            ));
                            err = true;
                        }
                    }
                }
            },
            'u' => match val {
                Some(s) => err |= !enter_uid(&mut o, d, c, s),
                None => {
                    d.say(i18n::text(
                        ctx,
                        "command.lsof.error.no_uids",
                        "no UIDs specified",
                    ));
                    err = true;
                }
            },
            'U' => o.funix = true,
            'v' => o.version = true,
            'V' => o.fverbose = true,
            'w' => o.fwarn = !plus,
            'x' => match val {
                None => {
                    o.fxover_fs = true;
                    o.fxover_link = true;
                }
                Some(_) if dashed => {
                    o.fxover_fs = true;
                    o.fxover_link = true;
                    g.push_back(0);
                }
                Some(s) => {
                    for f in s.chars() {
                        match f {
                            'f' => o.fxover_fs = true,
                            'l' => o.fxover_link = true,
                            _ => {
                                d.say(tr!(
                                    ctx,
                                    "command.lsof.error.x_option",
                                    "unknown cross-over option: {option}",
                                    option = f
                                ));
                                err = true;
                            }
                        }
                    }
                }
            },
            _ => {
                d.say(tr!(
                    ctx,
                    "command.lsof.error.unknown_option",
                    "unknown option ({option})",
                    option = ch
                ));
                err = true;
            }
        }
        if d.fatal {
            return Parsed::Fatal;
        }
    }
    let names = g.rest().to_vec();

    // argument consistency (main.c)
    for st in TCP_STATES {
        if o.tcp_in.contains(st) && o.tcp_ex.contains(st) {
            d.say(tr!(
                ctx,
                "command.lsof.error.tcp_state_conflict",
                "can't include and exclude TCP state: {state}",
                state = st
            ));
            err = true;
        }
    }
    if o.fsize && o.foffset {
        d.say(i18n::text(
            ctx,
            "command.lsof.error.o_and_s",
            "-o and -s are mutually exclusive",
        ));
        err = true;
    }
    if o.ffield {
        if o.fterse {
            d.say(i18n::text(
                ctx,
                "command.lsof.error.f_and_t",
                "-F and -t are mutually exclusive",
            ));
            err = true;
        }
        if let Some(fmt) = &o.rpt_fmt {
            if has_newline_conversion(fmt) {
                d.say(tr!(
                    ctx,
                    "command.lsof.error.r_newline",
                    "%n illegal in -r m<fmt> when -F has been specified: \"{fmt}\"",
                    fmt = fmt
                ));
                err = true;
            }
        }
    }
    if (o.fxover_fs || o.fxover_link) && !o.xover {
        d.say(i18n::text(
            ctx,
            "command.lsof.error.x_needs_d",
            "-x must accompany +d or +D",
        ));
        err = true;
    }
    if o.json && o.jsonl {
        d.say(i18n::text(
            ctx,
            "command.lsof.error.json_both",
            "-J and -j are mutually exclusive",
        ));
        err = true;
    }
    if (o.json || o.jsonl) && o.fterse {
        d.say(i18n::text(
            ctx,
            "command.lsof.error.json_terse",
            "-J/-j and -t are mutually exclusive",
        ));
        err = true;
    }
    if (o.json || o.jsonl) && !o.fields.iter().any(|&f| f != 'p' && f != 'm') {
        select_default_fields(&mut o);
    }
    if err || o.fhelp || o.fh || o.version {
        return Parsed::Usage(Box::new(o), err);
    }
    Parsed::Run(Box::new(o), names)
}

/// A %n conversion in a strftime format ("%%" is a literal percent).
fn has_newline_conversion(fmt: &str) -> bool {
    let mut it = fmt.chars();
    while let Some(ch) = it.next() {
        if ch == '%' && it.next() == Some('n') {
            return true;
        }
    }
    false
}

/// enter_cmd(): -c [^]name, matched as a prefix of the command name.
fn enter_cmd(o: &mut Opts, d: &mut Diag, s: Option<&str>) -> bool {
    let Some(s) = s.filter(|s| !s.starts_with('-') && !s.starts_with('+')) else {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.missing_value",
            "missing {option} option value",
            option = "-c"
        ));
        return false;
    };
    let (excl, body) = match s.strip_prefix('^') {
        Some(r) => (true, r),
        None => (false, s),
    };
    // Commands are image names without ".exe" (the ps comm); accept the
    // spelling with the extension too.
    let name = crate::ps::model::comm_of_image(body);
    if let Some(other) = o.cmds.iter().find(|c| c.excl != excl && c.name == name) {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.c_conflict",
            "-c^{first} and -c{second} conflict.",
            first = other.name,
            second = name
        ));
        return false;
    }
    o.cmds.push(CmdSel { name, excl });
    true
}

/// lsof_select_process_regex(): -c /RE/[bix].
fn enter_cmd_regex(o: &mut Opts, d: &mut Diag, x: &str) -> bool {
    let shown = safe_str(x);
    let body = &x[1..];
    let Some(end) = body.find('/') else {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.regex_end",
            "regexp doesn't end with '/': {regex}",
            regex = shown
        ));
        return false;
    };
    let (exp, mods) = (&body[..end], &body[end + 1..]);
    let (mut b, mut i, mut x_mod, mut bx) = (0, 0, 0, 0);
    let (mut extended, mut icase, mut bad) = (true, false, false);
    for m in mods.chars() {
        match m {
            'b' => {
                b += 1;
                if b > 1 {
                    if b == 2 {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.regex_b_twice",
                            "b regexp modifier already used: {regex}",
                            regex = shown
                        ));
                    }
                    bad = true;
                } else if x_mod > 0 {
                    bx += 1;
                    if bx == 1 {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.regex_bx",
                            "b and x regexp modifiers conflict: {regex}",
                            regex = shown
                        ));
                    }
                    bad = true;
                } else {
                    extended = false;
                }
            }
            'i' => {
                i += 1;
                if i > 1 {
                    if i == 2 {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.regex_i_twice",
                            "i regexp modifier already used: {regex}",
                            regex = shown
                        ));
                    }
                    bad = true;
                } else {
                    icase = true;
                }
            }
            'x' => {
                x_mod += 1;
                if x_mod > 1 {
                    if x_mod == 2 {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.regex_x_twice",
                            "x regexp modifier already used: {regex}",
                            regex = shown
                        ));
                    }
                    bad = true;
                } else if b > 0 {
                    bx += 1;
                    if bx == 1 {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.regex_bx",
                            "b and x regexp modifiers conflict: {regex}",
                            regex = shown
                        ));
                    }
                    bad = true;
                } else {
                    extended = true;
                }
            }
            other => {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.regex_modifier",
                    "invalid regexp modifier: {modifier}",
                    modifier = other
                ));
                bad = true;
            }
        }
    }
    if bad {
        return false;
    }
    let syntax = if extended {
        winux_regex::Syntax::Extended
    } else {
        winux_regex::Syntax::Basic
    };
    let compiled = if icase {
        winux_regex::Regex::compile_ignore_case(syntax, exp)
    } else {
        winux_regex::Regex::compile(syntax, exp)
    };
    match compiled {
        Ok(rx) => {
            o.cmd_rx.push(CmdRx {
                rx,
                exp: exp.to_string(),
            });
            true
        }
        Err(e) => {
            d.say(tr!(
                d.ctx,
                "command.lsof.error.regex_error",
                "regexp error: {regex}: {reason}",
                regex = shown,
                reason = e.message()
            ));
            false
        }
    }
}

/// enter_fd(): -d [^]fd|name|lo-hi,...
fn enter_fd(o: &mut Opts, d: &mut Diag, f: Option<&str>) -> bool {
    let Some(f) = f.filter(|s| !s.is_empty()) else {
        d.say(i18n::text(
            d.ctx,
            "command.lsof.error.no_fd",
            "no file descriptor specified",
        ));
        return false;
    };
    let mut ok = true;
    for item in f.split(',') {
        let (excl, body) = match item.strip_prefix('^') {
            Some(r) => (true, r),
            None => (false, item),
        };
        if body.is_empty() {
            continue;
        }
        let (spec, shown) = if let Some(dash) = body.rfind('-') {
            let (lo, hi) = (&body[..dash], &body[dash + 1..]);
            if lo.is_empty() || hi.is_empty() {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.fd_range",
                    "illegal FD range for -d: {range}",
                    range = safe_str(body)
                ));
                ok = false;
                continue;
            }
            if !is_digits(lo) || !is_digits(hi) {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.fd_range_digit",
                    "non-digit in -d FD range: {range}",
                    range = safe_str(body)
                ));
                ok = false;
                continue;
            }
            let (lo, hi) = (wrapping_id(lo), wrapping_id(hi));
            if lo >= hi {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.fd_range_order",
                    "-d FD range's low >= its high: {range}",
                    range = safe_str(body)
                ));
                ok = false;
                continue;
            }
            (FdSpec::Range(lo, hi), format!("{lo}-{hi}"))
        } else if is_digits(body) {
            let n = wrapping_id(body);
            (FdSpec::Range(n, n), body.to_string())
        } else if body == "fd" {
            (FdSpec::Range(0, i32::MAX as u32), body.to_string())
        } else if let Some(&name) = FD_NAMES.iter().find(|n| **n == body) {
            (FdSpec::Named(name), body.to_string())
        } else {
            d.say(i18n::text(
                d.ctx,
                "command.lsof.error.fd_type",
                "invalid fd type given in -d option",
            ));
            d.fatal = true;
            return false;
        };
        if let Some(list_excl) = o.fd_excl {
            if list_excl != excl {
                if !o.fwarn {
                    let fd = format!("{}{shown}", if excl { "^" } else { "" });
                    d.say(if excl {
                        tr!(
                            d.ctx,
                            "command.lsof.error.fd_exclude_in_include",
                            "exclude in an include -d list: {fd}",
                            fd = fd
                        )
                    } else {
                        tr!(
                            d.ctx,
                            "command.lsof.error.fd_include_in_exclude",
                            "include in an exclude -d list: {fd}",
                            fd = fd
                        )
                    });
                }
                ok = false;
                continue;
            }
        }
        if !o.fds.contains(&spec) {
            o.fds.push(spec);
        }
        o.fd_excl = Some(excl);
    }
    ok
}

/// enter_id(): -p / -g [^]id,...
fn enter_id(o: &mut Opts, d: &mut Diag, p: &str, pgid: bool) -> bool {
    let mut ok = true;
    let mut rest = p;
    while !rest.is_empty() {
        let (item, tail) = match rest.find(',') {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => (rest, ""),
        };
        rest = tail;
        let (excl, digits) = match item.strip_prefix('^') {
            Some(r) => (true, r),
            None => (false, item),
        };
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            d.say(if pgid {
                tr!(
                    d.ctx,
                    "command.lsof.error.illegal_pgid",
                    "illegal process group ID: {arg}",
                    arg = safe_str(p)
                )
            } else {
                tr!(
                    d.ctx,
                    "command.lsof.error.illegal_pid",
                    "illegal process ID: {arg}",
                    arg = safe_str(p)
                )
            });
            return false;
        }
        let id = wrapping_id(digits);
        let list = if pgid { &mut o.pgids } else { &mut o.pids };
        match list.iter().find(|s| s.id == id) {
            Some(s) if s.excl == excl => {}
            Some(_) => {
                d.say(if pgid {
                    tr!(
                        d.ctx,
                        "command.lsof.error.pgid_conflict",
                        "PGID {id} has been included and excluded.",
                        id = id as i32
                    )
                } else {
                    tr!(
                        d.ctx,
                        "command.lsof.error.pid_conflict",
                        "PID {id} has been included and excluded.",
                        id = id as i32
                    )
                });
                ok = false;
            }
            None => list.push(IdSel { id, excl }),
        }
    }
    ok
}

/// enter_uid(): -u [^]login|uid,...
fn enter_uid(o: &mut Opts, d: &mut Diag, c: &dyn Collector, us: &str) -> bool {
    let mut ok = true;
    let mut rest = us;
    while !rest.is_empty() {
        let (item, tail) = match rest.find(',') {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => (rest, ""),
        };
        rest = tail;
        let (excl, body) = match item.strip_prefix('^') {
            Some(r) => (true, r),
            None => (false, item),
        };
        let (uid, login) = if body.bytes().all(|b| b.is_ascii_digit()) {
            (wrapping_id(body), None)
        } else {
            match c.user_id(body) {
                Some(uid) => (uid, Some(body.to_string())),
                None => {
                    d.say(tr!(
                        d.ctx,
                        "command.lsof.error.no_uid",
                        "can't get UID for {name}",
                        name = safe_str(body)
                    ));
                    ok = false;
                    continue;
                }
            }
        };
        match o.uids.iter().find(|u| u.uid == uid) {
            Some(u) if u.excl == excl => {}
            Some(_) => {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.uid_conflict",
                    "UID {uid} has been included and excluded.",
                    uid = uid as i32
                ));
                ok = false;
            }
            None => o.uids.push(UidSel { uid, login, excl }),
        }
    }
    ok
}

/// enter_state_spec(): -s TCP:[^]state,...
fn enter_state_spec(o: &mut Opts, d: &mut Diag, ss: &str) -> bool {
    let head = ss.get(..4).unwrap_or("");
    let proto = if head.eq_ignore_ascii_case("tcp:") {
        "TCP"
    } else if head.eq_ignore_ascii_case("udp:") {
        "UDP"
    } else {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.s_protocol",
            "unknown -s protocol: \"{spec}\"",
            spec = ss
        ));
        return false;
    };
    let rest = &ss[4..];
    if rest.is_empty() {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.s_no_names",
            "no {protocol} state names in: {spec}",
            protocol = proto,
            spec = ss
        ));
        return false;
    }
    if proto == "UDP" {
        // The Windows UDP table has no states.
        d.say(tr!(
            d.ctx,
            "command.lsof.error.s_unavailable",
            "no {protocol} state names available: {spec}",
            protocol = proto,
            spec = ss
        ));
        return false;
    }
    let mut ok = true;
    let mut cur = rest;
    while !cur.is_empty() {
        let (excl, body) = match cur.strip_prefix('^') {
            Some(r) => (true, r),
            None => (false, cur),
        };
        let (name, tail) = match body.find(',') {
            Some(i) => (&body[..i], &body[i + 1..]),
            None => (body, ""),
        };
        cur = tail;
        if name.is_empty() {
            d.say(tr!(
                d.ctx,
                "command.lsof.error.s_null_name",
                "NULL {protocol} state name in: {spec}",
                protocol = proto,
                spec = ss
            ));
            ok = false;
            continue;
        }
        let Some(&st) = TCP_STATES.iter().find(|s| s.eq_ignore_ascii_case(name)) else {
            d.say(tr!(
                d.ctx,
                "command.lsof.error.tcp_state",
                "unknown {protocol} state name: {name}",
                protocol = proto,
                name = name
            ));
            ok = false;
            continue;
        };
        let list = if excl { &mut o.tcp_ex } else { &mut o.tcp_in };
        if list.contains(&st) {
            d.say(if excl {
                tr!(
                    d.ctx,
                    "command.lsof.error.s_duplicate_ex",
                    "duplicate {protocol} exclusion: {name}",
                    protocol = proto,
                    name = name
                )
            } else {
                tr!(
                    d.ctx,
                    "command.lsof.error.s_duplicate_in",
                    "duplicate {protocol} inclusion: {name}",
                    protocol = proto,
                    name = name
                )
            });
            ok = false;
            continue;
        }
        list.push(st);
    }
    ok
}

/// isIPv4addr(): a dotted quad up to the end or a ':'.
fn ipv4_prefix(s: &str) -> Option<(Ipv4Addr, &str)> {
    let end = s.find(':').unwrap_or(s.len());
    let a = s[..end].parse::<Ipv4Addr>().ok()?;
    Some((a, &s[end..]))
}

fn lookup_service(
    d: &mut Diag,
    c: &dyn Collector,
    proto: Option<&str>,
    name: &str,
    spec: &str,
) -> Option<u32> {
    match proto {
        Some(p) => match c.service_port(name, p) {
            Some(port) => Some(u32::from(port)),
            None => {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.i_service_proto",
                    "unknown service {service} for {protocol} in: -i {spec}",
                    service = name,
                    protocol = p,
                    spec = spec
                ));
                None
            }
        },
        None => {
            let t = c.service_port(name, "tcp");
            let u = c.service_port(name, "udp");
            match (t, u) {
                (None, None) => {
                    d.say(tr!(
                        d.ctx,
                        "command.lsof.error.i_service",
                        "unknown service {service} in: -i {spec}",
                        service = name,
                        spec = spec
                    ));
                    None
                }
                (Some(t), Some(u)) if t != u => {
                    d.say(tr!(
                        d.ctx,
                        "command.lsof.error.i_service_conflict",
                        "TCP={tcp} and UDP={udp} {service} ports conflict;\n      specify \"tcp:{service}\" or \"udp:{service}\": -i {spec}",
                        tcp = t,
                        udp = u,
                        service = name,
                        spec = spec
                    ));
                    None
                }
                (Some(t), _) => Some(u32::from(t)),
                (None, Some(u)) => Some(u32::from(u)),
            }
        }
    }
}

/// enter_network_address(): [46][proto][@host|addr][:svc_list|port_list].
fn enter_network_address(o: &mut Opts, d: &mut Diag, c: &dyn Collector, na: &str) -> bool {
    let spec = safe_str(na);
    let unacceptable_address = |d: &mut Diag| {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.i_address",
            "unacceptable Internet address in: -i {spec}",
            spec = spec
        ));
        false
    };
    let unacceptable_port = |d: &mut Diag| {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.i_port",
            "unacceptable port specification in: -i {spec}",
            spec = spec
        ));
        false
    };
    let mut wa = na;
    let mut ft: u8 = 0;
    if wa.starts_with('4') || wa.starts_with('6') {
        ft = if wa.starts_with('4') { 4 } else { 6 };
        wa = &wa[1..];
        if wa.is_empty() {
            if !o.fnet {
                o.fnet = true;
                o.fnet_ty = ft;
            } else if o.fnet_ty != 0 {
                if o.fnet_ty != ft {
                    o.fnet_ty = 0;
                }
            } else {
                o.fnet_ty = ft;
            }
            return true;
        }
    } else if o.fnet {
        ft = o.fnet_ty;
    }
    let mut proto = None;
    if !wa.is_empty() && !wa.starts_with('@') && !wa.starts_with(':') {
        let end = wa.find(['@', ':']).unwrap_or(wa.len());
        let p = &wa[..end];
        if !["tcp", "udp", "udplite"]
            .iter()
            .any(|k| p.eq_ignore_ascii_case(k))
        {
            d.say(tr!(
                d.ctx,
                "command.lsof.error.i_protocol",
                "unknown protocol name ({protocol}) in: -i {spec}",
                protocol = p,
                spec = spec
            ));
            return false;
        }
        proto = Some(p.to_ascii_lowercase());
        wa = &wa[end..];
    }
    // (address, its family)
    let mut addrs: Vec<(Option<IpAddr>, u8)> = vec![(None, ft)];
    if let Some(r) = wa.strip_prefix('@') {
        wa = r;
        if wa.is_empty() || wa.starts_with(':') {
            return unacceptable_address(d);
        }
        if let Some((v4, rest)) = ipv4_prefix(wa) {
            if ft == 6 {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.i_v4_prohibited",
                    "IPv4 addresses are prohibited: -i {spec}",
                    spec = spec
                ));
                return false;
            }
            let addr = (!v4.is_unspecified()).then_some(IpAddr::V4(v4));
            addrs = vec![(addr, 4)];
            wa = rest;
        } else if let Some(inner) = wa.strip_prefix('[') {
            if ft == 4 {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.i_v6_prohibited",
                    "IPv6 addresses are prohibited: -i {spec}",
                    spec = spec
                ));
                return false;
            }
            let Some(close) = inner.rfind(']') else {
                return unacceptable_address(d);
            };
            let Ok(v6) = inner[..close].parse::<Ipv6Addr>() else {
                return unacceptable_address(d);
            };
            if v6.is_unspecified() {
                return unacceptable_address(d);
            }
            addrs = match v6.to_ipv4_mapped() {
                Some(v4) => {
                    if ft == 6 {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.i_v4_prohibited",
                            "IPv4 addresses are prohibited: -i {spec}",
                            spec = spec
                        ));
                        return false;
                    }
                    vec![(Some(IpAddr::V4(v4)), 4)]
                }
                None => vec![(Some(IpAddr::V6(v6)), 6)],
            };
            wa = &inner[close + 1..];
        } else {
            let end = wa.find(':').unwrap_or(wa.len());
            let host = &wa[..end];
            let found: Vec<(Option<IpAddr>, u8)> = c
                .host_addrs(host)
                .into_iter()
                .filter(|a| match ft {
                    4 => a.is_ipv4(),
                    6 => a.is_ipv6(),
                    _ => true,
                })
                .map(|a| {
                    let fam = if a.is_ipv4() { 4 } else { 6 };
                    (Some(a), fam)
                })
                .collect();
            if found.is_empty() {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.i_host",
                    "unknown host name ({host}) in: -i {spec}",
                    host = host,
                    spec = spec
                ));
                return false;
            }
            addrs = found;
            wa = &wa[end..];
        }
    }
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    if !wa.is_empty() {
        let list = match wa.strip_prefix(':') {
            Some(l) if !l.is_empty() => l,
            _ => return unacceptable_port(d),
        };
        let mut items: Vec<&str> = list.split(',').collect();
        if items.len() > 1 && items.last() == Some(&"") {
            items.pop();
        }
        for item in items {
            let (sp, ep) = if item.starts_with(|ch: char| ch.is_ascii_digit()) {
                let (lo, n) = leading_number(item);
                let lo = lo.min(u64::from(u32::MAX)) as u32;
                let rest = &item[n..];
                if rest.is_empty() {
                    (lo, lo)
                } else if let Some(r) = rest.strip_prefix('-') {
                    if r.starts_with(|ch: char| ch.is_ascii_digit()) {
                        let (hi, k) = leading_number(r);
                        if k != r.len() {
                            return unacceptable_port(d);
                        }
                        (lo, hi.min(u64::from(u32::MAX)) as u32)
                    } else if r.is_empty() {
                        (lo, 0)
                    } else {
                        match lookup_service(d, c, proto.as_deref(), r, &spec) {
                            Some(hi) => (lo, hi),
                            None => return false,
                        }
                    }
                } else {
                    return unacceptable_port(d);
                }
            } else {
                if item.is_empty() {
                    d.say(tr!(
                        d.ctx,
                        "command.lsof.error.i_service_name",
                        "invalid service name: -i {spec}",
                        spec = spec
                    ));
                    return false;
                }
                match lookup_service(d, c, proto.as_deref(), item, &spec) {
                    Some(pt) => (pt, pt),
                    None => return false,
                }
            };
            if ep < sp {
                return unacceptable_port(d);
            }
            ranges.push((sp, ep));
        }
    }
    if proto.is_none() && addrs.iter().all(|(a, _)| a.is_none()) && ranges.is_empty() {
        d.say(tr!(
            d.ctx,
            "command.lsof.error.i_incomplete",
            "incomplete Internet address specification: -i {spec}",
            spec = spec
        ));
        return false;
    }
    let ports: Vec<Option<(u32, u32)>> = if ranges.is_empty() {
        vec![None]
    } else {
        ranges.into_iter().map(Some).collect()
    };
    for range in ports {
        for (addr, af) in &addrs {
            o.nwads.push(Nwad {
                arg: na.to_string(),
                af: *af,
                proto: proto.clone(),
                addr: *addr,
                ports: range,
            });
        }
    }
    true
}

fn is_abs_path(s: &str) -> bool {
    let b = s.as_bytes();
    s.starts_with('/')
        || s.starts_with('\\')
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'\\' | b'/'))
}

/// enter_efsys(): -e|+e path of a file system whose files are not
/// queried.
fn enter_efsys(o: &mut Opts, d: &mut Diag, c: &dyn Collector, e: Option<&str>) -> bool {
    let path = match e {
        Some(s) if is_abs_path(s) => s,
        _ => {
            if !o.fwarn {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.e_path",
                    "-e not followed by a file system path: \"{path}\"",
                    path = e.unwrap_or("(null)")
                ));
            }
            return false;
        }
    };
    match c.path_info(path, true) {
        Ok(info) if info.is_mount => {
            if !o.exempt.contains(&info.key) {
                o.exempt.push(info.key);
            }
            true
        }
        _ => {
            d.say(tr!(
                d.ctx,
                "command.lsof.error.e_not_mounted",
                "\"-e {path}\" is not a mounted file system.",
                path = path
            ));
            false
        }
    }
}

/// Join a directory spelling and an entry name.
fn join_entry(dir: &str, name: &str) -> String {
    if dir.ends_with('/') || dir.ends_with('\\') {
        format!("{dir}{name}")
    } else if dir.contains('/') && !dir.contains('\\') {
        format!("{dir}/{name}")
    } else {
        format!("{dir}\\{name}")
    }
}

/// enter_dir(): +d (the directory and its entries) and +D (the tree).
fn enter_dir(
    o: &mut Opts,
    d: &mut Diag,
    c: &dyn Collector,
    dir: Option<&str>,
    descend: bool,
) -> bool {
    let Some(dir) = dir.filter(|s| !s.is_empty() && !s.starts_with('+') && !s.starts_with('-'))
    else {
        if !o.fwarn {
            d.say(i18n::text(
                d.ctx,
                "command.lsof.error.d_path",
                "+d not followed by a directory path",
            ));
        }
        return false;
    };
    let root = match c.path_info(dir, true) {
        Ok(info) => info,
        Err(reason) => {
            if !o.fwarn {
                d.say(tr!(
                    d.ctx,
                    "command.lsof.error.stat_warning",
                    "WARNING: can't stat({path}): {reason}",
                    path = safe_str(dir),
                    reason = reason
                ));
            }
            return false;
        }
    };
    if !root.is_dir {
        if !o.fwarn {
            d.say(tr!(
                d.ctx,
                "command.lsof.error.not_dir",
                "WARNING: not a directory: {path}",
                path = safe_str(dir)
            ));
        }
        return false;
    }
    let root_dev = root.dev;
    o.names.push(NameSel {
        aname: dir.to_string(),
        key: root.key,
        fs: false,
        dev: root.dev,
        inode: root.inode,
    });
    let mut stack = vec![dir.to_string()];
    while let Some(dn) = stack.pop() {
        let entries = match c.read_dir(&dn) {
            Ok(e) => e,
            Err(reason) => {
                if !o.fwarn && reason != ENOENT {
                    d.say(tr!(
                        d.ctx,
                        "command.lsof.error.opendir_warning",
                        "WARNING: can't opendir({path}): {reason}",
                        path = safe_str(&dn),
                        reason = reason
                    ));
                }
                continue;
            }
        };
        for name in entries {
            if name.is_empty() || name == "." || name == ".." {
                continue;
            }
            let fp = join_entry(&dn, &name);
            let mut info = match c.path_info(&fp, false) {
                Ok(i) => i,
                Err(reason) => {
                    if reason != ENOENT && !o.fwarn {
                        d.say(tr!(
                            d.ctx,
                            "command.lsof.error.lstat_warning",
                            "WARNING: can't lstat({path}): {reason}",
                            path = safe_str(&fp),
                            reason = reason
                        ));
                    }
                    continue;
                }
            };
            if !o.fxover_fs && info.dev.is_some() && root_dev.is_some() && info.dev != root_dev {
                continue;
            }
            if info.is_link {
                if !o.fxover_link {
                    continue;
                }
                info = match c.path_info(&fp, true) {
                    Ok(i) => i,
                    Err(reason) => {
                        if reason != ENOENT && !o.fwarn {
                            d.say(tr!(
                                d.ctx,
                                "command.lsof.error.stat_link_warning",
                                "WARNING: can't stat({path}) symbolc link: {reason}",
                                path = safe_str(&fp),
                                reason = reason
                            ));
                        }
                        continue;
                    }
                };
            }
            if info.is_dir && descend {
                stack.push(fp.clone());
            }
            o.names.push(NameSel {
                aname: fp,
                key: info.key,
                fs: false,
                dev: info.dev,
                inode: info.inode,
            });
        }
    }
    true
}

/// The -r marker line: an strftime(3) format in the local time zone.
fn marker_text(ctx: &Ctx, now: i64, fmt: &str) -> String {
    let tz = crate::date::effective_zone(false, ctx.env);
    let (off, name) = tz.at(now);
    let dt = crate::date::DateTime::from_epoch(now, off, name);
    crate::date::strftime(&dt, fmt)
}

// ---- usage ---------------------------------------------------------------------

/// usage(): everything goes to stderr; status 1 on error.
fn usage(ctx: &Ctx, io: &mut Io, o: &Opts, err: bool) -> CmdResult {
    let mut out = String::new();
    if o.fhelp || err {
        out.push_str(&i18n::text(ctx, "command.lsof.usage", USAGE));
    }
    if err && !o.fhelp {
        out.push_str(&i18n::text(ctx, "command.lsof.usage_hint", USAGE_HINT));
        if !o.fh {
            io.stderr.write_all(out.as_bytes())?;
            return Ok(1);
        }
    }
    if o.fhelp {
        out.push_str(&i18n::text(ctx, "command.lsof.help", HELP));
    }
    if o.fh {
        out.push_str(&i18n::text(ctx, "command.lsof.field_help", FIELD_HELP));
    }
    if o.version {
        out.push_str(&i18n::text(ctx, "command.lsof.version", VERSION_TEXT));
    }
    io.stderr.write_all(out.as_bytes())?;
    Ok(u32::from(err))
}

// ---- selection --------------------------------------------------------------------

/// The search-target flags of main.c's exit-status tail.
struct Found {
    pids: Vec<bool>,
    pgids: Vec<bool>,
    uids: Vec<bool>,
    cmds: Vec<bool>,
    rx: Vec<bool>,
    names: Vec<bool>,
    nwads: Vec<bool>,
    tcp: Vec<bool>,
    net: bool,
    nfs: bool,
}

impl Found {
    fn new(o: &Opts) -> Self {
        Found {
            pids: vec![false; o.pids.len()],
            pgids: vec![false; o.pgids.len()],
            uids: vec![false; o.uids.len()],
            cmds: vec![false; o.cmds.len()],
            rx: vec![false; o.cmd_rx.len()],
            names: vec![false; o.names.len()],
            nwads: vec![false; o.nwads.len()],
            tcp: vec![false; o.tcp_in.len()],
            net: false,
            nfs: false,
        }
    }
}

// Local endpoint names are not unique. Only attach a descriptor when
// there is one reciprocal match in this snapshot, in both directions.
fn peer_key(pid: u32, f: &LFile) -> Option<(u32, u32, bool, String)> {
    Some((
        pid,
        f.peer_pid?,
        f.unix,
        if f.unix {
            String::new()
        } else {
            path_key(&f.name)
        },
    ))
}

fn link_local(procs: &mut [LProc]) {
    let mut index = HashMap::new();
    for p in procs.iter() {
        for f in &p.files {
            if let Some(key) = peer_key(p.pid, f) {
                index
                    .entry(key)
                    .and_modify(|v| *v = None)
                    .or_insert(Some((f.fd, f.access)));
            }
        }
    }
    for p in procs {
        for f in &mut p.files {
            if let Some(key) = peer_key(p.pid, f) {
                if key.0 != key.1 && index[&key].is_some() {
                    f.peer_fd = index.get(&(key.1, key.0, key.2, key.3)).copied().flatten();
                }
            }
        }
    }
}

fn tcp_state_allowed(o: &Opts, i: &Inet) -> bool {
    match (i.tcp, i.state) {
        (true, Some(st)) => {
            !o.tcp_ex.contains(&st) && (o.tcp_in.is_empty() || o.tcp_in.contains(&st))
        }
        _ => true,
    }
}

fn expand_peers<'a>(listed: &mut Vec<(&'a LProc, Vec<&'a LFile>)>, procs: &'a [LProc], o: &Opts) {
    let mut local = std::collections::HashSet::new();
    let mut remote = std::collections::HashSet::new();
    for (_, files) in listed.iter() {
        for f in files {
            if let (Some(pid), Some((fd, _))) = (f.peer_pid, f.peer_fd) {
                local.insert((pid, fd));
            }
            if let Some(i) = &f.inet {
                if let Some((a, p)) = i.remote {
                    remote.insert((i.tcp, a, p, i.laddr, i.lport));
                }
            }
        }
    }
    let mut selected: HashMap<_, _> = listed.drain(..).map(|(p, files)| (p.pid, files)).collect();
    for p in procs {
        if excluded(p, o) {
            continue;
        }
        let mut files = selected.remove(&p.pid).unwrap_or_default();
        for f in &p.files {
            let peer = local.contains(&(p.pid, f.fd))
                || f.inet.as_ref().is_some_and(|i| {
                    i.remote.is_some_and(|(a, port)| {
                        remote.contains(&(i.tcp, i.laddr, i.lport, a, port))
                    })
                });
            if peer
                && fd_status(o, &f.fd) != 1
                && f.inet.as_ref().is_none_or(|i| tcp_state_allowed(o, i))
                && !files.iter().any(|&v| std::ptr::eq(v, f))
            {
                files.push(f);
            }
        }
        if !files.is_empty() {
            files.sort_by_key(|f| f.fd.rank());
            listed.push((p, files));
        }
    }
}

fn excluded(p: &LProc, o: &Opts) -> bool {
    o.uids.iter().any(|u| u.excl && u.uid == p.uid)
        || o.pgids.iter().any(|g| g.excl && g.id == p.pgid)
        || o.pids.iter().any(|g| g.excl && g.id == p.pid)
        || o.cmds
            .iter()
            .any(|c| c.excl && p.cmd.starts_with(c.name.as_str()))
}

/// is_proc_excl() + is_cmd_excl(): None when the process is excluded,
/// else (primary-selected, process selection flags).
fn select_proc(p: &LProc, o: &Opts, found: &mut Found) -> Option<(bool, u32)> {
    if excluded(p, o) {
        return None;
    }
    let (mut pri, mut sf) = (false, 0u32);
    if o.all_proc {
        pri = true;
        sf = SELALL;
    } else {
        let sel = o.selflags;
        let mut done = false;
        if sel & SELPGID != 0 {
            match o.pgids.iter().position(|g| !g.excl && g.id == p.pgid) {
                Some(k) => {
                    found.pgids[k] = true;
                    pri = true;
                    sf = SELPGID;
                    done = sel == SELPGID;
                }
                None if sel == SELPGID => return None,
                None => {}
            }
        }
        if !done && sel & SELPID != 0 {
            match o.pids.iter().position(|g| !g.excl && g.id == p.pid) {
                Some(k) => {
                    found.pids[k] = true;
                    pri = true;
                    sf |= SELPID;
                    done = sel == SELPID;
                }
                None if sel == SELPID => return None,
                None => {}
            }
        }
        if !done && sel & SELUID != 0 {
            match o.uids.iter().position(|u| !u.excl && u.uid == p.uid) {
                Some(k) => {
                    found.uids[k] = true;
                    pri = true;
                    sf |= SELUID;
                    done = sel == SELUID;
                }
                None if sel == SELUID => return None,
                None => {}
            }
        }
        if !done {
            let pbits = sel & (SELPGID | SELPID | SELUID);
            if sf == 0 {
                if o.and && pbits != 0 {
                    return None;
                }
            } else if o.and && pbits != sf {
                return None;
            }
        }
    }
    let cmd = p.cmd.as_str();
    if o.selflags & SELCMD != 0 {
        // Cmdl is a prepended list: the last -c given is tried first.
        if let Some(k) = o
            .cmds
            .iter()
            .rposition(|c| !c.excl && cmd.starts_with(c.name.as_str()))
        {
            found.cmds[k] = true;
            pri = true;
            sf |= SELCMD;
        } else if let Some(k) = o
            .cmd_rx
            .iter()
            .position(|r| r.rx.is_match_with(&mut r.rx.new_cache(), cmd.as_bytes()))
        {
            found.rx[k] = true;
            pri = true;
            sf |= SELCMD;
        } else if o.selflags == SELCMD || o.and {
            return None;
        }
    }
    Some((pri, sf))
}

/// ck_fd_status(): 0 neither, 1 excluded, 2 included.
fn fd_status(o: &Opts, fd: &Fd) -> u8 {
    let Some(excl) = o.fd_excl else {
        return 0;
    };
    let hit = o.fds.iter().any(|s| match (s, fd) {
        (FdSpec::Range(lo, hi), Fd::Num(n)) => n >= lo && n <= hi,
        (FdSpec::Named(name), f) => f.name() == Some(*name),
        _ => false,
    });
    match (hit, excl) {
        (true, true) => 1,
        (true, false) => 2,
        _ => 0,
    }
}

/// is_nw_addr(): the first -i address that matches gets its found flag.
fn nw_addr(o: &Opts, i: &Inet, addr: &IpAddr, port: u16, found: &mut Found) -> bool {
    let af = if i.v6 { 6 } else { 4 };
    let proto = if i.tcp { "tcp" } else { "udp" };
    for (k, n) in o.nwads.iter().enumerate() {
        if n.proto.as_deref().is_some_and(|p| p != proto) {
            continue;
        }
        if n.af != 0 && n.af != af {
            continue;
        }
        if n.addr.is_some_and(|a| a != *addr) {
            continue;
        }
        let in_range = match n.ports {
            None => true,
            Some((lo, hi)) => u32::from(port) >= lo && u32::from(port) <= hi,
        };
        if in_range {
            found.nwads[k] = true;
            return true;
        }
    }
    false
}

/// Lookup tables over the name operands (struct sfile hash chains).
#[derive(Default)]
struct NameIndex {
    by_key: HashMap<String, Vec<usize>>,
    by_id: HashMap<(u32, u64), Vec<usize>>,
    fs: Vec<usize>,
}

impl NameIndex {
    fn new(names: &[NameSel]) -> Self {
        let mut idx = NameIndex::default();
        for (k, n) in names.iter().enumerate() {
            if n.fs {
                idx.fs.push(k);
                continue;
            }
            idx.by_key.entry(n.key.clone()).or_default().push(k);
            if let (Some(dev), Some(ino)) = (n.dev, n.inode) {
                idx.by_id.entry((dev, ino)).or_default().push(k);
            }
        }
        idx
    }
}

/// is_file_named(): a file matches by device and inode when both sides
/// know them, by path otherwise; a file system matches every file on it.
fn name_lookup(o: &Opts, idx: &NameIndex, f: &LFile) -> Option<usize> {
    if o.names.is_empty() || f.inet.is_some() || f.name.is_empty() {
        return None;
    }
    let mut cands: Vec<usize> = Vec::new();
    let file_id = f.dev.zip(f.inode);
    if let Some(v) = file_id.and_then(|id| idx.by_id.get(&id)) {
        cands.extend(v);
    }
    let key = path_key(&f.name);
    if let Some(v) = idx.by_key.get(&key) {
        cands.extend(v.iter().filter(|&&k| {
            let n = &o.names[k];
            file_id.is_none() || n.dev.zip(n.inode).is_none()
        }));
    }
    cands.extend(idx.fs.iter().filter(|&&k| {
        let n = &o.names[k];
        match (f.dev, n.dev) {
            (Some(a), Some(b)) => a == b,
            _ => key.starts_with(n.key.as_str()),
        }
    }));
    cands.into_iter().min()
}

/// The selection flags of one file (Lf->sf); None for SELEXCLF.
fn file_flags(
    o: &Opts,
    idx: &NameIndex,
    pri: bool,
    psf: u32,
    f: &LFile,
    found: &mut Found,
) -> Option<u32> {
    let mut sf = if pri { psf } else { 0 };
    if let Some(excl) = o.fd_excl {
        let st = fd_status(o, &f.fd);
        if (!excl && st == 2) || (excl && st != 1) {
            sf |= SELFD;
        }
    }
    if let Some(i) = &f.inet {
        if !tcp_state_allowed(o, i) {
            return None;
        }
        if let (true, Some(st)) = (i.tcp, i.state) {
            if let Some(k) = o.tcp_in.iter().position(|s| *s == st) {
                found.tcp[k] = true;
            }
        }
        if o.fnet && (o.fnet_ty == 0 || (o.fnet_ty == 6) == i.v6) {
            sf |= SELNET;
        }
        if !o.nwads.is_empty() {
            let hit = nw_addr(o, i, &i.laddr, i.lport, found)
                || i.remote
                    .as_ref()
                    .is_some_and(|(a, p)| nw_addr(o, i, a, *p, found));
            if hit {
                sf |= SELNA;
            }
        }
    }
    if f.unix && o.funix {
        sf |= SELUNX;
    }
    // WNNC_NET_MS_NFS, SUN_PC_NFS, FTP_NFS, BWNFS and HOB_NFS
    // from wnnc.h. UNC paths alone cannot distinguish SMB from NFS.
    if o.fnfs
        && matches!(
            f.remote_protocol,
            0x0042_0000 | 0x0007_0000 | 0x000c_0000 | 0x0010_0000 | 0x0032_0000
        )
    {
        sf |= SELNFS;
    }
    if let Some(k) = name_lookup(o, idx, f) {
        found.names[k] = true;
        sf |= SELNM;
    }
    if o.nlink > 0 && f.nlink.is_some_and(|n| n < o.nlink) {
        sf |= SELNLINK;
    }
    Some(sf)
}

/// is_file_sel().
fn file_selected(o: &Opts, sf: u32) -> bool {
    sf != 0 && (o.all_proc || !o.and || sf & o.selflags == o.selflags)
}

// ---- output -------------------------------------------------------------------

/// safepup() for one character of a name: control characters as \b \f
/// \n \r \t or ^X, other unprintables as \xNN per byte. Upstream also
/// doubles '\\', which never occurs in a Unix path; here it is the path
/// separator and prints as itself.
fn push_safe(ch: char, out: &mut String) {
    match ch {
        '\u{8}' => out.push_str("\\b"),
        '\u{c}' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c if (c as u32) < 0x20 => {
            out.push('^');
            out.push(char::from(c as u8 + 0x40));
        }
        c if c == '\u{7f}' || ('\u{80}'..='\u{9f}').contains(&c) => {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("\\x{b:02x}"));
            }
        }
        c => out.push(c),
    }
}

/// safestrprt(s, 0): names, -F values and diagnostics.
fn safe_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        push_safe(ch, &mut out);
    }
    out
}

/// The COMMAND column (safestrlen/safestrprtn with flag 2): byte-wise,
/// with ' ' unprintable. Each element prints as one unit.
fn cmd_units(s: &str) -> Vec<String> {
    s.bytes()
        .map(|b| match b {
            8 => "\\b".to_string(),
            12 => "\\f".to_string(),
            b'\n' => "\\n".to_string(),
            b'\r' => "\\r".to_string(),
            b'\t' => "\\t".to_string(),
            0..=0x1f => format!("^{}", char::from(b + 0x40)),
            0xff => "^?".to_string(),
            0x21..=0x7e => char::from(b).to_string(),
            _ => format!("\\x{b:02x}"),
        })
        .collect()
}

/// human_readable_size().
fn human(sz: u64) -> String {
    const SUFFIX: [&str; 6] = ["K", "M", "G", "T", "P", "E"];
    let base = 1024u64;
    if sz < base {
        return format!("{sz}B");
    }
    let (mut unit, mut upper, mut i) = (base, base * base, 0);
    while i < SUFFIX.len() - 1 {
        if sz < upper {
            break;
        }
        unit = upper;
        upper = upper.saturating_mul(base);
        i += 1;
    }
    let val = (sz / (unit / base)) as f64 / base as f64;
    format!("{val:.1}{}", SUFFIX[i])
}

fn offset_text(o: &Opts, off: u64) -> String {
    let t = format!("0t{off}");
    if o.off_dig > 0 && t.len() > o.off_dig + 2 {
        format!("{off:#x}")
    } else {
        t
    }
}

/// Host and port names for socket addresses.
type Endpoint = (bool, IpAddr, u16, IpAddr, u16);
struct Namer<'a> {
    commands: Option<HashMap<u32, String>>,
    rpc: HashMap<u16, String>,
    peers: HashMap<Endpoint, Vec<String>>,
    c: &'a dyn Collector,
    fhost: bool,
    fport: bool,
}

impl Namer<'_> {
    fn host(&self, a: &IpAddr) -> String {
        if a.is_unspecified() {
            return "*".to_string();
        }
        if self.fhost {
            if let Some(n) = self.c.host_name(a) {
                return n;
            }
        }
        match a {
            IpAddr::V6(v6) => format!("[{v6}]"),
            IpAddr::V4(v4) => v4.to_string(),
        }
    }

    fn port(&self, p: u16, tcp: bool) -> String {
        if p == 0 {
            return "*".to_string();
        }
        if self.fport {
            if let Some(n) = self.c.service_name(p, tcp).filter(|n| !n.is_empty()) {
                return n;
            }
        }
        p.to_string()
    }

    /// printinaddr(): local[->remote].
    fn local_name(&self, f: &LFile) -> String {
        let mut s = f.name.clone();
        if let (Some(commands), Some(pid)) = (&self.commands, f.peer_pid) {
            s.push_str(&format!(" ->{pid}"));
            if let Some(cmd) = commands.get(&pid) {
                s.push(',');
                s.push_str(cmd);
                if let Some((fd, access)) = f.peer_fd {
                    s.push_str(&format!(",{}{access}", fd.text()));
                }
            }
        }
        s
    }

    fn addresses(&self, i: &Inet) -> String {
        let mut s = format!("{}:{}", self.host(&i.laddr), self.port(i.lport, i.tcp));
        if i.tcp {
            if let Some(name) = self.rpc.get(&i.lport) {
                s.push_str(&format!("[{name}]"));
            }
        }
        if let Some((a, p)) = &i.remote {
            if i.state != Some("LISTEN") && !(a.is_unspecified() && *p == 0) {
                s.push_str(&format!("->{}:{}", self.host(a), self.port(*p, i.tcp)));
                if let Some(peers) = self.peers.get(&(i.tcp, *a, *p, i.laddr, i.lport)) {
                    for peer in peers {
                        s.push(' ');
                        s.push_str(peer);
                    }
                }
            }
        }
        safe_str(&s)
    }
}

/// printuid(): the login unless -l, else the uid.
fn user_text(o: &Opts, p: &LProc) -> String {
    if p.uid == UNKNOWN_UID {
        return "?".to_string();
    }
    match (&p.login, o.futol) {
        (Some(l), true) => l.clone(),
        _ => p.uid.to_string(),
    }
}

/// The NAME of a file as -F n prints it (no TCP state).
fn plain_name(n: &Namer, f: &LFile) -> String {
    match &f.inet {
        Some(i) => n.addresses(i),
        None => safe_str(&n.local_name(f)),
    }
}

struct Row {
    tid: String,
    task_cmd: String,
    cmd: Vec<String>,
    pid: String,
    ppid: String,
    pgid: String,
    user: String,
    fd: String,
    access: char,
    ftype: String,
    dev: String,
    szoff: String,
    nlink: String,
    node: String,
    name: String,
}

fn row_of(o: &Opts, n: &Namer, p: &LProc, f: &LFile) -> Row {
    let szoff = match (f.size, f.offset) {
        (Some(sz), _) if !o.foffset => {
            if o.fhuman {
                human(sz)
            } else {
                sz.to_string()
            }
        }
        (_, Some(off)) if !o.fsize => offset_text(o, off),
        _ => String::new(),
    };
    let node = match (&f.inet, f.inode) {
        (Some(i), _) => if i.tcp { "TCP" } else { "UDP" }.to_string(),
        (None, Some(ino)) => ino.to_string(),
        (None, None) => String::new(),
    };
    let mut name = plain_name(n, f);
    if let Some(Inet {
        tcp: true,
        state: Some(st),
        ..
    }) = &f.inet
    {
        if o.ftcp_state {
            name.push_str(&format!(" ({st})"));
        }
    }
    let dev = match (&f.dev_ch, f.dev) {
        (Some(ch), _) => ch.clone(),
        (None, Some(dev)) => format!("0x{dev:08x}"),
        (None, None) => String::new(),
    };
    Row {
        tid: String::new(),
        task_cmd: String::new(),
        cmd: cmd_units(&p.cmd),
        pid: p.pid.to_string(),
        ppid: p.ppid.to_string(),
        pgid: p.pgid.to_string(),
        user: user_text(o, p),
        fd: f.fd.text(),
        access: f.access,
        ftype: f.ftype.clone(),
        dev,
        szoff,
        nlink: f.nlink.map(|v| format!(" {v}")).unwrap_or_default(),
        node,
        name,
    }
}

/// print_file(): the column widths over every selected file, then the
/// header and the rows.
fn print_rows(o: &Opts, rows: &[Row], out: &mut String) {
    let szoff_title = if o.foffset {
        "OFFSET"
    } else if o.fsize {
        "SIZE"
    } else {
        "SIZE/OFF"
    };
    let cells = |s: &str| s.chars().count();
    let mut cw = 7;
    let (mut pw, mut ppw, mut pgw, mut uw, mut fw, mut tw) = (3, 4, 4, 4, 2, 4);
    let (mut dw, mut sw, mut nlw, mut nw) = (6, szoff_title.len(), 5, 4);
    for r in rows {
        let mut len: usize = r.cmd.iter().map(String::len).sum();
        if o.cmd_lim > 0 && len > o.cmd_lim {
            len = o.cmd_lim;
        }
        cw = cw.max(len);
        pw = pw.max(r.pid.len());
        ppw = ppw.max(r.ppid.len());
        pgw = pgw.max(r.pgid.len());
        uw = uw.max(cells(&r.user));
        fw = fw.max(r.fd.len() + 2);
        tw = tw.max(cells(&r.ftype));
        dw = dw.max(cells(&r.dev));
        sw = sw.max(r.szoff.len());
        nlw = nlw.max(r.nlink.len());
        nw = nw.max(cells(&r.node));
    }
    let tidw = rows.iter().map(|r| r.tid.len()).max().unwrap_or(0).max(3);
    let taskw = rows
        .iter()
        .map(|r| cells(&r.task_cmd))
        .max()
        .unwrap_or(0)
        .max(7);
    let fdw = fw - 2;
    if !o.no_headers {
        out.push_str(&format!("{:<cw$.cw$} {:>pw$}", "COMMAND", "PID"));
        if o.tasks {
            out.push_str(&format!(" {:>tidw$} {:<taskw$}", "TID", "TASKCMD"));
        }
        if o.fppid {
            out.push_str(&format!(" {:>ppw$}", "PPID"));
        }
        if o.fpgid {
            out.push_str(&format!(" {:>pgw$}", "PGID"));
        }
        out.push_str(&format!(
            " {:>uw$} {:>fdw$}   {:>tw$}",
            "USER", "FD", "TYPE"
        ));
        out.push_str(&format!(" {:>dw$} {:>sw$}", "DEVICE", szoff_title));
        if o.fnlink {
            out.push_str(&format!(" {:>nlw$}", "NLINK"));
        }
        out.push_str(&format!(" {:>nw$} NAME\n", "NODE"));
    }
    for r in rows {
        let mut used = 0;
        for u in &r.cmd {
            if used + u.len() > cw {
                break;
            }
            out.push_str(u);
            used += u.len();
        }
        out.push_str(&" ".repeat(cw - used));
        out.push_str(&format!(" {:>pw$}", r.pid));
        if o.tasks {
            out.push_str(&format!(" {:>tidw$} {:<taskw$}", r.tid, r.task_cmd));
        }
        if o.fppid {
            out.push_str(&format!(" {:>ppw$}", r.ppid));
        }
        if o.fpgid {
            out.push_str(&format!(" {:>pgw$}", r.pgid));
        }
        // FD, access mode, lock (none on Windows), TYPE
        out.push_str(&format!(
            " {:>uw$.uw$} {:>fdw$.fdw$}{}  {:>tw$.tw$}",
            r.user, r.fd, r.access, r.ftype
        ));
        out.push_str(&format!(" {:>dw$.dw$} {:>sw$.sw$}", r.dev, r.szoff));
        if o.fnlink {
            out.push_str(&format!(" {:>nlw$}", r.nlink));
        }
        out.push_str(&format!(" {:>nw$.nw$} {}\n", r.node, r.name));
    }
}

/// print_proc() in -F mode.
fn print_fields(
    task: Option<u32>,
    o: &Opts,
    n: &Namer,
    p: &LProc,
    files: &[&LFile],
    out: &mut String,
) {
    let t = o.terminator;
    out.push_str(&format!("p{}{t}", p.pid));
    if let Some(tid) = task {
        if o.has('K') {
            out.push_str(&format!("K{tid}{t}"));
        }
        if o.has('M') {
            out.push_str(&format!("M{}{t}", safe_str(&p.cmd)));
        }
    }
    if o.has('g') && o.fpgid {
        out.push_str(&format!("g{}{t}", p.pgid));
    }
    if o.has('R') && o.fppid {
        out.push_str(&format!("R{}{t}", p.ppid));
    }
    if o.has('c') {
        out.push_str(&format!("c{}{t}", safe_str(&p.cmd)));
    }
    if o.has('u') {
        out.push_str(&format!("u{}{t}", p.uid as i32));
    }
    if o.has('L') && p.uid != UNKNOWN_UID {
        if let Some(l) = &p.login {
            out.push_str(&format!("L{l}{t}"));
        }
    }
    if t == '\0' {
        out.push('\n');
    }
    for f in files {
        let mut lc = 0;
        let mut field = |id: char, v: &dyn Display, out: &mut String| {
            out.push_str(&format!("{id}{v}{t}"));
            lc += 1;
        };
        if o.has('f') {
            field('f', &f.fd.text(), out);
        }
        if o.has('a') {
            field('a', &f.access, out);
        }
        if o.has('l') {
            field('l', &' ', out);
        }
        if o.has('t') && !f.ftype.is_empty() {
            field('t', &f.ftype, out);
        }
        if o.has('d') {
            if let Some(ch) = f
                .dev_ch
                .as_deref()
                .map(str::trim_start)
                .filter(|s| !s.is_empty())
            {
                field('d', &ch, out);
            }
        }
        if o.has('D') {
            if let Some(dev) = f.dev {
                field('D', &format!("0x{dev:x}"), out);
            }
        }
        if o.has('G') {
            if let Some((access, attrs)) = f.flags {
                field('G', &format!("0x{access:x};0x{attrs:x}"), out);
            }
        }
        if o.has('s') {
            if let Some(sz) = f.size {
                field('s', &sz, out);
            }
        }
        if o.has('o') {
            if let Some(off) = f.offset {
                field('o', &offset_text(o, off), out);
            }
        }
        if o.has('i') && f.inet.is_none() {
            if let Some(ino) = f.inode {
                field('i', &ino, out);
            }
        }
        if o.has('k') {
            if let Some(nl) = f.nlink {
                field('k', &nl, out);
            }
        }
        if o.has('P') {
            if let Some(i) = &f.inet {
                field('P', &if i.tcp { "TCP" } else { "UDP" }, out);
            }
        }
        if o.has('n') {
            field('n', &plain_name(n, f), out);
        }
        if let Some(i) = &f.inet {
            if o.has('T') {
                if let (true, true, Some(st)) = (i.tcp, o.ftcp_state, i.state) {
                    out.push_str(&format!("TST={st}{t}"));
                }
                lc += 1;
            }
        }
        if t == '\0' && lc > 0 {
            out.push('\n');
        }
    }
}

/// json_puts_escaped().
fn json_escape(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}

/// One JSON object under construction (json_print_* with *sep).
struct Json<'a> {
    out: &'a mut String,
    sep: bool,
}

impl Json<'_> {
    fn key(&mut self, k: &str) {
        if self.sep {
            self.out.push(',');
        }
        self.out.push('"');
        json_escape(k, self.out);
        self.out.push_str("\":");
        self.sep = true;
    }

    fn string(&mut self, k: &str, v: &str) {
        self.key(k);
        self.out.push('"');
        json_escape(v, self.out);
        self.out.push('"');
    }

    fn number(&mut self, k: &str, v: impl Display) {
        self.key(k);
        self.out.push_str(&v.to_string());
    }
}

fn json_proc(o: &Opts, p: &LProc, j: &mut Json) {
    j.number("pid", p.pid);
    if o.has('g') && o.fpgid {
        j.number("pgid", p.pgid);
    }
    if o.has('R') && o.fppid {
        j.number("ppid", p.ppid);
    }
    if o.has('c') {
        j.string("command", &p.cmd);
    }
    if o.has('u') {
        j.number("uid", p.uid as i32);
    }
    if o.has('L') && p.uid != UNKNOWN_UID {
        if let Some(l) = &p.login {
            j.string("login", l);
        }
    }
}

fn json_file(o: &Opts, n: &Namer, f: &LFile, j: &mut Json) {
    if o.has('f') {
        j.string("fd", &f.fd.text());
    }
    if o.has('a') && f.access != ' ' {
        j.string("access", &f.access.to_string());
    }
    if o.has('t') && !f.ftype.is_empty() {
        j.string("type", &f.ftype);
    }
    if o.has('d') {
        if let Some(ch) = f
            .dev_ch
            .as_deref()
            .map(str::trim_start)
            .filter(|s| !s.is_empty())
        {
            j.string("device", ch);
        }
    }
    if o.has('D') {
        if let Some(dev) = f.dev {
            j.string("device_number", &format!("0x{dev:x}"));
        }
    }
    if o.has('G') {
        if let Some((access, attrs)) = f.flags {
            j.string("file_flags", &format!("0x{access:x};0x{attrs:x}"));
        }
    }
    if o.has('s') {
        if let Some(sz) = f.size {
            j.string("size", &sz.to_string());
        }
    }
    if o.has('o') {
        if let Some(off) = f.offset {
            j.string("offset", &off.to_string());
        }
    }
    if o.has('i') && f.inet.is_none() {
        if let Some(ino) = f.inode {
            j.string("inode", &ino.to_string());
        }
    }
    if o.has('k') {
        if let Some(nl) = f.nlink {
            j.number("nlink", nl);
        }
    }
    if o.has('P') {
        if let Some(i) = &f.inet {
            j.string("protocol", if i.tcp { "TCP" } else { "UDP" });
        }
    }
    if o.has('n') {
        let name = match &f.inet {
            Some(i) => n.addresses(i),
            None => n.local_name(f),
        };
        if !name.is_empty() {
            j.string("name", &name);
        }
    }
    if let Some(i) = &f.inet {
        if o.has('T') {
            j.key("tcp_info");
            j.out.push('{');
            {
                let mut t = Json {
                    out: &mut *j.out,
                    sep: false,
                };
                if let (true, true, Some(st)) = (i.tcp, o.ftcp_state, i.state) {
                    t.string("state", st);
                }
            }
            j.out.push('}');
        }
    }
}

/// One pass over the selected processes in the chosen output mode.
fn print_listing(o: &Opts, n: &Namer, listed: &[(&LProc, Vec<&LFile>)], out: &mut String) {
    if o.fterse {
        for (p, _) in listed {
            out.push_str(&format!("{}\n", p.pid));
        }
        return;
    }
    if o.json {
        out.push_str(&format!("{{\"lsof_version\":\"{VERSION}\",\"processes\":["));
        for (k, (p, files)) in listed.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            out.push('{');
            let mut j = Json {
                out: &mut *out,
                sep: false,
            };
            json_proc(o, p, &mut j);
            if j.sep {
                j.out.push(',');
            }
            out.push_str("\"files\":[");
            for (m, f) in files.iter().enumerate() {
                if m > 0 {
                    out.push(',');
                }
                out.push('{');
                let mut fj = Json {
                    out: &mut *out,
                    sep: false,
                };
                json_file(o, n, f, &mut fj);
                out.push('}');
            }
            out.push_str("]}");
        }
        out.push_str("]}\n");
        return;
    }
    if o.jsonl {
        for (p, files) in listed {
            for f in files {
                out.push('{');
                let mut j = Json {
                    out: &mut *out,
                    sep: false,
                };
                json_proc(o, p, &mut j);
                json_file(o, n, f, &mut j);
                out.push_str("}\n");
            }
        }
        return;
    }
    if o.ffield {
        for (p, files) in listed {
            print_fields(None, o, n, p, files, out);
            if o.tasks {
                for &tid in &p.tasks {
                    print_fields(Some(tid), o, n, p, files, out);
                }
            }
        }
        return;
    }
    let mut rows = Vec::new();
    for (p, files) in listed {
        rows.extend(files.iter().map(|f| row_of(o, n, p, f)));
        // Windows threads share the process handle table.
        if o.tasks {
            for tid in &p.tasks {
                for f in files {
                    let mut row = row_of(o, n, p, f);
                    row.tid = tid.to_string();
                    row.task_cmd = safe_str(&p.cmd);
                    rows.push(row);
                }
            }
        }
    }
    if !rows.is_empty() {
        print_rows(o, &rows, out);
    }
}

// ---- driver ---------------------------------------------------------------------

pub fn lsof_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    #[cfg(windows)]
    {
        let live = win::Live::new(ctx);
        lsof_run(args, io, ctx, &live)
    }
    #[cfg(not(windows))]
    {
        lsof_run(args, io, ctx, &NoSystem)
    }
}

/// Non-Windows builds keep the workspace compiling with an empty system.
#[cfg(not(windows))]
struct NoSystem;

#[cfg(not(windows))]
impl Collector for NoSystem {
    fn gather(&self, _g: &Gather, _want: &dyn Fn(&LProc) -> bool) -> Vec<LProc> {
        Vec::new()
    }
    fn host_name(&self, _ip: &IpAddr) -> Option<String> {
        None
    }
    fn service_name(&self, _port: u16, _tcp: bool) -> Option<String> {
        None
    }
    fn service_port(&self, _name: &str, _proto: &str) -> Option<u16> {
        None
    }
    fn host_addrs(&self, _name: &str) -> Vec<IpAddr> {
        Vec::new()
    }
    fn user_id(&self, _login: &str) -> Option<u32> {
        None
    }
    fn path_info(&self, _path: &str, _follow: bool) -> Result<PathInfo, String> {
        Err(ENOENT.to_string())
    }
    fn read_dir(&self, _path: &str) -> Result<Vec<String>, String> {
        Err(ENOENT.to_string())
    }
    fn sleep(&self, secs: u64) {
        std::thread::sleep(std::time::Duration::from_secs(secs));
    }
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

/// The verbose search-failure report and exit status (main.c tail).
fn search_failures(ctx: &Ctx, o: &Opts, found: &Found, verbose: &mut String) -> bool {
    let mut failed = false;
    let mut report = |msg: Option<String>| {
        failed = true;
        if let Some(m) = msg {
            verbose.push_str(&format!("lsof: {m}\n"));
        }
    };
    // Every -c entry the selection never matched counts, exclusions
    // included: upstream marks only matched inclusions as found.
    for (k, cmd) in o.cmds.iter().enumerate().rev() {
        if !found.cmds[k] {
            report(o.fverbose.then(|| {
                tr!(
                    ctx,
                    "command.lsof.verbose.command",
                    "command not located: {name}",
                    name = safe_str(&cmd.name)
                )
            }));
        }
    }
    for (k, rx) in o.cmd_rx.iter().enumerate() {
        if !found.rx[k] {
            report(o.fverbose.then(|| {
                tr!(
                    ctx,
                    "command.lsof.verbose.regex",
                    "no command found for regex: {regex}",
                    regex = safe_str(&rx.exp)
                )
            }));
        }
    }
    for (k, n) in o.names.iter().enumerate().rev() {
        if !found.names[k] {
            report(o.fverbose.then(|| {
                if n.fs {
                    tr!(
                        ctx,
                        "command.lsof.verbose.file_system",
                        "no file system use located: {name}",
                        name = safe_str(&n.aname)
                    )
                } else {
                    tr!(
                        ctx,
                        "command.lsof.verbose.file",
                        "no file use located: {name}",
                        name = safe_str(&n.aname)
                    )
                }
            }));
        }
    }
    // Derivations of one -i argument count as found together.
    let mut seen: Vec<&str> = Vec::new();
    for nw in o.nwads.iter().rev() {
        if seen.contains(&nw.arg.as_str()) {
            continue;
        }
        seen.push(&nw.arg);
        let any = o
            .nwads
            .iter()
            .zip(&found.nwads)
            .any(|(other, &f)| f && other.arg == nw.arg);
        if !any {
            report(o.fverbose.then(|| {
                tr!(
                    ctx,
                    "command.lsof.verbose.inet_address",
                    "Internet address not located: {spec}",
                    spec = safe_str(&nw.arg)
                )
            }));
        }
    }
    if o.fnet && !found.net {
        report(o.fverbose.then(|| {
            i18n::text(
                ctx,
                "command.lsof.verbose.inet",
                "no Internet files located",
            )
        }));
    }
    for (k, st) in o.tcp_in.iter().enumerate() {
        if !found.tcp[k] {
            report(o.fverbose.then(|| {
                tr!(
                    ctx,
                    "command.lsof.verbose.tcp_state",
                    "TCP state not located: {state}",
                    state = st
                )
            }));
        }
    }
    if o.fnfs && !found.nfs {
        report(
            o.fverbose
                .then(|| i18n::text(ctx, "command.lsof.verbose.nfs", "no NFS files located")),
        );
    }
    for (k, s) in o.pids.iter().enumerate() {
        if !s.excl && !found.pids[k] {
            report(o.fverbose.then(|| {
                tr!(
                    ctx,
                    "command.lsof.verbose.pid",
                    "process ID not located: {pid}",
                    pid = s.id as i32
                )
            }));
        }
    }
    for (k, s) in o.pgids.iter().enumerate() {
        if !s.excl && !found.pgids[k] {
            report(o.fverbose.then(|| {
                tr!(
                    ctx,
                    "command.lsof.verbose.pgid",
                    "process group ID not located: {pgid}",
                    pgid = s.id as i32
                )
            }));
        }
    }
    for (k, u) in o.uids.iter().enumerate() {
        if !u.excl && !found.uids[k] {
            report(o.fverbose.then(|| match &u.login {
                Some(l) => tr!(
                    ctx,
                    "command.lsof.verbose.login",
                    "login name (UID {uid}) not located: {name}",
                    uid = u.uid,
                    name = safe_str(l)
                ),
                None => tr!(
                    ctx,
                    "command.lsof.verbose.uid",
                    "user ID not located: {uid}",
                    uid = u.uid
                ),
            }));
        }
    }
    failed
}

/// lsof over an injected system.
pub fn lsof_run(args: &[OsString], io: &mut Io, ctx: &Ctx, c: &dyn Collector) -> CmdResult {
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut d = Diag {
        ctx,
        lines: Vec::new(),
        fatal: false,
    };
    let parsed = parse(&argv, &mut d, c);
    for l in &d.lines {
        writeln!(io.stderr, "{l}")?;
    }
    let (mut o, names) = match parsed {
        Parsed::Fatal => return Ok(1),
        Parsed::Usage(o, err) => return usage(ctx, io, &o, err),
        Parsed::Run(o, names) => (*o, names),
    };

    // selection flags (main.c)
    let mut sel = o.selflags;
    if o.cmds.iter().any(|c| !c.excl) || !o.cmd_rx.is_empty() {
        sel |= SELCMD;
    }
    if !o.fds.is_empty() {
        sel |= SELFD;
    }
    if o.fnet {
        sel |= SELNET;
    }
    if o.fnfs {
        sel |= SELNFS;
    }
    if o.funix {
        sel |= SELUNX;
    }
    if o.pgids.iter().any(|g| !g.excl) {
        sel |= SELPGID;
    }
    if o.pids.iter().any(|g| !g.excl) {
        sel |= SELPID;
    }
    if o.uids.iter().any(|u| !u.excl) {
        sel |= SELUID;
    }
    if !o.nwads.is_empty() {
        sel |= SELNA;
    }
    if !names.is_empty() || !o.names.is_empty() {
        sel |= SELNM;
    }
    let mut selinet = false;
    if sel == 0 {
        if o.and {
            writeln!(
                io.stderr,
                "lsof: {}",
                i18n::text(
                    ctx,
                    "command.lsof.error.and_without_selection",
                    "no select options to AND via -a"
                )
            )?;
            return usage(ctx, io, &o, true);
        }
        sel = SELALL;
        o.all_proc = true;
    } else if names.is_empty() && sel & (SELNA | SELNET) != 0 && sel & !(SELNA | SELNET) == 0 {
        selinet = true;
    }
    o.selflags = sel;

    // ck_file_arg(): name operands
    for name in &names {
        let msg = match c.path_info(name, true) {
            Ok(info) if o.ffilesys != 2 || info.is_mount => {
                o.names.push(NameSel {
                    aname: name.clone(),
                    key: info.key,
                    fs: o.ffilesys != 1 && info.is_mount,
                    dev: info.dev,
                    inode: info.inode,
                });
                continue;
            }
            Ok(_) => tr!(
                ctx,
                "command.lsof.error.not_fs",
                "not a file system: {name}",
                name = safe_str(name)
            ),
            Err(_) if o.ffilesys == 2 => tr!(
                ctx,
                "command.lsof.error.not_fs",
                "not a file system: {name}",
                name = safe_str(name)
            ),
            Err(reason) => tr!(
                ctx,
                "command.lsof.error.status",
                "status error on {name}: {reason}",
                name = safe_str(name),
                reason = reason
            ),
        };
        if o.fsearch_err {
            writeln!(io.stderr, "lsof: {msg}")?;
        }
        o.err_stat = true;
    }

    let gather = Gather {
        sockets_only: selinet,
        endpoints: o.endpoints,
        query_protocol: o.fnfs && !o.avoid_stat,
        name_timeout_ms: o.name_timeout_ms,
        stat_timeout_ms: o.stat_timeout_ms,
        avoid_stat: o.avoid_stat,
        direct_stat: o.direct_stat && !o.avoid_stat,
        exempt: o.exempt.clone(),
    };
    let mut namer = Namer {
        rpc: HashMap::new(),
        commands: None,
        peers: HashMap::new(),
        c,
        fhost: o.fhost,
        fport: o.fport,
    };
    let idx = NameIndex::new(&o.names);
    let mut found = Found::new(&o);
    let mut listed_once = false;
    let mut iterations = 0u64;
    let mut out = String::new();
    loop {
        let mut procs = c.gather(&gather, &|p| {
            o.endpoints || select_proc(p, &o, &mut Found::new(&o)).is_some()
        });
        if o.rpc {
            namer.rpc = c.rpc_names();
        }
        procs.sort_by_key(|p| p.pid);
        if o.endpoints {
            link_local(&mut procs);
            namer.commands = Some(procs.iter().map(|p| (p.pid, p.cmd.clone())).collect());
        }
        if o.endpoints && !o.skip_net {
            namer.peers.clear();
            for p in &procs {
                for f in &p.files {
                    let Some(i) = &f.inet else { continue };
                    let Some((addr, port)) = i.remote else {
                        continue;
                    };
                    namer
                        .peers
                        .entry((i.tcp, i.laddr, i.lport, addr, port))
                        .or_default()
                        .push(format!("{},{},{}{}", p.pid, p.cmd, f.fd.text(), f.access));
                }
            }
        }
        let mut listed: Vec<(&LProc, Vec<&LFile>)> = Vec::new();
        for p in &procs {
            let Some((pri, psf)) = select_proc(p, &o, &mut found) else {
                continue;
            };
            let mut ordered: Vec<&LFile> = p.files.iter().collect();
            ordered.sort_by_key(|f| f.fd.rank());
            let mut files = Vec::new();
            for f in ordered {
                if o.skip_net && f.inet.is_some() {
                    continue;
                }
                let Some(sf) = file_flags(&o, &idx, pri, psf, f, &mut found) else {
                    continue;
                };
                if o.fnet && sf & SELNET != 0 {
                    found.net = true;
                }
                if o.fnfs && sf & SELNFS != 0 {
                    found.nfs = true;
                }
                if file_selected(&o, sf) {
                    files.push(f);
                }
            }
            if !files.is_empty() {
                listed.push((p, files));
            }
        }
        if o.expand {
            expand_peers(&mut listed, &procs, &o);
        }
        if o.fhost {
            // warm every printed address's reverse-DNS answer at once;
            // the lookups overlap inside the collector.
            let mut ips = Vec::new();
            for (_, files) in &listed {
                for f in files {
                    if let Some(i) = &f.inet {
                        if !i.laddr.is_unspecified() {
                            ips.push(i.laddr);
                        }
                        if let Some((a, _)) = &i.remote {
                            if !a.is_unspecified() {
                                ips.push(*a);
                            }
                        }
                    }
                }
            }
            ips.sort();
            ips.dedup();
            if !ips.is_empty() {
                namer.c.prefetch_hosts(&ips);
            }
        }
        print_listing(&o, &namer, &listed, &mut out);
        if o.jsonl && o.rpt > 0 {
            out.push('\n');
        }
        iterations += 1;
        if o.rpt == 0 {
            break;
        }
        if o.rpt_plus {
            if listed.is_empty() {
                break;
            }
            listed_once = true;
        }
        if !(o.json || o.jsonl) {
            let marker = o.rpt_fmt.as_deref().map(|f| marker_text(ctx, c.now(), f));
            if o.ffield {
                out.push('m');
                out.push_str(marker.as_deref().unwrap_or(""));
                out.push(o.terminator);
                if o.terminator != '\n' {
                    out.push('\n');
                }
            } else {
                out.push_str(marker.as_deref().unwrap_or("======="));
                out.push('\n');
            }
        }
        if o.rpt_max > 0 && iterations >= o.rpt_max {
            break;
        }
        io.stdout.write_all(out.as_bytes())?;
        io.stdout.flush()?;
        out.clear();
        c.sleep(o.rpt);
    }
    let mut verbose = String::new();
    let failed = search_failures(ctx, &o, &found, &mut verbose);
    out.push_str(&verbose);
    io.stdout.write_all(out.as_bytes())?;
    let mut rv = u32::from(failed && o.fsearch_err);
    if rv == 0 && o.rpt_plus && o.rpt > 0 && !listed_once {
        rv = 1;
    }
    if rv == 0 && o.err_stat {
        rv = 1;
    }
    Ok(rv)
}
