use super::*;
use std::cell::{Cell, RefCell};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use winux_core::test_support::{os, MemIo, ScratchCtx};

/// 2026-11-30T12:00:00Z.
const NOW: i64 = 1_796_040_000;
const SERIAL: u32 = 0x1234_abcd;
const SOCK_ADDR: &str = "0xffffa00000001000";
const PIPE_ADDR: &str = "0xffff8000aaaa0000";

fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(a, b, c, d))
}

fn file(fd: Fd, ftype: &str, name: &str) -> LFile {
    LFile {
        fd,
        ftype: ftype.to_string(),
        name: name.to_string(),
        ..LFile::default()
    }
}

fn disk(fd: Fd, ftype: &str, name: &str, size: u64, inode: u64, nlink: u64) -> LFile {
    LFile {
        dev: Some(SERIAL),
        size: Some(size),
        inode: Some(inode),
        nlink: Some(nlink),
        ..file(fd, ftype, name)
    }
}

fn sock(
    fd: u32,
    v6: bool,
    tcp: bool,
    local: (IpAddr, u16),
    remote: Option<(IpAddr, u16)>,
    state: Option<&'static str>,
) -> LFile {
    LFile {
        fd: Fd::Num(fd),
        access: 'u',
        ftype: if v6 { "IPv6" } else { "IPv4" }.to_string(),
        dev_ch: Some(SOCK_ADDR.to_string()),
        inet: Some(Inet {
            v6,
            tcp,
            laddr: local.0,
            lport: local.1,
            remote,
            state,
        }),
        ..LFile::default()
    }
}

fn procs() -> Vec<LProc> {
    let mut notes = disk(Fd::Num(4), "REG", r"C:\Users\cmx\notes.txt", 1234, 99, 1);
    notes.access = 'r';
    notes.flags = Some((0x120089, 2));
    notes.offset = Some(10);
    let mut pipe = file(Fd::Num(8), "FIFO", r"\\.\pipe\demo");
    pipe.access = 'u';
    pipe.dev_ch = Some(PIPE_ADDR.to_string());
    pipe.offset = Some(0);
    let mut unix = file(Fd::Num(24), "unix", r"C:\tmp\s.sock type=STREAM");
    unix.access = 'u';
    unix.unix = true;
    let mut share = file(Fd::Num(4), "REG", r"\\server\share\log.txt");
    share.access = 'w';
    share.network = true;
    share.remote_protocol = 0x0042_0000;
    share.size = Some(10);
    let mut listen445 = sock(0, false, true, (v4(0, 0, 0, 0), 445), None, Some("LISTEN"));
    listen445.fd = Fd::Unk;
    listen445.access = ' ';
    listen445.dev_ch = None;
    vec![
        LProc {
            tasks: vec![],
            pid: 1000,
            ppid: 900,
            pgid: 1000,
            uid: 197609,
            login: Some("cmx".to_string()),
            cmd: "explorer".to_string(),
            files: vec![
                // deliberately out of order: lsof sorts by descriptor
                pipe,
                notes,
                disk(
                    Fd::Mem,
                    "REG",
                    r"C:\Windows\System32\ntdll.dll",
                    2_000_000,
                    88,
                    1,
                ),
                disk(Fd::Txt, "REG", r"C:\Windows\explorer.exe", 4_000_000, 77, 2),
                disk(Fd::Cwd, "DIR", r"C:\Users\cmx", 0, 5, 1),
            ],
        },
        LProc {
            tasks: vec![2010],
            pid: 2000,
            ppid: 1000,
            pgid: 2000,
            uid: 197609,
            login: Some("cmx".to_string()),
            cmd: "bash".to_string(),
            files: vec![
                disk(Fd::Cwd, "DIR", r"C:\work", 0, 6, 1),
                sock(
                    12,
                    false,
                    true,
                    (v4(127, 0, 0, 1), 8080),
                    None,
                    Some("LISTEN"),
                ),
                sock(
                    16,
                    false,
                    true,
                    (v4(10, 0, 0, 5), 51000),
                    Some((v4(93, 184, 216, 34), 443)),
                    Some("ESTABLISHED"),
                ),
                sock(
                    20,
                    true,
                    false,
                    (IpAddr::V6(Ipv6Addr::UNSPECIFIED), 5353),
                    None,
                    None,
                ),
                unix,
            ],
        },
        LProc {
            tasks: vec![],
            pid: 4,
            ppid: 0,
            pgid: 4,
            uid: 18,
            login: Some("SYSTEM".to_string()),
            cmd: "System".to_string(),
            files: vec![listen445],
        },
        LProc {
            tasks: vec![],
            pid: 3000,
            ppid: 4,
            pgid: 3000,
            uid: UNKNOWN_UID,
            login: None,
            cmd: "svc host".to_string(),
            files: vec![share],
        },
    ]
}

struct Fake {
    procs: Vec<LProc>,
    /// gathers that return processes (None: always).
    rounds: Option<u32>,
    gathers: Cell<u32>,
    direct_stat: Cell<bool>,
    query_protocol: Cell<bool>,
    sleeps: RefCell<Vec<u64>>,
}

impl Fake {
    fn new() -> Self {
        Fake {
            procs: procs(),
            rounds: None,
            gathers: Cell::new(0),
            direct_stat: Cell::new(false),
            query_protocol: Cell::new(false),
            sleeps: RefCell::new(Vec::new()),
        }
    }
}

fn info(key: &str, dir: bool, mount: bool, inode: u64) -> PathInfo {
    PathInfo {
        key: key.to_string(),
        is_dir: dir,
        is_mount: mount,
        is_link: false,
        dev: Some(SERIAL),
        inode: Some(inode),
    }
}

