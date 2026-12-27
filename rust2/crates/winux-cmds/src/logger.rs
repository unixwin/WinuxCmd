//! `logger` — enter messages into the system log (#1488).
//!
//! `std`-only (uses `std::net` for remote syslog, Win32 EventLog on Windows),
//! explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
#[cfg(not(windows))]
use std::time::{SystemTime, UNIX_EPOCH};

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{tr, win32_env_get, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('i'),
        long: "id",
        takes_value: false,
    },
    OptSpec {
        short: Some('f'),
        long: "file",
        takes_value: true,
    },
    OptSpec {
        short: Some('e'),
        long: "skip-empty",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "priority",
        takes_value: true,
    },
    OptSpec {
        short: Some('s'),
        long: "stderr",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "tag",
        takes_value: true,
    },
    OptSpec {
        short: Some('n'),
        long: "server",
        takes_value: true,
    },
    OptSpec {
        short: Some('P'),
        long: "port",
        takes_value: true,
    },
    OptSpec {
        short: Some('T'),
        long: "tcp",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "udp",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "prio-prefix",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "no-act",
        takes_value: false,
    },
    OptSpec {
        short: Some('S'),
        long: "size",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "rfc3164",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "rfc5424",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "msgid",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "sd-id",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "sd-param",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "octet-count",
        takes_value: false,
    },
    OptSpec {
        short: Some('u'),
        long: "socket",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "socket-errors",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "journald",
        takes_value: false,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
];

const LOGGER_HELP: &str = "\
Usage: logger [OPTION]... [MESSAGE]

Enter messages into the system log.

  -i, --id              log the logger command's PID
  -f, --file=FILE       log the contents of this file
  -e, --skip-empty      do not log empty lines when processing files
  -p, --priority=PRIO   mark given message with this priority
  -s, --stderr          output message to standard error as well
  -t, --tag=TAG         mark every line with this tag
  -n, --server=SERVER   write to this remote syslog server
  -P, --port=PORT       use this port for UDP or TCP connection
  -T, --tcp             use TCP only
  -d, --udp             use UDP only
      --prio-prefix     look for a prefix on every line read from stdin
      --no-act          do everything except write the log
  -S, --size=SIZE       maximum size for a single message
      --rfc3164         use the obsolete BSD syslog protocol
      --rfc5424         use the syslog protocol (default for remote)
      --msgid=MSGID     set the RFC 5424 message id
      --sd-id=ID        add structured data with this id
      --sd-param=PARAM  add a parameter to the last structured data id
      --octet-count     use RFC 6587 octet counting for TCP
  -V, --version         output version information and exit
      --help            display this help and exit
";

fn facility_value(name: &str) -> Option<i32> {
    match name.to_ascii_lowercase().as_str() {
        "kern" => Some(0),
        "user" => Some(1),
        "mail" => Some(2),
        "daemon" => Some(3),
        "auth" => Some(4),
        "syslog" => Some(5),
        "lpr" => Some(6),
        "news" => Some(7),
        "uucp" => Some(8),
        "cron" => Some(9),
        "authpriv" => Some(10),
        "ftp" => Some(11),
        "local0" => Some(16),
        "local1" => Some(17),
        "local2" => Some(18),
        "local3" => Some(19),
        "local4" => Some(20),
        "local5" => Some(21),
        "local6" => Some(22),
        "local7" => Some(23),
        _ => None,
    }
}

fn severity_value(name: &str) -> Option<i32> {
    match name.to_ascii_lowercase().as_str() {
        "emerg" | "panic" => Some(0),
        "alert" => Some(1),
        "crit" => Some(2),
        "err" | "error" => Some(3),
        "warning" | "warn" => Some(4),
        "notice" => Some(5),
        "info" => Some(6),
        "debug" => Some(7),
        _ => None,
    }
}

fn parse_small_int(text: &str, max_val: i32) -> Option<i32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v = text.parse::<i32>().ok()?;
    if v >= 0 && v <= max_val {
        Some(v)
    } else {
        None
    }
}

