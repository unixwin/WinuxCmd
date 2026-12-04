//! `uptime` — procps uptime semantics on Windows.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('p'),
        long: "pretty",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "since",
        takes_value: false,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
];

const UPTIME_HELP_BODY: &str = r#"Usage:
 uptime [options]

Options:
 -p, --pretty   show uptime in pretty format
 -h, --help     display this help and exit
 -s, --since    system up since
 -V, --version  output version information and exit

For more details see uptime(1).
"#;

#[cfg(windows)]
mod imp {
    const WTS_ACTIVE: i32 = 0;
    const WTS_USER_NAME: u32 = 5;

    #[repr(C)]
    struct WtsSessionInfoW {
        session_id: u32,
        winstation_name: *mut u16,
        state: i32,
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

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct SystemTime {
        pub year: u16,
        pub month: u16,
        pub day_of_week: u16,
        pub day: u16,
        pub hour: u16,
        pub minute: u16,
        pub second: u16,
        pub milliseconds: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
        fn GetLocalTime(lp_system_time: *mut SystemTime);
        fn SystemTimeToFileTime(lp_system_time: *const SystemTime, lp_file_time: *mut FileTime) -> i32;
        fn FileTimeToSystemTime(lp_file_time: *const FileTime, lp_system_time: *mut SystemTime) -> i32;
    }

    pub fn uptime_secs() -> u64 {
        unsafe { GetTickCount64() / 1000 }
    }

    pub fn local_now_and_boot(uptime_s: u64) -> (SystemTime, SystemTime) {
        let mut now = SystemTime::default();
        unsafe { GetLocalTime(&mut now) };
        let mut ft = FileTime::default();
        if unsafe { SystemTimeToFileTime(&now, &mut ft) } == 0 {
            return (now, now);
        }
        let ticks = ((ft.high as u64) << 32) | (ft.low as u64);
        let delta = uptime_s.saturating_mul(10_000_000);
        let boot_ticks = ticks.saturating_sub(delta);
        let boot_ft = FileTime {
            low: (boot_ticks & 0xFFFF_FFFF) as u32,
            high: (boot_ticks >> 32) as u32,
        };
        let mut boot = SystemTime::default();
        if unsafe { FileTimeToSystemTime(&boot_ft, &mut boot) } == 0 {
            return (now, now);
        }
        (now, boot)
    }

    pub fn count_logged_in_users() -> usize {
        let mut sessions: *mut WtsSessionInfoW = std::ptr::null_mut();
        let mut count: u32 = 0;
        let ok = unsafe { WTSEnumerateSessionsW(0isize, 0, 1, &mut sessions, &mut count) };
        if ok == 0 || sessions.is_null() {
            return 1;
        }
        let mut users = 0usize;
        let slice = unsafe { std::slice::from_raw_parts(sessions, count as usize) };
        for s in slice {
            if s.state != WTS_ACTIVE {
                continue;
            }
            let mut buf: *mut u16 = std::ptr::null_mut();
            let mut bytes: u32 = 0;
            let qok = unsafe {
                WTSQuerySessionInformationW(0isize, s.session_id, WTS_USER_NAME, &mut buf, &mut bytes)
            };
            if qok != 0 && !buf.is_null() {
                if bytes > 2 && unsafe { *buf } != 0 {
                    users += 1;
                }
                unsafe { WTSFreeMemory(buf.cast::<u8>()) };
            }
        }
        unsafe { WTSFreeMemory(sessions.cast::<u8>()) };
        if users > 0 { users } else { 1 }
    }
}

#[cfg(not(windows))]
mod imp {
    #[derive(Clone, Copy, Default)]
    pub struct SystemTime {
        pub year: u16,
        pub month: u16,
        pub day: u16,
        pub hour: u16,
        pub minute: u16,
        pub second: u16,
    }

    pub fn uptime_secs() -> u64 {
        0
    }