impl Collector for Fake {
    fn gather(&self, g: &Gather, want: &dyn Fn(&LProc) -> bool) -> Vec<LProc> {
        self.direct_stat.set(g.direct_stat);
        self.query_protocol.set(g.query_protocol);
        let n = self.gathers.get();
        self.gathers.set(n + 1);
        if self.rounds.is_some_and(|r| n >= r) {
            return Vec::new();
        }
        self.procs.iter().filter(|p| want(p)).cloned().collect()
    }
    fn host_name(&self, ip: &IpAddr) -> Option<String> {
        (*ip == v4(127, 0, 0, 1)).then(|| "localhost".to_string())
    }
    fn rpc_names(&self) -> HashMap<u16, String> {
        HashMap::from([(8080, "local".into())])
    }
    fn service_name(&self, port: u16, tcp: bool) -> Option<String> {
        match (port, tcp) {
            (8080, true) => Some("http-alt".to_string()),
            (443, true) => Some("https".to_string()),
            (445, true) => Some("microsoft-ds".to_string()),
            (5353, false) => Some("mdns".to_string()),
            _ => None,
        }
    }
    fn service_port(&self, name: &str, proto: &str) -> Option<u16> {
        match (name, proto) {
            ("https", "tcp") => Some(443),
            ("http-alt", "tcp") => Some(8080),
            ("mdns", "udp") => Some(5353),
            ("odd", "tcp") => Some(1000),
            ("odd", "udp") => Some(2000),
            _ => None,
        }
    }
    fn host_addrs(&self, name: &str) -> Vec<IpAddr> {
        match name {
            "localhost" => vec![v4(127, 0, 0, 1), IpAddr::V6(Ipv6Addr::LOCALHOST)],
            _ => Vec::new(),
        }
    }
    fn user_id(&self, login: &str) -> Option<u32> {
        (login == "cmx").then_some(197609)
    }
    fn path_info(&self, path: &str, _follow: bool) -> Result<PathInfo, String> {
        Ok(match path {
            r"C:\" => info(r"c:\", true, true, 1),
            r"C:\Users" => info(r"c:\users", true, false, 3),
            r"C:\Users\cmx" => info(r"c:\users\cmx", true, false, 5),
            r"C:\Users\cmx\notes.txt" => info(r"c:\users\cmx\notes.txt", false, false, 99),
            r"C:\Users\cmx\other.txt" => info(r"c:\users\cmx\other.txt", false, false, 100),
            _ => return Err(ENOENT.to_string()),
        })
    }
    fn read_dir(&self, path: &str) -> Result<Vec<String>, String> {
        match path {
            r"C:\Users\cmx" => Ok(vec!["notes.txt".to_string(), "other.txt".to_string()]),
            _ => Err(ENOENT.to_string()),
        }
    }
    fn sleep(&self, secs: u64) {
        self.sleeps.borrow_mut().push(secs);
    }
    fn now(&self) -> i64 {
        NOW
    }
}

fn run_with(fake: &Fake, args: &[&str]) -> (u32, String, String) {
    let mut sb = ScratchCtx::new("lsof");
    sb.env.set("TZ", "UTC0");
    let ctx = sb.ctx();
    let mut h = MemIo::new("");
    let rc = {
        let mut io = h.split();
        lsof_run(&os(args), &mut io, &ctx, fake).unwrap()
    };
    (rc, h.out(), h.err())
}

fn run(args: &[&str]) -> (u32, String, String) {
    run_with(&Fake::new(), args)
}

fn usage_error(lines: &[&str]) -> String {
    let mut s = String::new();
    for l in lines {
        s.push_str(&format!("lsof: {l}\n"));
    }
    s + USAGE + USAGE_HINT
}

// ---- help, version, usage --------------------------------------------------

#[test]
fn version_and_help_go_to_stderr() {
    let (rc, out, err) = run(&["-v"]);
    assert_eq!((rc, out.as_str()), (0, ""));
    assert_eq!(err, VERSION_TEXT);
    let (rc, out, err) = run(&["-h"]);
    assert_eq!((rc, out.as_str()), (0, ""));
    assert_eq!(err, format!("{USAGE}{HELP}"));
    let (rc, _, err) = run(&["-?"]);
    assert_eq!((rc, err), (0, format!("{USAGE}{HELP}")));
    let (rc, _, err) = run(&["-F?"]);
    assert_eq!((rc, err.as_str()), (0, FIELD_HELP));
    let (rc, _, err) = run(&["--help"]);
    assert_eq!((rc, err), (0, format!("{USAGE}{HELP}")));
    let (rc, _, err) = run(&["--version"]);
    assert_eq!((rc, err.as_str()), (0, VERSION_TEXT));
}