/// util-linux `pencode()` (`logger.c:215-242`, #1960): split on the first `.`,
/// match facility/level case-insensitively, remap `kern` (0) to `user` (1),
/// and treat bare numbers 0..=7 as levels under `user` (rejecting >7).
fn parse_priority(ctx: &Ctx, text: &str) -> Result<i32, String> {
    let (facility_part, severity_part) = match text.find('.') {
        Some(dot) => (&text[..dot], &text[dot + 1..]),
        None => ("", text),
    };
    let mut facility = if facility_part.is_empty() {
        1
    } else if let Some(f) = facility_value(facility_part) {
        f
    } else if let Some(f) = parse_small_int(facility_part, 23) {
        f
    } else {
        return Err(tr!(
            ctx,
            "command.logger.error.unknown_facility",
            "unknown facility name: {name}",
            name = facility_part
        ));
    };
    if facility == 0 {
        // Userspace cannot emit LOG_KERN; util-linux remaps kern/0 -> user.
        facility = 1;
    }
    if let Some(s) = severity_value(severity_part) {
        return Ok(facility * 8 + s);
    }
    if let Some(s) = parse_small_int(severity_part, 7) {
        return Ok(facility * 8 + s);
    }
    Err(tr!(
        ctx,
        "command.logger.error.unknown_priority",
        "unknown priority name: {name}",
        name = severity_part
    ))
}

#[cfg(windows)]
mod win32 {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }

    #[repr(C)]
    struct TimeZoneInfo {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTimeWin,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTimeWin,
        daylight_bias: i32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OutputDebugStringW(lpOutputString: *const u16);
        fn GetLocalTime(lpSystemTime: *mut SystemTimeWin);
        fn GetTimeZoneInformation(lpTimeZoneInformation: *mut TimeZoneInfo) -> u32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegisterEventSourceW(lpUNCServerName: *const u16, lpSourceName: *const u16) -> isize;
        fn DeregisterEventSource(hEventLog: isize) -> i32;
        fn ReportEventW(
            hEventLog: isize,
            wType: u16,
            wCategory: u16,
            dwEventID: u32,
            lpUserSid: *const u8,
            wNumStrings: u16,
            dwDataSize: u32,
            lpStrings: *const *const u16,
            lpRawData: *const u8,
        ) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    pub fn write_local_log(rendered: &str, severity: i32) -> bool {
        let wtext = to_wide(rendered);
        unsafe { OutputDebugStringW(wtext.as_ptr()) };
        let wsrc = to_wide("WinuxCmd");
        let h = unsafe { RegisterEventSourceW(std::ptr::null(), wsrc.as_ptr()) };
        if h == 0 {
            return false;
        }
        let ev_type: u16 = if severity <= 3 {
            0x0001 // EVENTLOG_ERROR_TYPE
        } else if severity == 4 {
            0x0002 // EVENTLOG_WARNING_TYPE
        } else {
            0x0004 // EVENTLOG_INFORMATION_TYPE
        };
        let ptr = wtext.as_ptr();
        let ok = unsafe {
            ReportEventW(
                h,
                ev_type,
                0,
                0,
                std::ptr::null(),
                1,
                0,
                &ptr,
                std::ptr::null(),
            )
        };
        unsafe { DeregisterEventSource(h) };
        ok != 0
    }

    pub fn local_datetime_and_bias() -> (u16, u16, u16, u16, u16, u16, i32) {
        let mut st = SystemTimeWin {
            w_year: 1970,
            w_month: 1,
            w_day_of_week: 0,
            w_day: 1,
            w_hour: 0,
            w_minute: 0,
            w_second: 0,
            w_milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        let mut tzi = unsafe { std::mem::zeroed::<TimeZoneInfo>() };
        unsafe { GetTimeZoneInformation(&mut tzi) };
        (
            st.w_year,
            st.w_month,
            st.w_day,
            st.w_hour,
            st.w_minute,
            st.w_second,
            -tzi.bias,
        )
    }
}

#[cfg(not(windows))]
mod win32 {
    use super::*;

    pub fn write_local_log(_rendered: &str, _severity: i32) -> bool {
        true
    }

    pub fn local_datetime_and_bias() -> (u16, u16, u16, u16, u16, u16, i32) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let days = (secs / 86400) as i64;
        let rem = secs % 86400;
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        (
            y as u16,
            m as u16,
            d as u16,
            (rem / 3600) as u16,
            ((rem % 3600) / 60) as u16,
            (rem % 60) as u16,
            0,
        )
    }
}

fn rfc3164_timestamp() -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (_, m, d, hh, mm, ss, _) = win32::local_datetime_and_bias();
    let mon = MONTHS.get((m.saturating_sub(1)) as usize).unwrap_or(&"Jan");
    format!("{mon} {d:2} {hh:02}:{mm:02}:{ss:02}")
}

fn rfc5424_timestamp() -> String {
    let (y, m, d, hh, mm, ss, bias) = win32::local_datetime_and_bias();
    let sign = if bias < 0 { '-' } else { '+' };
    let abs_b = bias.abs();
    format!(
        "{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}{sign}{:02}:{:02}",
        abs_b / 60,
        abs_b % 60
    )
}

