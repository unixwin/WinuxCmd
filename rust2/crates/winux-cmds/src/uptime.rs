//! `uptime` — procps-ng 4.0.4 uptime semantics on Windows, ported for
//! WinuxCmd 2.0 (#1488).
//!
//! Oracle: procps-ng 4.0.4 (`src/uptime.c` + `library/uptime.c`), probed
//! through the WSL Ubuntu 24.04 `/usr/bin/uptime` binary.
//!
//! Uses `GetTickCount64`, `GetLocalTime`, `GetSystemTimeAsFileTime`, and
//! `WTSEnumerateSessionsW` on Windows (with `/proc/uptime` / `SystemTime`
//! fallback on non-Windows hosts), explicit `Io`/`Ctx`, and zero globals.
//!
//! Oracle behaviours encoded here (probed 2026-11-30; the `-p` formatter was
//! additionally diffed against the verbatim `library/uptime.c` of v4.0.4
//! compiled with a settable uptime — 200 001 consecutive values identical):
//! * `-p`/`--pretty` decomposes by *strictly greater than* thresholds
//!   (`> 60*60`, `> 60*60*24`, …), so values on a boundary stay in the
//!   smaller unit: 3600 s prints `up 60 minutes`, 86400 s prints
//!   `up 24 hours, 0 minutes`, 604800 s prints `up 7 days, 0 minutes`.
//! * The minutes component is emitted when `minutes > 0 || remainder < 60`.
//!   At exactly 60 s the minutes branch is skipped and the remainder is
//!   still 60, so procps prints the bare `up ` — kept for parity
//!   (upstream's 78e5614 "avoid bare 'up '" change disagreed with the C).
//! * `-s`/`--since` acts the moment getopt reaches it and returns, so
//!   `-p -s`, `-s -p`, `-ps`, `-sV` and `-spV` all print the boot time,
//!   while `-Vs`, `-Vp` and `-Vh` print the version and `-hp`, `-ph`, `-hV`
//!   print help. Only `-p` merely accumulates state.
//! * GNU option permutation: options may follow operands, `--` ends
//!   options, long options accept unambiguous prefixes (`--pre`, `--si`,
//!   `--he`), and `--pretty=1` reports getopt_long's `option '--pretty'
//!   doesn't allow an argument`.
//! * The default line keeps the fixed `  load average: ` separator and uses
//!   `users > 1 ? "users" : "user"`, so zero users reads `0 user`.
//! * Diagnostics print `uptime: <msg>` then the usage body with no
//!   `Try 'uptime --help'` hint; a stray operand prints the body alone
//!   (procps `optind != argc`). Help and usage both start with a blank line.
//!
//! Platform deviation: Windows has no load average, so the three slots are
//! reported as `N/A`; the default line differs from GNU only there (and in
//! the values themselves, which are clock-dependent).

use std::ffi::OsString;

use crate::argopt;
use winux_core::{CmdResult, Ctx, Io};

// `uptime --help` / usage-on-stderr body verbatim from the procps-ng 4.0.4
// oracle (probed via `uptime --help` and `uptime -Z 2>&1` under WSL
// Ubuntu 24.04 2026-11-30; the error path is the same body, no `Try …`
// hint). GNU emits a leading blank line before `Usage:` in both cases
// (`od -c` of `uptime --help` starts `\n U s a g e`).
const UPTIME_HELP: &str = "\
\nUsage:
 uptime [options]

Options:
 -p, --pretty   show uptime in pretty format
 -h, --help     display this help and exit
 -s, --since    system up since
 -V, --version  output version information and exit

For more details see uptime(1).
";

const UPTIME_VERSION: &str = "uptime from procps-ng 4.0.4\n";

const D: i64 = 60 * 60 * 24;