    pub fn local_now_and_boot(_uptime_s: u64) -> (SystemTime, SystemTime) {
        let st = SystemTime {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        (st, st)
    }

    pub fn count_logged_in_users() -> usize {
        1
    }
}

fn format_pretty(uptime_secs: u64) -> String {
    let mut rem = uptime_secs;
    let original = uptime_secs;
    let mut take = |unit: u64| -> u64 {
        if rem >= unit {
            let v = rem / unit;
            rem -= v * unit;
            v
        } else {
            0
        }
    };
    let decades = take(60 * 60 * 24 * 365 * 10);
    let years = take(60 * 60 * 24 * 365);
    let weeks = take(60 * 60 * 24 * 7);
    let days = take(60 * 60 * 24);
    let hours = take(60 * 60);
    let minutes = take(60);

    let mut out = String::from("up ");
    let mut first = true;
    let mut append = |val: u64, singular: &str, plural: &str| {
        if val == 0 {
            return;
        }
        if !first {
            out.push_str(", ");
        }
        out.push_str(&format!("{val} {}", if val > 1 { plural } else { singular }));
        first = false;
    };
    append(decades, "decade", "decades");
    append(years, "year", "years");
    append(weeks, "week", "weeks");
    append(days, "day", "days");
    append(hours, "hour", "hours");
    if minutes > 0 || original < 60 {
        if !first {
            out.push_str(", ");
        }
        out.push_str(&format!(
            "{minutes} {}",
            if minutes != 1 { "minutes" } else { "minute" }
        ));
    }
    out
}

fn format_default_line(uptime_secs: u64, users: usize, now_text: &str) -> String {
    let days = uptime_secs / (60 * 60 * 24);
    let hours = (uptime_secs / (60 * 60)) % 24;
    let minutes = (uptime_secs / 60) % 60;

    let mut line = format!(" {now_text} up ");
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
    line.push_str(&format!(
        "{users:2} {},  load average: N/A, N/A, N/A",
        if users == 1 { "user" } else { "users" }
    ));
    line
}

pub fn uptime_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("uptime", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(io.stdout, "{UPTIME_HELP_BODY}")?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("uptime", "WinuxCmd")
                )?;
                0
            }
        });
    }

    if !p.positionals.is_empty() {
        let extra = p.positionals[0].to_string_lossy().into_owned();
        let _ = usage_error(ctx, io, "uptime", &crate::messages::extra_operand(ctx, &extra));
        return Ok(1);
    }

    let uptime_s = imp::uptime_secs();
    let (now, boot) = imp::local_now_and_boot(uptime_s);
    if p.has("since") {
        writeln!(
            io.stdout,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            boot.year, boot.month, boot.day, boot.hour, boot.minute, boot.second
        )?;
    } else if p.has("pretty") {
        writeln!(io.stdout, "{}", format_pretty(uptime_s))?;
    } else {
        let now_text = format!("{:02}:{:02}:{:02}", now.hour, now.minute, now.second);
        let users = imp::count_logged_in_users();
        writeln!(
            io.stdout,
            "{}",
            format_default_line(uptime_s, users, &now_text)
        )?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn format_pretty_cases() {
        assert_eq!(format_pretty(30), "up 0 minutes");
        assert_eq!(format_pretty(60), "up 1 minute");
        assert_eq!(format_pretty(3660), "up 1 hour, 1 minute");
        assert_eq!(format_pretty(90061), "up 1 day, 1 hour, 1 minute");
    }

    #[test]
    fn format_default_line_cases() {
        assert_eq!(
            format_default_line(1800, 1, "12:00:00"),
            " 12:00:00 up 30 min,  1 user,  load average: N/A, N/A, N/A"
        );
        assert_eq!(
            format_default_line(2 * 86400 + 3 * 3600 + 5 * 60, 2, "12:00:00"),
            " 12:00:00 up 2 days,  3:05,  2 users,  load average: N/A, N/A, N/A"
        );
    }

    #[test]
    fn rejects_extra_operand() {
        let sc = ScratchCtx::new("uptime-extra");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = ["foo"].iter().map(Into::into).collect();
        let r = uptime_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(io.err().contains("extra operand 'foo'"));
    }
}