fn send_remote(
    ctx: &Ctx,
    server: &str,
    port: &str,
    use_tcp: bool,
    octet_count: bool,
    wire: &str,
) -> Result<(), String> {
    let resolved_port = if port == "syslog" { "514" } else { port };
    let addr_str = format!("{server}:{resolved_port}");
    let resolve_failed = || {
        tr!(
            ctx,
            "command.logger.error.resolve_failed",
            "failed to resolve name {server} port {port}",
            server = server,
            port = resolved_port
        )
    };
    let connect_failed = || {
        tr!(
            ctx,
            "command.logger.error.connect_failed",
            "failed to connect to {server} port {port}",
            server = server,
            port = resolved_port
        )
    };
    let mut addrs = addr_str.to_socket_addrs().map_err(|_| resolve_failed())?;
    let Some(addr) = addrs.next() else {
        return Err(resolve_failed());
    };
    if use_tcp {
        let mut stream = TcpStream::connect(addr).map_err(|_| connect_failed())?;
        let framed = if octet_count {
            format!("{} {wire}", wire.len())
        } else {
            format!("{wire}\n")
        };
        stream
            .write_all(framed.as_bytes())
            .map_err(|_| connect_failed())?;
    } else {
        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|_| connect_failed())?;
        sock.send_to(wire.as_bytes(), addr)
            .map_err(|_| connect_failed())?;
    }
    Ok(())
}

struct Entry {
    text: String,
    priority: i32,
}

fn collect_stream_entries(
    data: &str,
    default_pri: i32,
    prio_prefix: bool,
    skip_empty: bool,
    entries: &mut Vec<Entry>,
) {
    for raw_line in data.lines() {
        let mut line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let mut priority = default_pri;
        if prio_prefix && line.len() > 2 && line.starts_with('<') {
            if let Some(close) = line.find('>') {
                if close <= 5 {
                    if let Some(pri) = parse_small_int(&line[1..close], 191) {
                        // util-linux logger_stdin: a bare severity inherits
                        // the configured facility, never the previous line's.
                        priority = if pri < 8 {
                            (default_pri & !7) | pri
                        } else {
                            pri
                        };
                        line = &line[close + 1..];
                    }
                }
            }
        }
        if skip_empty && line.is_empty() {
            continue;
        }
        entries.push(Entry {
            text: line.to_string(),
            priority,
        });
    }
}