/// procps `procps_uptime_sprint_short()`: `-p` / `--pretty`.
fn format_pretty_uptime(uptime_secs: u64) -> String {
    let mut rem = uptime_secs as i64;

    // procps guards each unit with a strict `>`, so a remainder that is an
    // exact multiple of a unit falls through to the next smaller one.
    let mut take = |unit: i64| -> i64 {
        if rem > unit {
            let value = rem / unit;
            rem -= value * unit;
            value
        } else {
            0
        }
    };

    let decades = take(D * 365 * 10);
    let years = take(D * 365);
    let weeks = take(D * 7);
    let days = take(D);
    let hours = take(60 * 60);
    let minutes = take(60);

    let mut result = String::from("up ");
    let mut comma = false;
    let mut append = |value: i64, singular: &str, plural: &str| {
        if value == 0 {
            return;
        }
        if comma {
            result.push_str(", ");
        }
        result.push_str(&value.to_string());
        result.push(' ');
        result.push_str(if value > 1 { plural } else { singular });
        comma = true;
    };

    append(decades, "decade", "decades");
    append(years, "year", "years");
    append(weeks, "week", "weeks");
    append(days, "day", "days");
    append(hours, "hour", "hours");
    // procps: `if (upminutes || (!upminutes && uptime_secs < 60))` evaluated
    // on the *original* seconds. Exactly 60 s skips the minutes branch and
    // leaves the original at 60, so nothing is emitted and the result is the
    // bare `up ` (procps quirk, reproduced for parity).
    if minutes > 0 || rem < 60 {
        if comma {
            result.push_str(", ");
        }
        result.push_str(&minutes.to_string());
        result.push_str(if minutes != 1 { " minutes" } else { " minute" });
    }
    result
}

/// procps `procps_uptime_sprint()`: the default one-line report.
///
/// `load` carries the three load averages as `None` where the platform has
/// no honest value (procps prints `%.2f`; Windows fills `N/A`).
fn format_default_line(
    uptime_secs: u64,
    users: usize,
    now_hms: &str,
    load: [Option<f64>; 3],
) -> String {
    let days = (uptime_secs / (60 * 60 * 24)) as i64;
    let hours = ((uptime_secs / (60 * 60)) % 24) as i64;
    let minutes = ((uptime_secs / 60) % 60) as i64;

    let mut line = format!(" {now_hms} up ");
    if days > 0 {
        line.push_str(&format!(
            "{days} {}, ",
            if days > 1 { "days" } else { "day" }
        ));
    }
    if hours > 0 {
        line.push_str(&format!("{hours:2}:{minutes:02}, "));
    } else {
        line.push_str(&format!("{minutes} min, "));
    }
    // procps: `users > 1 ? "users" : "user"` — 0 is singular too.
    let user_word = if users > 1 { "users" } else { "user" };
    line.push_str(&format!("{users:2} {user_word},  load average: "));
    let parts: Vec<String> = load
        .iter()
        .map(|l| match l {
            Some(v) => format!("{v:.2}"),
            None => "N/A".to_owned(),
        })
        .collect();
    line.push_str(&parts.join(", "));
    line
}

#[cfg(windows)]
mod sys {
    #[repr(C)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[repr(C)]
    struct FileTimeWin {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct WtsSessionInfoW {
        session_id: u32,
        winstation_name: *mut u16,
        state: i32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
        fn GetLocalTime(lpSystemTime: *mut SystemTimeWin);
        fn GetSystemTimeAsFileTime(lpSystemTimeAsFileTime: *mut FileTimeWin);
        fn FileTimeToLocalFileTime(
            lpFileTime: *const FileTimeWin,
            lpLocalFileTime: *mut FileTimeWin,
        ) -> i32;
        fn FileTimeToSystemTime(
            lpFileTime: *const FileTimeWin,
            lpSystemTime: *mut SystemTimeWin,
        ) -> i32;
    }

    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSEnumerateSessionsW(
            server: isize,
            reserved: u32,
            version: u32,
            sessions: *mut *mut WtsSessionInfoW,
            count: *mut u32,
        ) -> i32;
        fn WTSQuerySessionInformationW(
            server: isize,
            session_id: u32,
            class: u32,
            buffer: *mut *mut u16,
            bytes: *mut u32,
        ) -> i32;
        fn WTSFreeMemory(memory: *mut u8);
    }

    pub fn uptime_seconds() -> u64 {
        unsafe { GetTickCount64() / 1000 }
    }

    /// Load averages: Windows has no `/proc/loadavg` equivalent, and the
    /// product has always reported `N/A` here (documented deviation).
    pub fn load_averages() -> [Option<f64>; 3] {
        [None, None, None]
    }