#[test]
fn long_help_keeps_the_print_in_col_layout() {
    let items = [
        "-?|-h list help",
        "-a AND selections (OR)",
        "-b avoid kernel blocks",
        "-c c  cmd c ^c /c/[bix]",
        "+c w  COMMAND width (9)",
        "+d s  dir s files",
        "-d s  select by FD set",
        "+D D  dir D tree *SLOW?*",
        "+|-e s  exempt s *RISKY*",
        "-i select IPv[46] files",
        "-l list UID numbers",
        "-n no host names",
        "-N select NFS files",
        "-o list file offset",
        "-O no overhead *RISKY*",
        "-P no port names",
        "-Q allow failed search",
        "-R list paRent PID",
        "-s list file size",
        "-t terse listing",
        "-T disable TCP/TPI info",
        "-U select Unix socket",
        "-v list version info",
        "-V verbose search",
        "+|-w  Warnings (+)",
        "-H human readable size",
        "-- end option scan",
    ];
    let mut s = String::from(
        "Defaults in parentheses; comma-separated set (s) items; dash-separated ranges.\n",
    );
    let mut col = 1;
    for it in items {
        match col {
            1 => s.push_str(&format!("  {it:<23.23}")),
            2 => s.push_str(&format!("  {it:<25.25}")),
            _ => {
                s.push_str(&format!("  {it}\n"));
                col = 0;
            }
        }
        col += 1;
    }
    if col != 1 {
        s.push('\n');
    }
    s.push_str(&format!(
        "  {:<36.36}\n",
        "+f|-f  +filesystem or -file names"
    ));
    s.push_str(&format!(
        "  {:<36.36}\n",
        "-F [f] select fields; -F? for help"
    ));
    s.push_str("  +|-L [l] list (+) suppress (-) link counts < l (0 = all; default = 0)\n");
    s.push_str(&format!("  {:<36.36}  -o o   o 0t offset digits (8)\n", ""));
    s.push_str(&format!(
        "  {:<36.36}  -S [t] t second stat timeout (15)\n",
        "-p s   exclude(^)|select PIDs"
    ));
    s.push_str("  -T  s TCP/TPI St (s) info\n");
    assert!(HELP.starts_with(&s), "{HELP}\n---\n{s}");
}

#[test]
fn option_errors_print_usage_with_status_1() {
    let (rc, out, err) = run(&["-k"]);
    assert_eq!((rc, out.as_str()), (1, ""));
    assert_eq!(err, usage_error(&["illegal option character: k"]));
    let (rc, _, err) = run(&["-:"]);
    assert_eq!(rc, 1);
    assert_eq!(err, usage_error(&["colon is an illegal option character."]));
    let (rc, _, err) = run(&["-a"]);
    assert_eq!(rc, 1);
    assert_eq!(err, usage_error(&["no select options to AND via -a"]));
    let (_, _, err) = run(&["-o", "-s"]);
    assert_eq!(err, usage_error(&["-o and -s are mutually exclusive"]));
    let (_, _, err) = run(&["-F", "-t"]);
    assert_eq!(err, usage_error(&["-F and -t are mutually exclusive"]));
    let (_, _, err) = run(&["-J", "-t"]);
    assert_eq!(
        err,
        usage_error(&[
            "-F and -t are mutually exclusive",
            "-J/-j and -t are mutually exclusive"
        ])
    );
    let (_, _, err) = run(&["-J", "-j"]);
    assert_eq!(err, usage_error(&["-J and -j are mutually exclusive"]));
    let (_, _, err) = run(&["+J"]);
    assert_eq!(err, usage_error(&["+J is not supported"]));
    let (_, _, err) = run(&["-x"]);
    assert_eq!(err, usage_error(&["-x must accompany +d or +D"]));
    let (_, _, err) = run(&["-D", "?"]);
    assert_eq!(err, usage_error(&["unsupported option: -D"]));
    let (_, _, err) = run(&["-p"]);
    assert_eq!(err, usage_error(&["no process ID specified"]));
    let (_, _, err) = run(&["-p", "12x"]);
    assert_eq!(err, usage_error(&["illegal process ID: 12x"]));
    let (_, _, err) = run(&["-g", "1,^1"]);
    assert_eq!(
        err,
        usage_error(&["PGID 1 has been included and excluded."])
    );
    let (_, _, err) = run(&["-u", "nosuch"]);
    assert_eq!(err, usage_error(&["can't get UID for nosuch"]));
    let (_, _, err) = run(&["-T", "q"]);
    assert_eq!(err, usage_error(&["unsupported TCP/TPI info selection: q"]));
    let (_, _, err) = run(&["-Fz9"]);
    assert_eq!(err, usage_error(&["unknown field: 9"]));
    let (_, _, err) = run(&["-L5"]);
    assert_eq!(err, usage_error(&["no number may follow -L"]));
    let (_, _, err) = run(&["+c", "x"]);
    assert_eq!(err, usage_error(&["+c not followed by width number"]));
    let (_, _, err) = run(&["-c"]);
    assert_eq!(err, usage_error(&["missing -c option value"]));
    let (_, _, err) = run(&["-c", "bash", "-c", "^bash"]);
    assert_eq!(err, usage_error(&["-c^bash and -cbash conflict."]));
    let (_, _, err) = run(&["--timeout-ms=0"]);
    assert_eq!(err, usage_error(&["invalid --timeout-ms value: 0"]));
}

#[test]
fn fd_list_errors() {
    let (_, _, err) = run(&["-d", "3-1"]);
    assert_eq!(err, usage_error(&["-d FD range's low >= its high: 3-1"]));
    let (_, _, err) = run(&["-d", "3-"]);
    assert_eq!(err, usage_error(&["illegal FD range for -d: 3-"]));
    let (_, _, err) = run(&["-d", "1-x"]);
    assert_eq!(err, usage_error(&["non-digit in -d FD range: 1-x"]));
    let (_, _, err) = run(&["-d", "^1,2"]);
    assert_eq!(err, usage_error(&["include in an exclude -d list: 2"]));
    let (_, _, err) = run(&["-d", ""]);
    assert_eq!(err, usage_error(&["no file descriptor specified"]));
    // Error(): no usage text
    let (rc, _, err) = run(&["-d", "bogus"]);
    assert_eq!(
        (rc, err.as_str()),
        (1, "lsof: invalid fd type given in -d option\n")
    );
}

