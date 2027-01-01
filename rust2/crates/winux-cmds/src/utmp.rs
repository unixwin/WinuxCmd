//! Linux utmp/wtmp. Decode the 384-byte x86-64 glibc file format explicitly:
//! the session and timeval fields are 32-bit even in a 64-bit process.
//! Keep strings as bytes: fields can be full-width, unterminated or non-UTF-8.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use winux_core::Ctx;

pub const RUN_LVL: i16 = 1;
pub const BOOT_TIME: i16 = 2;
pub const NEW_TIME: i16 = 3;
pub const INIT_PROCESS: i16 = 5;
pub const LOGIN_PROCESS: i16 = 6;
pub const USER_PROCESS: i16 = 7;
pub const DEAD_PROCESS: i16 = 8;
const SIZE: usize = 384;
const DEFAULT: &str = "/var/run/utmp";

#[derive(Default)]
pub struct Record {
    pub kind: i16,
    pub pid: i32,
    pub line: Vec<u8>,
    pub id: Vec<u8>,
    pub user: Vec<u8>,
    pub host: Vec<u8>,
    pub termination: i16,
    pub exit: i16,
    pub session: i32,
    pub seconds: i64,
    pub microseconds: i32,
}

impl Record {
    fn decode(bytes: &[u8; SIZE]) -> Self {
        let short = |i: usize| i16::from_le_bytes(bytes[i..i + 2].try_into().unwrap());
        let int = |i: usize| i32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let field = |s: &[u8]| s.split(|&b| b == 0).next().unwrap().to_vec();
        Self {
            kind: short(0),
            pid: int(4),
            line: field(&bytes[8..40]),
            id: field(&bytes[40..44]),
            user: field(&bytes[44..76]),
            host: field(&bytes[76..332]),
            termination: short(332),
            exit: short(334),
            session: int(336),
            seconds: i64::from(int(340)),
            microseconds: int(344),
            // ut_addr_v6[4] and 20 reserved bytes occupy 348..384.
        }
    }

    pub fn is_user(&self) -> bool {
        self.kind == USER_PROCESS && !self.user.is_empty()
    }

    pub fn login(&self) -> &[u8] {
        let end = self
            .user
            .iter()
            .rposition(|&b| b != b' ')
            .map_or(0, |i| i + 1);
        &self.user[..end]
    }

    pub fn terminal(&self) -> (u8, i64) {
        let line = Path::new(OsStr::from_bytes(&self.line));
        let relative = line.strip_prefix("/dev").unwrap_or(line);
        if relative.as_os_str().is_empty()
            || !relative
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return (b'?', -1);
        }
        let Ok(meta) = fs::metadata(Path::new("/dev").join(relative)) else {
            return (b'?', -1);
        };
        let state = if meta.mode() & 0o020 != 0 { b'+' } else { b'-' };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let idle = if meta.atime() == 0 {
            -1
        } else {
            (now - meta.atime()).max(0)
        };
        (state, idle)
    }
}

// GNU supplies a boot record on Linux when the system database lacks one.
// An arbitrary empty FILE must stay empty.
fn boot_record() -> Option<Record> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let boot = stat.lines().find_map(|s| s.strip_prefix("btime "))?;
    Some(Record {
        kind: BOOT_TIME,
        seconds: boot.parse().ok()?,
        ..Record::default()
    })
}

pub fn records(ctx: &Ctx, file: Option<&OsString>) -> impl Iterator<Item = Record> {
    let path: std::path::PathBuf =
        file.map_or_else(|| DEFAULT.into(), |f| crate::fsutil::resolve(ctx, f));
    read_records(&path, file.is_none())
}

/// Unlike who and users, pinky does not exclude sessions with a stale PID.
pub fn pinky_records() -> impl Iterator<Item = Record> {
    read_records(Path::new(DEFAULT), false)
}

fn read_records(path: &Path, check_pid: bool) -> impl Iterator<Item = Record> {
    let mut need_boot = path == Path::new(DEFAULT);
    let mut input = File::open(path).ok().map(BufReader::new);
    std::iter::from_fn(move || {
        let mut bytes = [0; SIZE];
        // getutxent treats an unreadable file or incomplete last record as EOF.
        if let Some(reader) = &mut input {
            while reader.read_exact(&mut bytes).is_ok() {
                let record = Record::decode(&bytes);
                if record.kind == BOOT_TIME {
                    need_boot = false;
                }
                // Only live databases need the stale-session check. Historical
                // files routinely contain processes that no longer exist.
                if check_pid
                    && record.is_user()
                    && record.pid > 0
                    && !Path::new("/proc").join(record.pid.to_string()).exists()
                {
                    continue;
                }
                return Some(record);
            }
        }
        input = None;
        if std::mem::take(&mut need_boot) {
            boot_record()
        } else {
            None
        }
    })
}