    pub fn now_hms() -> String {
        let mut st = SystemTimeWin {
            year: 1970,
            month: 1,
            day_of_week: 0,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe {
            GetLocalTime(&mut st);
        }
        format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
    }

    pub fn boot_since_ymd_hms(uptime_secs: u64) -> String {
        let mut ft = FileTimeWin { low: 0, high: 0 };
        unsafe {
            GetSystemTimeAsFileTime(&mut ft);
        }
        let now_100ns = ((ft.high as u64) << 32) | (ft.low as u64);
        let boot_100ns = now_100ns.saturating_sub(uptime_secs.saturating_mul(10_000_000));
        let boot_ft = FileTimeWin {
            low: (boot_100ns & 0xFFFF_FFFF) as u32,
            high: (boot_100ns >> 32) as u32,
        };
        let mut local_ft = FileTimeWin { low: 0, high: 0 };
        let mut st = SystemTimeWin {
            year: 1970,
            month: 1,
            day_of_week: 0,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe {
            if FileTimeToLocalFileTime(&boot_ft, &mut local_ft) != 0 {
                FileTimeToSystemTime(&local_ft, &mut st);
            }
        }
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            st.year, st.month, st.day, st.hour, st.minute, st.second
        )
    }

    pub fn logged_in_users() -> usize {
        const WTS_ACTIVE: i32 = 0;
        const WTS_USER_NAME: u32 = 5;
        let mut sessions: *mut WtsSessionInfoW = std::ptr::null_mut();
        let mut count: u32 = 0;
        let ok = unsafe { WTSEnumerateSessionsW(0isize, 0, 1, &mut sessions, &mut count) };
        if ok == 0 || sessions.is_null() {
            return 1;
        }
        let mut users = 0usize;
        for idx in 0..(count as usize) {
            let sess = unsafe { &*sessions.add(idx) };
            if sess.state != WTS_ACTIVE {
                continue;
            }
            let mut buf: *mut u16 = std::ptr::null_mut();
            let mut bytes: u32 = 0;
            let qok = unsafe {
                WTSQuerySessionInformationW(
                    0isize,
                    sess.session_id,
                    WTS_USER_NAME,
                    &mut buf,
                    &mut bytes,
                )
            };
            if qok != 0 && !buf.is_null() && bytes > 2 && unsafe { *buf } != 0 {
                users += 1;
            }
            if !buf.is_null() {
                unsafe {
                    WTSFreeMemory(buf as *mut u8);
                }
            }
        }
        unsafe {
            WTSFreeMemory(sessions as *mut u8);
        }
        users
    }
}

#[cfg(not(windows))]
mod sys {
    fn proc_uptime() -> Option<(u64, u64)> {
        let text = std::fs::read_to_string("/proc/uptime").ok()?;
        let mut it = text.split_whitespace();
        let up = it.next()?.split('.').next()?.parse::<u64>().ok()?;
        let idle = it
            .next()
            .and_then(|v| v.split('.').next())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        Some((up, idle))
    }

    pub fn uptime_seconds() -> u64 {
        proc_uptime().map(|(up, _)| up).unwrap_or(0)
    }

    /// `/proc/loadavg` fields 1..=3, exposed as a value only when the file
    /// parses (procps reports the raw `%.2f` of the same numbers).
    pub fn load_averages() -> [Option<f64>; 3] {
        let text = match std::fs::read_to_string("/proc/loadavg") {
            Ok(t) => t,
            Err(_) => return [None, None, None],
        };
        let mut it = text.split_whitespace().map(|f| f.parse::<f64>().ok());
        [
            it.next().flatten(),
            it.next().flatten(),
            it.next().flatten(),
        ]
    }

    fn civil_from_unix(secs: u64) -> (i32, u32, u32, u32, u32, u32) {
        let day_secs = (secs % 86_400) as u32;
        let hour = day_secs / 3600;
        let min = (day_secs % 3600) / 60;
        let sec = day_secs % 60;
        let z = (secs / 86_400) as i64 + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
        (year, m as u32, d as u32, hour, min, sec)
    }

    pub fn now_hms() -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let (_, _, _, h, m, s) = civil_from_unix(secs);
        format!("{h:02}:{m:02}:{s:02}")
    }

    pub fn boot_since_ymd_hms(uptime_secs: u64) -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .saturating_sub(uptime_secs);
        let (y, mo, d, h, m, s) = civil_from_unix(secs);
        format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}")
    }

    pub fn logged_in_users() -> usize {
        1
    }
}