#[test]
fn state_and_address_errors() {
    let (_, _, err) = run(&["-s", "UDP:Idle"]);
    assert_eq!(
        err,
        usage_error(&["no UDP state names available: UDP:Idle"])
    );
    let (_, _, err) = run(&["-s", "SCTP:x"]);
    assert_eq!(err, usage_error(&["unknown -s protocol: \"SCTP:x\""]));
    let (_, _, err) = run(&["-s", "TCP:"]);
    assert_eq!(err, usage_error(&["no TCP state names in: TCP:"]));
    let (_, _, err) = run(&["-s", "tcp:nope"]);
    assert_eq!(err, usage_error(&["unknown TCP state name: nope"]));
    let (_, _, err) = run(&["-s", "TCP:LISTEN", "-s", "TCP:^LISTEN"]);
    assert_eq!(
        err,
        usage_error(&["can't include and exclude TCP state: LISTEN"])
    );
    let (_, _, err) = run(&["-i", "foo"]);
    assert_eq!(
        err,
        usage_error(&["unknown protocol name (foo) in: -i foo"])
    );
    let (_, _, err) = run(&["-i", "@nosuch"]);
    assert_eq!(
        err,
        usage_error(&["unknown host name (nosuch) in: -i @nosuch"])
    );
    let (_, _, err) = run(&["-i", ":nosvc"]);
    assert_eq!(err, usage_error(&["unknown service nosvc in: -i :nosvc"]));
    let (_, _, err) = run(&["-i", "udp:https"]);
    assert_eq!(
        err,
        usage_error(&["unknown service https for udp in: -i udp:https"])
    );
    let (_, _, err) = run(&["-i", "tcp:80-70"]);
    assert_eq!(
        err,
        usage_error(&["unacceptable port specification in: -i tcp:80-70"])
    );
    let (_, _, err) = run(&["-i", "@[::]"]);
    assert_eq!(
        err,
        usage_error(&["unacceptable Internet address in: -i @[::]"])
    );
    let (_, _, err) = run(&["-i", "6@1.2.3.4"]);
    assert_eq!(
        err,
        usage_error(&["IPv4 addresses are prohibited: -i 6@1.2.3.4"])
    );
    let (_, _, err) = run(&["-i", ":odd"]);
    assert_eq!(
        err,
        usage_error(&[
            "TCP=1000 and UDP=2000 odd ports conflict;\n      specify \"tcp:odd\" or \"udp:odd\": -i :odd"
        ])
    );
    let (_, _, err) = run(&["-i", "@0.0.0.0"]);
    assert_eq!(
        err,
        usage_error(&["incomplete Internet address specification: -i @0.0.0.0"])
    );
}

#[test]
fn regex_command_errors() {
    let (_, _, err) = run(&["-c", "/ba"]);
    assert_eq!(err, usage_error(&["regexp doesn't end with '/': /ba"]));
    let (_, _, err) = run(&["-c", "/ba/q"]);
    assert_eq!(err, usage_error(&["invalid regexp modifier: q"]));
    let (_, _, err) = run(&["-c", "/ba/bx"]);
    assert_eq!(
        err,
        usage_error(&["b and x regexp modifiers conflict: /ba/bx"])
    );
    let (_, _, err) = run(&["-c", "/ba/ii"]);
    assert_eq!(
        err,
        usage_error(&["i regexp modifier already used: /ba/ii"])
    );
}

// ---- the column listing -------------------------------------------------------

#[test]
fn one_socket_row_has_the_nine_columns() {
    let (rc, out, err) = run(&["-p", "2000", "-a", "-d", "12", "-n", "-P"]);
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(
        out,
        concat!(
            "COMMAND  PID USER FD   TYPE             DEVICE SIZE/OFF NODE NAME\n",
            "bash    2000  cmx 12u  IPv4 0xffffa00000001000           TCP 127.0.0.1:8080 (LISTEN)\n",
        )
    );
}

#[test]
fn host_and_port_names_unless_n_and_p() {
    let (_, out, _) = run(&["-i", "TCP:8080"]);
    assert!(out.contains(" localhost:http-alt (LISTEN)\n"), "{out}");
    let (_, out, _) = run(&["-i", "TCP:443"]);
    assert!(
        out.contains(" 10.0.0.5:51000->93.184.216.34:https (ESTABLISHED)\n"),
        "{out}"
    );
    let (_, out, _) = run(&["-i", "TCP:443", "-P"]);
    assert!(
        out.contains(" 10.0.0.5:51000->93.184.216.34:443 (ESTABLISHED)\n"),
        "{out}"
    );
    // wildcards print as *; IPv6 numeric hosts in brackets
    let (_, out, _) = run(&["-i", "6"]);
    assert!(out.contains(" *:mdns\n"), "{out}");
    assert!(!out.contains("IPv4"), "{out}");
    let (_, out, _) = run(&["-T", "-i", "TCP:8080"]);
    assert!(out.ends_with(" localhost:http-alt\n"), "{out}");
}

#[test]
fn listing_is_sorted_by_pid_then_descriptor() {
    let (rc, out, _) = run(&["-p", "1000"]);
    assert_eq!(rc, 0);
    let fds: Vec<&str> = out
        .lines()
        .skip(1)
        .map(|l| l.split_whitespace().nth(3).unwrap_or(""))
        .collect();
    assert_eq!(fds, ["cwd", "txt", "mem", "4r", "8u"], "{out}");
    let (_, out, _) = run(&["-t"]);
    assert_eq!(out, "4\n1000\n2000\n3000\n");
}