pub fn time_width(ctx: &Ctx) -> usize {
    let locale = ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|name| ctx.env.get(name).filter(|s| !s.is_empty()));
    match locale.as_deref().and_then(OsStr::to_str) {
        None | Some("C" | "POSIX") => 12,
        _ => 16,
    }
}

pub fn time(ctx: &Ctx, seconds: i64) -> String {
    // Use the injected timezone for POSIX TZ strings. Linux also has a
    // system zone and named zoneinfo files, which the Windows engine lacks.
    let zone = ctx.env.get("TZ");
    let offset = match zone.as_deref().and_then(OsStr::to_str) {
        Some("") => 0,
        Some(tz) if !tz.contains('/') || tz.contains(',') => {
            crate::date::effective_zone(false, ctx.env).at(seconds).0
        }
        _ => local_offset(seconds),
    };
    let date = crate::date::DateTime::from_epoch(seconds, offset, String::new());
    crate::date::strftime(
        &date,
        if time_width(ctx) == 12 {
            "%b %e %H:%M"
        } else {
            "%Y-%m-%d %H:%M"
        },
    )
}

#[cfg(target_pointer_width = "32")]
fn local_offset(_seconds: i64) -> i64 {
    // time_t differs between 32-bit Linux ABIs.
    0
}

#[cfg(target_pointer_width = "64")]
fn local_offset(seconds: i64) -> i64 {
    use std::ffi::{c_char, c_int, c_long};
    // Linux struct tm, including tm_gmtoff and tm_zone.
    #[repr(C)]
    struct Tm {
        fields: [c_int; 9],
        offset: c_long,
        zone: *const c_char,
    }
    extern "C" {
        fn localtime_r(seconds: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm = std::mem::MaybeUninit::<Tm>::uninit();
    // SAFETY: on 64-bit Linux time_t is i64. The result points into tm
    // and is initialized on success. We never access the zone pointer.
    unsafe {
        if localtime_r(&seconds, tm.as_mut_ptr()).is_null() {
            0
        } else {
            tm.assume_init().offset
        }
    }
}

pub fn hostname(host: &[u8], lookup: bool) -> Vec<u8> {
    if lookup {
        let split = host.iter().position(|&b| b == b':').unwrap_or(host.len());
        if split != 0 {
            if let Some(mut name) = canonical_name(&host[..split]) {
                name.extend(&host[split..]);
                return name;
            }
        }
    }
    host.to_vec()
}

fn canonical_name(host: &[u8]) -> Option<Vec<u8>> {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::ptr;
    #[repr(C)]
    struct AddrInfo {
        flags: c_int,
        family: c_int,
        socket_type: c_int,
        protocol: c_int,
        addr_len: u32,
        addr: *mut c_void,
        canonical: *mut c_char,
        next: *mut AddrInfo,
    }
    extern "C" {
        fn getaddrinfo(
            node: *const c_char,
            service: *const c_char,
            hints: *const AddrInfo,
            result: *mut *mut AddrInfo,
        ) -> c_int;
        fn freeaddrinfo(result: *mut AddrInfo);
    }
    let host = CString::new(host).ok()?;
    let mut result = ptr::null_mut();
    // SAFETY: Linux addrinfo with all optional hints zeroed. Copy the
    // AI_CANONNAME string while the returned list is still owned by us.
    unsafe {
        let mut hints: AddrInfo = std::mem::zeroed();
        hints.flags = 2; // AI_CANONNAME
        if getaddrinfo(host.as_ptr(), ptr::null(), &hints, &mut result) != 0 || result.is_null() {
            return None;
        }
        let name = (*result).canonical;
        let canonical = (!name.is_null()).then(|| CStr::from_ptr(name).to_bytes().to_vec());
        freeaddrinfo(result);
        canonical
    }
}

pub fn field(out: &mut Vec<u8>, text: &[u8], width: usize) {
    out.extend_from_slice(text);
    out.resize(out.len() + width.saturating_sub(text.len()), b' ');
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_linux_fields_without_c_string_overrun() {
        let bytes = include_bytes!("../tests/data/ut-mixed");
        let mut raw: [u8; SIZE] = bytes[5 * SIZE..6 * SIZE].try_into().unwrap();
        raw[40..44].copy_from_slice(b"abcd");
        raw[44..76].fill(0xfe);
        raw[336..340].copy_from_slice(&1234i32.to_le_bytes());
        raw[344..348].copy_from_slice(&567890i32.to_le_bytes());
        let r = Record::decode(&raw);
        assert_eq!(
            (r.kind, r.pid, r.termination, r.exit),
            (DEAD_PROCESS, 104, 9, 3)
        );
        assert_eq!(
            (r.session, r.seconds, r.microseconds),
            (1234, 1704067500, 567890)
        );
        assert_eq!(r.id, b"abcd");
        assert_eq!(r.user, [0xfe; 32]);
        assert!(r.host.is_empty());
    }
}