/// procps `usage(stderr)` — GNU-style diagnostics would add a try-help line
/// procps never prints, so the error is written here and the body follows.
/// `msg` is `None` for the bare `usage(stderr)` the extra-operand path uses
/// (GNU prints the body alone, no `uptime: extra operand …` line).
fn usage_on_stderr(io: &mut Io, msg: Option<&str>) -> CmdResult {
    if let Some(msg) = msg {
        // UPTIME_HELP already opens with the blank line GNU prints between
        // the diagnostic and `Usage:`.
        writeln!(io.stderr, "uptime: {msg}")?;
    }
    io.stderr.write_all(UPTIME_HELP.as_bytes())?;
    Ok(1)
}

/// Resolve a `--long` token against the procps table, honouring GNU
/// unambiguous-prefix matching (`--pre`, `--si`, `--he`, `--vers`).
///
/// `Err(canonical)` means the option exists but was given `=value`; procps
/// (getopt_long) then reports `option '--name' doesn't allow an argument`.
fn match_long(token: &str) -> Result<Option<&'static str>, &'static str> {
    const LONGS: [&str; 4] = ["pretty", "help", "since", "version"];
    let name = token.trim_start_matches('-');
    let (needle, has_value) = match name.split_once('=') {
        Some((n, _)) => (n, true),
        None => (name, false),
    };
    let found = match LONGS.iter().find(|l| **l == needle) {
        Some(exact) => Some(*exact),
        None => {
            let hits: Vec<&&str> = LONGS.iter().filter(|l| l.starts_with(needle)).collect();
            if hits.len() == 1 {
                Some(*hits[0])
            } else {
                None
            }
        }
    };
    match found {
        Some(name) if has_value => Err(name),
        other => Ok(other),
    }
}