pub fn logger_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("logger", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{LOGGER_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) || p.has("version") {
        write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("logger", "WinuxCmd")
        )?;
        return Ok(0);
    }

    if p.has("socket") {
        writeln!(
            io.stderr,
            "logger: {}",
            tr!(
                ctx,
                "command.logger.error.unix_sockets_unsupported",
                "unix sockets are not supported on Windows"
            )
        )?;
        return Ok(1);
    }
    if p.has("journald") {
        writeln!(
            io.stderr,
            "logger: {}",
            tr!(
                ctx,
                "command.logger.error.journald_unsupported",
                "--journald is not supported on Windows"
            )
        )?;
        return Ok(1);
    }

    let stderr_too = p.has("stderr");
    let include_pid = p.has("id");
    let skip_empty = p.has("skip-empty");
    let no_act = p.has("no-act");
    let prio_prefix = p.has("prio-prefix");
    let rfc5424 = p.has("rfc5424");
    let rfc3164 = p.has("rfc3164");
    let octet_count = p.has("octet-count");
    let msgid = p.value_of("msgid").unwrap_or("").to_string();
    if msgid.contains(' ') {
        writeln!(io.stderr, "logger: --msgid cannot contain space")?;
        return Ok(1);
    }
    let use_tcp = p.has("tcp");

    let mut socket_errors = no_act || stderr_too;
    if let Some(mode) = p.value_of("socket-errors") {
        match mode {
            "on" => socket_errors = true,
            "off" => socket_errors = false,
            "auto" => {}
            _ => {
                writeln!(
                    io.stderr,
                    "logger: {}",
                    tr!(
                        ctx,
                        "command.logger.error.socket_errors_invalid",
                        "invalid argument: {value}: using automatic errors",
                        value = mode
                    )
                )?;
            }
        }
    }

    let mut elements: Vec<(String, Vec<String>)> = Vec::new();
    for (k, v) in &p.values {
        if k == "sd-id" {
            if elements.iter().any(|(id, _)| id == v) {
                writeln!(
                    io.stderr,
                    "logger: {}",
                    tr!(
                        ctx,
                        "command.logger.error.sd_id_not_unique",
                        "structured data ID '{id}' is not unique",
                        id = v
                    )
                )?;
                return Ok(1);
            }
            elements.push((v.clone(), Vec::new()));
        } else if k == "sd-param" {
            if let Some(last) = elements.last_mut() {
                last.1.push(v.clone());
            } else {
                writeln!(
                    io.stderr,
                    "logger: {}",
                    tr!(
                        ctx,
                        "command.logger.error.sd_param_without_id",
                        "--sd-id was not specified for --sd-param {param}",
                        param = v
                    )
                )?;
                return Ok(1);
            }
        }
    }
    let mut structured_data = String::new();
    for (id, params) in &elements {
        structured_data.push('[');
        structured_data.push_str(id);
        for param in params {
            structured_data.push(' ');
            structured_data.push_str(param);
        }
        structured_data.push(']');
    }

    let file = p.value_of("file").unwrap_or("").to_string();
    let server = p.value_of("server").unwrap_or("").to_string();
    let port = p.value_of("port").unwrap_or("514").to_string();

    let default_tag = win32_env_get(ctx.env, "USERNAME")
        .or_else(|| win32_env_get(ctx.env, "USER"))
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "logger".to_string());
    let tag = p
        .value_of("tag")
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_tag)
        .to_string();

    let priority_text = p.value_of("priority").unwrap_or("user.notice");
    let default_pri = match parse_priority(ctx, priority_text) {
        Ok(v) => v,
        Err(e) => {
            writeln!(io.stderr, "logger: {e}")?;
            return Ok(1);
        }
    };

    let mut max_size = 1024usize;
    if let Some(size_text) = p.value_of("size") {
        if !size_text.is_empty() {
            let parsed = if let Some(sz) = parse_small_int(size_text, 1 << 24) {
                Some(sz as usize)
            } else if size_text.len() > 1 {
                let (head, tail) = size_text.split_at(size_text.len() - 1);
                let shift = match tail {
                    "K" => Some(10),
                    "M" => Some(20),
                    "G" => Some(30),
                    _ => None,
                };
                shift.and_then(|sh| parse_small_int(head, 1 << 24).map(|b| (b as usize) << sh))
            } else {
                None
            };
            if let Some(sz) = parsed {
                max_size = sz;
            } else {
                writeln!(
                    io.stderr,
                    "logger: {}",
                    tr!(
                        ctx,
                        "command.logger.error.parse_size",
                        "failed to parse size: '{value}'",
                        value = size_text
                    )
                )?;
                return Ok(1);
            }
        }
    }

    let mut entries = Vec::new();
    let msg: String = p
        .positionals
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    if !msg.is_empty() {
        if !file.is_empty() {
            writeln!(
                io.stderr,
                "logger: --file <file> and <message> are mutually exclusive, message is ignored"
            )?;
        }
        entries.push(Entry {
            text: msg,
            priority: default_pri,
        });
    } else if !file.is_empty() {
        match fsutil::read_operand_all(ctx, &file) {
            Ok(bytes) => {
                let data = String::from_utf8_lossy(&bytes);
                collect_stream_entries(&data, default_pri, prio_prefix, skip_empty, &mut entries);
            }
            Err(e) => {
                writeln!(
                    io.stderr,
                    "logger: {}",
                    tr!(
                        ctx,
                        "command.logger.error.open_file",
                        "{file}: {reason}",
                        file = file,
                        reason = fsutil::reason(&e)
                    )
                )?;
                return Ok(1);
            }
        }
    } else {
        let mut raw = Vec::new();
        io.stdin.read_to_end(&mut raw)?;
        let data = String::from_utf8_lossy(&raw);
        collect_stream_entries(&data, default_pri, prio_prefix, skip_empty, &mut entries);
    }

    let pid = std::process::id().to_string();
    let display_tag = if include_pid {
        format!("{tag}[{pid}]")
    } else {
        tag.clone()
    };
    let hostname = win32_env_get(ctx.env, "COMPUTERNAME")
        .or_else(|| win32_env_get(ctx.env, "HOSTNAME"))
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".to_string());
    let remote = !server.is_empty();

    let mut status = 0;
    for entry in &entries {
        let text = if entry.text.len() > max_size {
            let mut end = max_size;
            while end > 0 && !entry.text.is_char_boundary(end) {
                end -= 1;
            }
            &entry.text[..end]
        } else {
            entry.text.as_str()
        };
        let rendered = format!("{display_tag}: {text}");
        if !no_act {
            if remote {
                let wire = if rfc5424 || !rfc3164 {
                    format!(
                        "<{}>1 {} {} {} {} {} {} {}",
                        entry.priority,
                        rfc5424_timestamp(),
                        hostname,
                        tag,
                        if include_pid { pid.as_str() } else { "-" },
                        if msgid.is_empty() {
                            "-"
                        } else {
                            msgid.as_str()
                        },
                        if structured_data.is_empty() {
                            "-"
                        } else {
                            structured_data.as_str()
                        },
                        text
                    )
                } else {
                    format!(
                        "<{}>{} {} {}: {}",
                        entry.priority,
                        rfc3164_timestamp(),
                        hostname,
                        display_tag,
                        text
                    )
                };
                if let Err(e) = send_remote(ctx, &server, &port, use_tcp, octet_count, &wire) {
                    writeln!(io.stderr, "logger: {e}")?;
                    status = 1;
                    break;
                }
            } else if !win32::write_local_log(&rendered, entry.priority & 7) && socket_errors {
                status = 1;
            }
        }
        if stderr_too {
            writeln!(io.stderr, "{rendered}")?;
        }
    }

    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn prefix_without_a_facility_inherits_the_configured_facility() {
        let mut entries = Vec::new();
        let local3_info = (19 << 3) | 6;
        collect_stream_entries(
            "<3>alpha\n<11>beta\n<0>gamma\n<7>delta\n<191>end\n<192>invalid\n",
            local3_info,
            true,
            false,
            &mut entries,
        );
        let actual: Vec<_> = entries
            .iter()
            .map(|e| (e.priority, e.text.as_str()))
            .collect();
        assert_eq!(
            actual,
            [
                (155, "alpha"),
                (11, "beta"),
                (152, "gamma"),
                (159, "delta"),
                (191, "end"),
                (158, "<192>invalid"),
            ]
        );
    }

    #[test]
    fn logger_no_act_stderr() {
        let sb = ScratchCtx::new("logger");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = logger_cmd(
            &os(&["--no-act", "-s", "-t", "mytag", "hello", "world"]),
            &mut io,
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(h.err(), "mytag: hello world\n");
    }

    #[test]
    fn logger_invalid_priority() {
        let sb = ScratchCtx::new("logger");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = logger_cmd(&os(&["-p", "badfac.info", "msg"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(h.err().contains("unknown facility name: badfac"));
    }

    #[test]
    fn logger_pencode_parity_1960() {
        let sb = ScratchCtx::new("logger_pencode");
        let ctx = sb.ctx();
        // Case-insensitive facility & severity
        assert_eq!(parse_priority(&ctx, "USER.ERR").unwrap(), 11);
        // kern / 0 remaps to user (1)
        assert_eq!(parse_priority(&ctx, "kern.err").unwrap(), 11);
        assert_eq!(parse_priority(&ctx, "0.err").unwrap(), 11);
        // Bare 0..=7 is level under user; >7 rejected
        assert_eq!(parse_priority(&ctx, "3").unwrap(), 11);
        let err10 = parse_priority(&ctx, "10").unwrap_err();
        assert!(err10.contains("unknown priority name: 10"), "{err10}");
        // Split at first '.'
        let err_dot = parse_priority(&ctx, "user.err.foo").unwrap_err();
        assert!(
            err_dot.contains("unknown priority name: err.foo"),
            "{err_dot}"
        );
    }

    #[test]
    fn logger_msgid_file_size_octet_1960() {
        let sb = ScratchCtx::new("logger_1960");
        let ctx = sb.ctx();

        // --msgid with space rejected
        let mut h = MemIo::new("");
        let rc = logger_cmd(
            &os(&["--no-act", "-s", "--msgid", "bad id", "hello"]),
            &mut h.split(),
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 1);
        assert_eq!(h.err(), "logger: --msgid cannot contain space\n");

        // --octet-count accepted, --octet-counting rejected
        let mut h = MemIo::new("");
        let rc = logger_cmd(
            &os(&["--no-act", "-s", "-t", "tg", "--octet-count", "hi"]),
            &mut h.split(),
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 0);
        let mut h = MemIo::new("");
        let rc = logger_cmd(
            &os(&["--no-act", "-s", "--octet-counting", "hi"]),
            &mut h.split(),
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 1);

        // -S 0 truncates to empty message
        let mut h = MemIo::new("");
        let rc = logger_cmd(
            &os(&["--no-act", "-s", "-t", "tg", "-S", "0", "hello"]),
            &mut h.split(),
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(h.err(), "tg: \n");

        // -f + message warns
        let mut h = MemIo::new("");
        let rc = logger_cmd(
            &os(&["--no-act", "-s", "-t", "tg", "-f", "unused.txt", "hello"]),
            &mut h.split(),
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert!(
            h.err().contains(
                "logger: --file <file> and <message> are mutually exclusive, message is ignored"
            ),
            "{}",
            h.err()
        );
    }
}