#[test]
fn file_rows_show_device_size_and_node() {
    let (_, out, _) = run(&["-p", "1000", "-a", "-d", "4"]);
    let row = out.lines().nth(1).unwrap_or("");
    assert_eq!(
        row,
        r"explorer 1000  cmx 4r   REG 0x1234abcd     1234   99 C:\Users\cmx\notes.txt"
    );
    let (_, out, _) = run(&["-o", "-p", "1000", "-a", "-d", "4"]);
    assert!(
        out.starts_with("COMMAND   PID USER FD   TYPE     DEVICE OFFSET NODE NAME\n"),
        "{out}"
    );
    assert!(out.contains(" 0t10 "), "{out}");
    let (_, out, _) = run(&["-o0", "-p", "1000", "-a", "-d", "4"]);
    assert!(out.contains("    1234 "), "{out}"); // -o0: digits, not the -o flag
    let (_, out, _) = run(&["-s", "-p", "1000", "-a", "-d", "4"]);
    assert!(
        out.starts_with("COMMAND   PID USER FD   TYPE     DEVICE SIZE NODE NAME\n"),
        "{out}"
    );
    let (_, out, _) = run(&["-H", "-p", "1000", "-a", "-d", "txt"]);
    assert!(out.contains(" 3.8M "), "{out}");
    let (_, out, _) = run(&["+L", "-p", "1000", "-a", "-d", "txt"]);
    assert!(
        out.lines()
            .next()
            .unwrap_or("")
            .contains(" NLINK NODE NAME"),
        "{out}"
    );
    assert!(out.contains("4000000     2   77 "), "{out}");
}

#[test]
fn user_ppid_pgid_and_command_columns() {
    let (_, out, _) = run(&["-l", "-p", "2000", "-a", "-d", "cwd"]);
    assert!(out.contains(" 197609 cwd "), "{out}");
    let (_, out, _) = run(&["-R", "-g", "-p", "2000", "-a", "-d", "cwd"]);
    assert!(
        out.starts_with("COMMAND  PID PPID PGID USER  FD   TYPE"),
        "{out}"
    );
    assert!(out.contains("bash    2000 1000 2000  cmx cwd"), "{out}");
    // unknown owner; a space in a command name is unprintable there
    let (_, out, _) = run(&["-p", "3000"]);
    assert!(out.contains("svc\\x20ho 3000    ? "), "{out}");
    let (_, out, _) = run(&["+c", "3", "-p", "1000", "-a", "-d", "4"]);
    assert!(
        out.lines().nth(1).unwrap_or("").starts_with("explore 1000"),
        "{out}"
    );
    let (_, out, _) = run(&[
        "--no-headers",
        "--pid=2000",
        "-a",
        "--descriptor",
        "12",
        "-n",
        "-P",
    ]);
    assert!(out.starts_with("bash    2000"), "{out}");
}

// ---- selection ------------------------------------------------------------------

#[test]
fn selections_or_unless_a() {
    // -p OR -c
    let (_, out, _) = run(&["-t", "-p", "4", "-c", "bash"]);
    assert_eq!(out, "4\n2000\n");
    let (_, out, _) = run(&["-t", "-c", "bash.exe"]);
    assert_eq!(out, "2000\n");
    let (_, out, _) = run(&["-t", "-c", "/^ex/"]);
    assert_eq!(out, "1000\n");
    let (_, out, _) = run(&["-t", "-u", "cmx"]);
    assert_eq!(out, "1000\n2000\n");
    let (_, out, _) = run(&["-t", "-u", "^cmx"]);
    assert_eq!(out, "4\n3000\n");
    let (_, out, _) = run(&["-t", "-a", "-u", "cmx", "-i"]);
    assert_eq!(out, "2000\n");
    let (_, out, _) = run(&["-t", "-g", "2000"]);
    assert_eq!(out, "2000\n");
    let (_, out, _) = run(&["-t", "-N"]);
    assert_eq!(out, "3000\n");
    let (_, out, _) = run(&["-t", "-U"]);
    assert_eq!(out, "2000\n");
}

#[test]
fn internet_selection() {
    let (_, out, _) = run(&["-t", "-i"]);
    assert_eq!(out, "4\n2000\n");
    let (_, out, _) = run(&["-i", "UDP", "-n", "-P"]);
    assert_eq!(out.lines().count(), 2, "{out}");
    assert!(out.ends_with(" UDP *:5353\n"), "{out}");
    let (_, out, _) = run(&["-i", "@127.0.0.1", "-n", "-P"]);
    assert!(out.ends_with(" 127.0.0.1:8080 (LISTEN)\n"), "{out}");
    let (_, out, _) = run(&["-i", "@localhost:https", "-n"]);
    assert_eq!(out, "");
    let (_, out, _) = run(&["-i", ":8000-8100", "-n", "-P"]);
    assert!(out.ends_with(" 127.0.0.1:8080 (LISTEN)\n"), "{out}");
    let (_, out, _) = run(&["-i", "4:445", "-n", "-P"]);
    assert!(out.contains("System    4 SYSTEM unk   IPv4"), "{out}");
    let (_, out, _) = run(&["-t", "-i", "-s", "TCP:LISTEN"]);
    assert_eq!(out, "4\n2000\n");
    let (_, out, _) = run(&["-i", "-s", "TCP:^LISTEN", "-n", "-P"]);
    assert!(!out.contains("LISTEN"), "{out}");
    assert!(
        out.contains("ESTABLISHED") && out.contains(" UDP "),
        "{out}"
    );
}