pub fn uptime_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut pretty = false;
    let mut operands: Vec<String> = Vec::new();
    let mut no_more_opts = false;

    // getopt_long over the full argv. GNU permutes (options may follow
    // operands), and procps *acts at once* on -s/-h/-V: the `'s'` case prints
    // the boot time and returns before later options are read, so `-spV`,
    // `-sV` and `-s -p` all print "since", while `-Vs` prints the version.
    for a in args {
        let s = a.to_string_lossy();
        if no_more_opts {
            operands.push(s.into_owned());
            continue;
        }
        if s == "--" {
            no_more_opts = true;
            continue;
        }
        if let Some(rest) = s.strip_prefix("--") {
            match match_long(rest) {
                Ok(Some("help")) => {
                    io.stdout.write_all(UPTIME_HELP.as_bytes())?;
                    return Ok(0);
                }
                Ok(Some("version")) => {
                    io.stdout.write_all(UPTIME_VERSION.as_bytes())?;
                    return Ok(0);
                }
                Ok(Some("pretty")) => pretty = true,
                Ok(Some("since")) => {
                    let secs = sys::uptime_seconds();
                    writeln!(io.stdout, "{}", sys::boot_since_ymd_hms(secs))?;
                    return Ok(0);
                }
                Err(name) => {
                    // getopt_long: `option '--pretty' doesn't allow an argument`
                    let msg = argopt::option_no_argument(ctx, &format!("--{name}"));
                    return usage_on_stderr(io, Some(&msg));
                }
                Ok(_) => {
                    let msg = argopt::unrecognized_option(ctx, &s);
                    return usage_on_stderr(io, Some(&msg));
                }
            }
            continue;
        }
        if s.starts_with('-') && s.len() > 1 {
            for ch in s[1..].chars() {
                match ch {
                    'p' => pretty = true,
                    's' => {
                        let secs = sys::uptime_seconds();
                        writeln!(io.stdout, "{}", sys::boot_since_ymd_hms(secs))?;
                        return Ok(0);
                    }
                    'h' => {
                        io.stdout.write_all(UPTIME_HELP.as_bytes())?;
                        return Ok(0);
                    }
                    'V' => {
                        io.stdout.write_all(UPTIME_VERSION.as_bytes())?;
                        return Ok(0);
                    }
                    other => {
                        let msg = argopt::invalid_option(ctx, &other.to_string());
                        return usage_on_stderr(io, Some(&msg));
                    }
                }
            }
            continue;
        }
        operands.push(s.into_owned());
    }

    // procps: `if (optind != argc) usage(stderr);` — the body alone, without
    // a `uptime: extra operand` line.
    if !operands.is_empty() {
        return usage_on_stderr(io, None);
    }

    let uptime_secs = sys::uptime_seconds();
    if pretty {
        writeln!(io.stdout, "{}", format_pretty_uptime(uptime_secs))?;
    } else {
        let users = sys::logged_in_users();
        let now_hms = sys::now_hms();
        writeln!(
            io.stdout,
            "{}",
            format_default_line(uptime_secs, users, &now_hms, sys::load_averages())
        )?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn pretty_matches_procps_thresholds() {
        // Values below verified against the verbatim procps-ng 4.0.4
        // `library/uptime.c` (`procps_uptime_sprint_short`) compiled with a
        // settable uptime stub — see `oracle_short.c` in the lane evidence.
        assert_eq!(format_pretty_uptime(0), "up 0 minutes");
        assert_eq!(format_pretty_uptime(30), "up 0 minutes");
        assert_eq!(format_pretty_uptime(59), "up 0 minutes");
        // Exactly 60 s: the minutes branch is skipped (`60 > 60` false) and the
        // guard reads the untouched original, so procps prints bare `up `.
        assert_eq!(format_pretty_uptime(60), "up ");
        assert_eq!(format_pretty_uptime(61), "up 1 minute");
        assert_eq!(format_pretty_uptime(119), "up 1 minute");
        assert_eq!(format_pretty_uptime(120), "up 2 minutes");
        assert_eq!(format_pretty_uptime(3599), "up 59 minutes");
        // An exact hour stays in minutes: `3600 > 3600` is false.
        assert_eq!(format_pretty_uptime(3600), "up 60 minutes");
        assert_eq!(format_pretty_uptime(3601), "up 1 hour, 0 minutes");
        assert_eq!(format_pretty_uptime(3660), "up 1 hour");
        assert_eq!(format_pretty_uptime(3661), "up 1 hour, 1 minute");
        assert_eq!(format_pretty_uptime(7200), "up 2 hours, 0 minutes");
        assert_eq!(format_pretty_uptime(86399), "up 23 hours, 59 minutes");
        assert_eq!(format_pretty_uptime(86400), "up 24 hours, 0 minutes");
        assert_eq!(format_pretty_uptime(86401), "up 1 day, 0 minutes");
        assert_eq!(format_pretty_uptime(604800), "up 7 days, 0 minutes");
        assert_eq!(format_pretty_uptime(604801), "up 1 week, 0 minutes");
        assert_eq!(
            format_pretty_uptime(31536000),
            "up 52 weeks, 24 hours, 0 minutes"
        );
        assert_eq!(format_pretty_uptime(31536001), "up 1 year, 0 minutes");
        assert_eq!(format_pretty_uptime(315360000), "up 10 years, 0 minutes");
        assert_eq!(format_pretty_uptime(315360001), "up 1 decade, 0 minutes");
    }

    #[test]
    fn default_line_matches_procps_layout() {
        assert_eq!(
            format_default_line(2 * 86_400 + 30 * 60, 1, "12:34:56", [None, None, None]),
            " 12:34:56 up 2 days, 30 min,  1 user,  load average: N/A, N/A, N/A"
        );
        assert_eq!(
            format_default_line(
                2 * 3600 + 5 * 60,
                3,
                "01:02:03",
                [Some(0.5), Some(1.25), Some(2.0)]
            ),
            " 01:02:03 up  2:05,  3 users,  load average: 0.50, 1.25, 2.00"
        );
        // procps: `users > 1 ? "users" : "user"` — zero is singular.
        assert_eq!(
            format_default_line(45, 0, "00:00:00", [None, None, None]),
            " 00:00:00 up 0 min,  0 user,  load average: N/A, N/A, N/A"
        );
        // One hour exactly uses the H:MM form, not "60 min".
        assert_eq!(
            format_default_line(3600, 2, "06:07:08", [None, None, None]),
            " 06:07:08 up  1:00,  2 users,  load average: N/A, N/A, N/A"
        );
    }

    #[test]
    fn long_option_prefixes() {
        assert_eq!(match_long("pretty"), Ok(Some("pretty")));
        assert_eq!(match_long("pre"), Ok(Some("pretty")));
        assert_eq!(match_long("si"), Ok(Some("since")));
        assert_eq!(match_long("he"), Ok(Some("help")));
        assert_eq!(match_long("vers"), Ok(Some("version")));
        // `p` is an unambiguous prefix of `pretty` only.
        assert_eq!(match_long("p"), Ok(Some("pretty")));
        assert_eq!(match_long("bogus"), Ok(None));
        // A value is rejected with the canonical long name, as getopt_long
        // reports it (`option '--pretty' doesn't allow an argument`).
        assert_eq!(match_long("pretty=1"), Err("pretty"));
        assert_eq!(match_long("si=1"), Err("since"));
        assert_eq!(match_long("help=1"), Err("help"));
    }

    #[test]
    fn since_acts_when_getopt_reaches_it() {
        let sc = ScratchCtx::new("uptime-test");
        let ctx = sc.ctx();
        // procps returns from the 's' case immediately, so any -s reached
        // before -h/-V prints the boot timestamp; -Vs is the version.
        for argv in [
            vec!["-p", "-s"],
            vec!["-s", "-p"],
            vec!["-ps"],
            vec!["-sp"],
            vec!["--pre", "--si"],
            vec!["-sV"],
            vec!["-spV"],
            vec!["-psV"],
        ] {
            let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let mut io = MemIo::new("");
            let rc = uptime_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            let out = io.out();
            assert!(!out.starts_with("up "), "{argv:?} printed pretty: {out}");
            assert_eq!(out.trim().len(), 19, "{argv:?}: {out}");
        }
        for argv in [vec!["-Vs"], vec!["-Vp"], vec!["-Vh"]] {
            let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let mut io = MemIo::new("");
            let rc = uptime_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), UPTIME_VERSION, "{argv:?}");
        }
        for argv in [vec!["-hp"], vec!["-ph"], vec!["-hV"]] {
            let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let mut io = MemIo::new("");
            let rc = uptime_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), UPTIME_HELP, "{argv:?}");
        }
    }

    #[test]
    fn error_and_help_paths() {
        let sc = ScratchCtx::new("uptime-test-err");
        let ctx = sc.ctx();

        let mut io = MemIo::new("");
        let rc = uptime_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().contains("  load average: "));

        let mut io_p = MemIo::new("");
        let rc = uptime_cmd(&[OsString::from("-p")], &mut io_p.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(io_p.out().starts_with("up "));

        for argv in [vec!["-Z"], vec!["--bogus"], vec!["foo"], vec!["--", "foo"]] {
            let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let mut io = MemIo::new("");
            let rc = uptime_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 1, "{argv:?}");
            assert!(io.out().is_empty(), "{argv:?} wrote stdout");
            let err = io.err();
            // procps usage(stderr): body repeated on stderr, no try-help.
            assert!(
                err.contains("\nUsage:\n uptime [options]\n"),
                "{argv:?}: {err}"
            );
            assert!(err.contains("For more details see uptime(1)."), "{argv:?}");
            assert!(!err.contains("Try 'uptime --help'"), "{argv:?}: {err}");
            // A stray operand prints the body alone (procps `optind != argc`).
            if argv[0] == "foo" || argv[0] == "--" {
                assert_eq!(err, UPTIME_HELP, "{argv:?}");
            }
        }

        let mut io_h = MemIo::new("");
        let rc = uptime_cmd(&[OsString::from("--he")], &mut io_h.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io_h.out(), UPTIME_HELP);
        assert!(io_h.out().starts_with("\nUsage:\n uptime [options]\n"));

        // `--pretty=1` is the getopt_long "doesn't allow an argument" error.
        let mut io_noarg = MemIo::new("");
        let rc = uptime_cmd(&[OsString::from("--pretty=1")], &mut io_noarg.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        let err = io_noarg.err();
        assert!(
            err.starts_with("uptime: option '--pretty' doesn't allow an argument\n"),
            "{err}"
        );
        assert!(err.contains("\nUsage:\n uptime [options]\n"), "{err}");

        let mut io_v = MemIo::new("");
        let rc = uptime_cmd(&[OsString::from("--version")], &mut io_v.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io_v.out(), "uptime from procps-ng 4.0.4\n");
    }
}