#[test]
fn fd_selection() {
    let (_, out, _) = run(&["-a", "-p", "1000", "-d", "^txt,^mem"]);
    let fds: Vec<&str> = out
        .lines()
        .skip(1)
        .map(|l| l.split_whitespace().nth(3).unwrap_or(""))
        .collect();
    assert_eq!(fds, ["cwd", "4r", "8u"], "{out}");
    let (_, out, _) = run(&["-a", "-p", "1000", "-d", "0-5"]);
    assert_eq!(out.lines().count(), 2, "{out}");
    let (_, out, _) = run(&["-a", "-p", "1000", "-d", "fd"]);
    assert_eq!(out.lines().count(), 3, "{out}");
}

#[test]
fn name_operands() {
    let (rc, out, err) = run(&[r"C:\Users\cmx\notes.txt"]);
    assert_eq!((rc, err.as_str()), (0, ""));
    assert_eq!(out.lines().count(), 2, "{out}");
    assert!(out.ends_with("notes.txt\n"), "{out}");
    // a file system: every file on the volume
    let (_, out, _) = run(&["-t", r"C:\"]);
    assert_eq!(out, "1000\n2000\n");
    // -f: the path itself, which nothing has open
    let (rc, out, _) = run(&["-f", "-t", r"C:\"]);
    assert_eq!((rc, out.as_str()), (1, ""));
    let (rc, out, err) = run(&[r"C:\nope"]);
    assert_eq!((rc, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "lsof: status error on C:\\nope: No such file or directory\n"
    );
    let (rc, _, err) = run(&["+f", "--", r"C:\Users"]);
    assert_eq!(
        (rc, err.as_str()),
        (1, "lsof: not a file system: C:\\Users\n")
    );
}

#[test]
fn directory_search() {
    let (rc, out, err) = run(&["+d", r"C:\Users\cmx", "-V"]);
    assert_eq!(err, "");
    // the directory (explorer's cwd) and notes.txt are open; other.txt
    // is not, which upstream counts as a failed search
    assert_eq!(rc, 1);
    assert!(out.contains(r" C:\Users\cmx"), "{out}");
    assert!(out.contains("notes.txt"), "{out}");
    assert!(
        out.ends_with("lsof: no file use located: C:\\Users\\cmx\\other.txt\n"),
        "{out}"
    );
    let (rc, _, err) = run(&["+D", r"C:\nope"]);
    assert_eq!(rc, 1);
    assert!(
        err.starts_with("lsof: WARNING: can't stat(C:\\nope): No such file or directory\n"),
        "{err}"
    );
    let (_, _, err) = run(&["+d", r"C:\Users\cmx\notes.txt"]);
    assert!(
        err.starts_with("lsof: WARNING: not a directory: C:\\Users\\cmx\\notes.txt\n"),
        "{err}"
    );
    let (_, _, err) = run(&["-e", r"C:\Users"]);
    assert_eq!(
        err,
        usage_error(&["\"-e C:\\Users\" is not a mounted file system."])
    );
}

// ---- search failures and exit status -------------------------------------------

#[test]
fn search_failures_exit_1_unless_q() {
    let (rc, out, _) = run(&["-p", "99999"]);
    assert_eq!((rc, out.as_str()), (1, ""));
    let (rc, out, _) = run(&["-p", "99999", "-V"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "lsof: process ID not located: 99999\n")
    );
    let (rc, _, _) = run(&["-Q", "-p", "99999"]);
    assert_eq!(rc, 0);
    let (rc, out, _) = run(&["-c", "nosuch", "-V"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "lsof: command not located: nosuch\n")
    );
    let (rc, out, _) = run(&["-i", ":9", "-V"]);
    assert_eq!(
        (rc, out.as_str()),
        (1, "lsof: Internet address not located: :9\n")
    );
    let (rc, out, _) = run(&["-u", "4242", "-V"]);
    assert_eq!((rc, out.as_str()), (1, "lsof: user ID not located: 4242\n"));
    // -a: the process was located, so nothing failed
    let (rc, out, _) = run(&["-a", "-c", "bash", "-d", "999"]);
    assert_eq!((rc, out.as_str()), (0, ""));
    // upstream reports every unmatched -c entry, exclusions included
    let (rc, out, _) = run(&["-t", "-c", "^bash"]);
    assert_eq!((rc, out.as_str()), (1, "4\n1000\n3000\n"));
}

// ---- field and JSON output -----------------------------------------------------

#[test]
fn file_flags_use_native_masks_only_for_known_handles() {
    let (rc, out, err) = run(&["-FfG", "-p", "1000", "-a", "-d", "4,8"]);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out, "p1000\nf4\nG0x120089;0x2\nf8\n");
}

#[test]
fn field_output() {
    let (_, out, _) = run(&["-F", "pcfn", "-p", "2000", "-a", "-d", "12", "-n", "-P"]);
    assert_eq!(out, "p2000\ncbash\nf12\nn127.0.0.1:8080\n");
    let (_, out, _) = run(&["-F0", "-p", "2000", "-a", "-d", "12", "-n", "-P"]);
    assert_eq!(
        out,
        concat!(
            "p2000\0g2000\0R1000\0cbash\0u197609\0Lcmx\0\n",
            "f12\0au\0l \0tIPv4\0d0xffffa00000001000\0PTCP\0n127.0.0.1:8080\0TST=LISTEN\0\n",
        )
    );
    let (_, out, _) = run(&["-F", "pfsoikD", "-p", "1000", "-a", "-d", "4"]);
    assert_eq!(out, "p1000\nf4\nD0x1234abcd\ns1234\no0t10\ni99\nk1\n");
    let (_, out, _) = run(&["-F", "pu", "-p", "3000"]);
    assert_eq!(out, "p3000\nu-1\n");
}

#[test]
fn json_output() {
    let (_, out, _) = run(&["-J", "-p", "2000", "-a", "-d", "12", "-n", "-P"]);
    assert_eq!(
        out,
        concat!(
            "{\"lsof_version\":\"4.99.7\",\"processes\":[{\"pid\":2000,\"pgid\":2000,",
            "\"ppid\":1000,\"command\":\"bash\",\"uid\":197609,\"login\":\"cmx\",\"files\":",
            "[{\"fd\":\"12\",\"access\":\"u\",\"type\":\"IPv4\",\"device\":\"0xffffa00000001000\",",
            "\"protocol\":\"TCP\",\"name\":\"127.0.0.1:8080\",\"tcp_info\":{\"state\":\"LISTEN\"}}]}]}\n",
        )
    );
    let (_, out, _) = run(&["-j", "-F", "pfn", "-p", "1000", "-a", "-d", "4"]);
    assert_eq!(
        out,
        "{\"pid\":1000,\"fd\":\"4\",\"name\":\"C:\\\\Users\\\\cmx\\\\notes.txt\"}\n"
    );
}

// ---- repeat mode -----------------------------------------------------------------

#[test]
fn repeat_mode_markers_and_counts() {
    let fake = Fake::new();
    let (rc, out, _) = run_with(&fake, &["-r1c2", "-t", "-p", "2000"]);
    assert_eq!((rc, out.as_str()), (0, "2000\n=======\n2000\n=======\n"));
    assert_eq!(*fake.sleeps.borrow(), [1]);
    let (_, out, _) = run(&["-r1c1m%Y", "-t", "-p", "2000"]);
    assert_eq!(out, "2000\n2026\n");
    let (_, out, _) = run(&[
        "-r1c1", "-F", "pn", "-p", "2000", "-a", "-d", "12", "-n", "-P",
    ]);
    assert_eq!(out, "p2000\nn127.0.0.1:8080\nm\n");
    let (_, _, err) = run(&["-r1m%n", "-F"]);
    assert_eq!(
        err,
        usage_error(&["%n illegal in -r m<fmt> when -F has been specified: \"%n\""])
    );
    // +r: until nothing is listed
    let fake = Fake {
        rounds: Some(2),
        ..Fake::new()
    };
    let (rc, out, _) = run_with(&fake, &["+r1", "-t", "-p", "2000"]);
    assert_eq!((rc, out.as_str()), (0, "2000\n=======\n2000\n=======\n"));
    let (rc, out, _) = run(&["+r1", "-p", "99999"]);
    assert_eq!((rc, out.as_str()), (1, ""));
}

#[test]
fn getopt_value_pushback() {
    // -i followed by an option: no value
    let (_, out, _) = run(&["-i", "-t"]);
    assert_eq!(out, "4\n2000\n");
    // -r5x: the value ends at the digits; x is read as an option
    let (_, _, err) = run(&["-r5x"]);
    assert_eq!(err, usage_error(&["-x must accompany +d or +D"]));
    // -g without a value prints PGIDs; -g followed by an option
    let (_, out, _) = run(&["-g", "-t", "-p", "2000"]);
    assert_eq!(out, "2000\n");
}

#[test]
fn path_keys_and_text_helpers() {
    assert_eq!(path_key(r"\\?\C:\Dir\"), r"c:\dir");
    assert_eq!(path_key("C:"), r"c:\");
    assert_eq!(path_key(r"\\?\UNC\Srv\Share\x"), r"\\srv\share\x");
    assert_eq!(safe_str("a\tb\\c\u{1}"), "a\\tb\\c^A");
    assert_eq!(cmd_units("a b").concat(), "a\\x20b");
    assert_eq!(human(1023), "1023B");
    assert_eq!(human(1536), "1.5K");
    assert_eq!(human(4_000_000), "3.8M");
    assert!(has_newline_conversion("%n") && !has_newline_conversion("%%n"));
}

#[test]
fn ipv6_listener_ignores_unused_peer_fields() {
    let c = Fake::new();
    let names = Namer {
        rpc: HashMap::new(),
        commands: None,
        peers: HashMap::new(),
        c: &c,
        fhost: false,
        fport: false,
    };
    let mut socket = Inet {
        v6: true,
        tcp: true,
        laddr: IpAddr::V6(Ipv6Addr::LOCALHOST),
        lport: 8080,
        remote: Some((IpAddr::V6(Ipv6Addr::LOCALHOST), 42)),
        state: Some("LISTEN"),
    };
    assert_eq!(names.addresses(&socket), "[::1]:8080");
    socket.state = Some("ESTABLISHED");
    assert_eq!(names.addresses(&socket), "[::1]:8080->[::1]:42");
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
    let sb = ScratchCtx::new("lsof-flush");
    let fake = Fake::new();
    let mut input = std::io::empty();
    let mut output = ClosedPipe::default();
    let mut err = std::io::sink();
    let mut io = Io::new(&mut input, &mut output, &mut err);
    let args = os(&["-r1c2", "-t", "-p", "2000"]);
    assert!(lsof_run(&args, &mut io, &sb.ctx(), &fake).is_err());
    assert!(!output.0.is_empty());
    assert!(fake.sleeps.borrow().is_empty());
}

#[test]
fn tasks_skip_network_and_reverse_peer() {
    let (_, out, _) = run(&["-K", "-p", "2000", "-X"]);
    assert!(
        out.contains("TID TASKCMD")
            && out.contains("2010 bash")
            && !out.contains("IPv4")
            && !out.contains("IPv6"),
        "{out}"
    );
    let (_, fields, _) = run(&["-K", "-p", "2000", "-FKM"]);
    assert!(fields.contains("K2010\nMbash\n"), "{fields}");
    let (_, out, _) = run(&["-Ki", "-p", "2000"]);
    assert!(!out.contains("TASKCMD"));
    let mut fake = Fake::new();
    fake.procs[0].files.push(sock(
        33,
        false,
        true,
        (v4(93, 184, 216, 34), 443),
        Some((v4(10, 0, 0, 5), 51000)),
        Some("ESTABLISHED"),
    ));
    let (_, out, _) = run_with(&fake, &["-E", "-p", "2000", "-nP"]);
    assert!(out.contains("1000,explorer,33u"), "{out}");
}

#[test]
fn local_peers_are_optional_and_independent_of_ip_selection() {
    let mut fake = Fake::new();
    fake.procs[0].files[0].peer_pid = Some(2000);
    fake.procs[1].files.last_mut().unwrap().peer_pid = Some(1000);
    for (pid, fd, peer) in [
        ("1000", "8", "->2000,bash"),
        ("2000", "24", "->1000,explorer"),
    ] {
        let opts = ["-a", "-p", pid, "-d", fd, "-X", "-Fn"];
        assert!(!run_with(&fake, &opts).1.contains(peer));
        let mut with = opts.to_vec();
        with.push("-E");
        let (rc, text, _) = run_with(&fake, &with);
        assert_eq!(rc, 0);
        assert!(text.contains(peer), "{text}");
    }
}

#[test]
fn reciprocal_pipe_fd_and_plus_selection() {
    let mut fake = Fake::new();
    let pipe = &mut fake.procs[0].files[0];
    pipe.peer_pid = Some(2000);
    let mut other = pipe.clone();
    other.fd = Fd::Num(60);
    other.peer_pid = Some(1000);
    fake.procs[1].files.push(other.clone());
    let opts = ["-p", "1000", "-Fn", "-E"];
    let (_, out, _) = run_with(&fake, &opts);
    assert!(
        out.contains("->2000,bash,60u") && !out.contains("p2000\n"),
        "{out}"
    );
    let (_, out, _) = run_with(&fake, &["+E", "-p", "1000", "-Fn"]);
    assert!(
        out.contains("p2000\n") && out.contains("->1000,explorer,8u") && !out.contains("8080"),
        "{out}"
    );
    other.fd = Fd::Num(64);
    fake.procs[1].files.push(other);
    assert!(!run_with(&fake, &opts).1.contains("bash,60"));
}
#[test]
fn rpc_toggle_and_dialect_specific_switches() {
    assert!(run(&["+M", "-nP", "-p", "2000"]).1.contains("8080[local]"));
    assert!(!run(&["+M", "-M", "-nP", "-p", "2000"])
        .1
        .contains("[local]"));
    for ch in ["C", "k", "z"] {
        assert_eq!(
            run(&[&format!("-{ch}")]).2,
            usage_error(&[&format!("illegal option character: {ch}")])
        );
    }
    assert_eq!(run(&["-D"]).2, usage_error(&["unsupported option: -D"]));
}

#[test]
fn direct_stat_requires_opt_in_and_respects_avoid_blocking() {
    for (arg, direct) in [("-n", false), ("-O", true), ("-Ob", false), ("-bO", false)] {
        let fake = Fake::new();
        let (rc, _, err) = run_with(&fake, &[arg]);
        assert_eq!(rc, 0, "{arg}: {err}");
        assert_eq!(fake.gathers.get(), 1);
        assert_eq!(fake.direct_stat.get(), direct, "{arg}");
    }
}

#[test]
fn nfs_requires_protocol_evidence_even_for_unc_paths() {
    let mut fake = Fake::new();
    for (protocol, expected) in [(0, ""), (0x0002_0000, ""), (0x0042_0000, "3000\n")] {
        fake.procs.last_mut().unwrap().files[0].remote_protocol = protocol;
        let (rc, out, _) = run_with(&fake, &["-t", "-N"]);
        assert_eq!(rc, u32::from(expected.is_empty()));
        assert_eq!(out, expected);
    }
}

#[test]
fn protocol_query_requires_nfs_and_permitted_metadata() {
    for (arg, query) in [
        ("-O", false),
        ("-N", true),
        ("-ON", true),
        ("-Nb", false),
        ("-bN", false),
    ] {
        let fake = Fake::new();
        let _ = run_with(&fake, &[arg]);
        assert_eq!(fake.gathers.get(), 1);
        assert_eq!(fake.query_protocol.get(), query, "{arg}");
    }
}

#[test]
fn plus_e_respects_tcp_state_exclusions_on_the_peer() {
    let mut fake = Fake::new();
    let client = (v4(127, 0, 0, 1), 43210);
    let server = (v4(127, 0, 0, 1), 8888);
    fake.procs[0].files = vec![sock(
        40,
        false,
        true,
        client,
        Some(server),
        Some("FIN_WAIT2"),
    )];
    fake.procs[1].files = vec![sock(
        44,
        false,
        true,
        server,
        Some(client),
        Some("CLOSE_WAIT"),
    )];
    let (_, both, _) = run_with(&fake, &["+E", "-p", "1000", "-t"]);
    assert_eq!(both, "1000\n2000\n");
    let (_, selected, _) = run_with(&fake, &["+E", "-p", "1000", "-t", "-sTCP:^CLOSE_WAIT"]);
    assert_eq!(selected, "1000\n");
}
