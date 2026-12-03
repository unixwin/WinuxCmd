//! `shred` — overwrite a file repeatedly to hide its contents (`#1488`).
//!
//! Ported from `src/commands/shred.cpp` (`std`-only, explicit `Io`/`Ctx`);
//! the wiping core follows coreutils 9.4 `src/shred.c` (`do_wipefd` /
//! `dopass`, #1974).
//!
//! The one process handle this command touches is standard output, and only
//! for the `-` operand: GNU `shred -` overwrites fd 1 itself (rewind, size,
//! truncate), which the buffered `Io.stdout` cannot express.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('f'),
        long: "force",
        takes_value: false,
    },
    OptSpec {
        short: Some('n'),
        long: "iterations",
        takes_value: true,
    },
    OptSpec {
        short: Some('u'),
        long: "u",
        takes_value: false,
    },
    OptSpec {
        short: Some('z'),
        long: "zero",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "random-source",
        takes_value: true,
    },
    OptSpec {
        short: Some('s'),
        long: "size",
        takes_value: true,
    },
    OptSpec {
        short: Some('x'),
        long: "exact",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "remove",
        takes_value: false,
    },
];

const HELP: &str = "\
Usage: shred [OPTION]... FILE...
Overwrite the specified FILE(s) repeatedly, in order to make it harder
for even very expensive hardware probing to recover the data.

If FILE is -, shred standard output.

Mandatory arguments to long options are mandatory for short options too.
  -f, --force    change permissions to allow writing if necessary
  -n, --iterations=N  overwrite N times instead of the default (3)
      --random-source=FILE  get random bytes from FILE
  -s, --size=N   shred this many bytes (suffixes like K, M, G accepted)
  -u             deallocate and remove file after overwriting
      --remove[=HOW]  like -u but give control on HOW to delete;  See below
  -v, --verbose  show progress
  -x, --exact    do not round file sizes up to the next full block;
                   this is the default for non-regular files
  -z, --zero     add a final overwrite with zeros to hide shredding
      --help        display this help and exit
      --version     output version information and exit

Delete FILE(s) if --remove (-u) is specified.  The default is not to remove
the files because it is common to operate on device files like /dev/hda,
and those files usually should not be removed.
The optional HOW parameter indicates how to remove a directory entry:
'unlink' => use a standard unlink call.
'wipe' => also first obfuscate bytes in the name.
'wipesync' => also sync each obfuscated byte to the device.
The default mode is 'wipesync', but note it can be expensive.

CAUTION: shred assumes the file system and hardware overwrite data in place.
Although this is common, many platforms operate otherwise.  Also, backups
and mirrors may contain unremovable copies that will let a shredded file
be recovered later.  See the GNU coreutils manual for details.
";

/// Size of one write (GNU `NONPERIODIC_OUTPUT_SIZE`).
const OUTPUT_SIZE: usize = 64 * 1024;
/// GNU `SECTOR_SIZE`: the granule skipped after a media error.
const SECTOR_SIZE: u64 = 512;
/// GNU `VERBOSE_UPDATE`: seconds between progress lines.
const VERBOSE_UPDATE: Duration = Duration::from_secs(5);

/// What the open handle refers to (the `st_mode` classes `do_wipefd` tests).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Regular,
    BlockDevice,
    /// A character device that is not a terminal (NUL, serial ports).
    CharDevice,
    Tty,
    /// FIFO or socket.
    Pipe,
}

#[derive(Clone, Copy, Debug)]
struct Stat {
    kind: Kind,
    /// `st_size`; meaningful for regular files only.
    size: i64,
    blksize: u64,
}

/// The descriptor operations `shred.c` performs, so the wiping core can be
/// driven against fake devices and failing handles.
trait Target {
    fn fstat(&mut self) -> io::Result<Stat>;
    /// `lseek(fd, 0, SEEK_END)`; `None` when the length is unknown.
    fn device_size(&mut self) -> Option<u64>;
    fn seek_to(&mut self, offset: u64) -> io::Result<()>;
    fn write(&mut self, buf: &[u8]) -> io::Result<usize>;
    fn sync(&mut self) -> io::Result<()>;
    fn truncate(&mut self) -> io::Result<()>;
    fn close(&mut self) -> io::Result<()>;
}

struct FileTarget {
    file: Option<File>,
    /// Used for the cluster-size query; `None` asks the handle.
    path: Option<PathBuf>,
}

impl FileTarget {
    fn file(&self) -> io::Result<&File> {
        self.file
            .as_ref()
            .ok_or_else(|| io::Error::from_raw_os_error(6))
    }
}

impl Target for FileTarget {
    fn fstat(&mut self) -> io::Result<Stat> {
        let file = self.file()?;
        let kind = sys::kind_of(file)?;
        let mut size = 0i64;
        let mut blksize = 512;
        if kind == Kind::Regular {
            size = file.metadata()?.len() as i64;
            blksize = match &self.path {
                Some(p) => sys::block_size_for(p),
                None => sys::block_size_for_handle(file),
            };
        }
        Ok(Stat {
            kind,
            size,
            blksize,
        })
    }

    fn device_size(&mut self) -> Option<u64> {
        let file = self.file().ok()?;
        if let Some(n) = sys::disk_length(file) {
            return Some(n);
        }
        let mut f = file;
        f.seek(SeekFrom::End(0)).ok()
    }

    fn seek_to(&mut self, offset: u64) -> io::Result<()> {
        let mut f = self.file()?;
        f.seek(SeekFrom::Start(offset)).map(|_| ())
    }

    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut f = self.file()?;
        f.write(buf)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file()?.sync_data()
    }

    fn truncate(&mut self) -> io::Result<()> {
        self.file()?.set_len(0)
    }

    fn close(&mut self) -> io::Result<()> {
        match self.file.take() {
            Some(f) => sys::close(f),
            None => Ok(()),
        }
    }
}

#[cfg(windows)]
mod sys {
    use super::Kind;
    use std::ffi::{c_void, OsStr, OsString};
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, RawHandle};
    use std::path::{Path, PathBuf};

    #[repr(C)]
    struct IoStatusBlock {
        status: usize,
        information: usize,
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn SystemFunction036(buf: *mut u8, len: u32) -> u8;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationFile(
            handle: RawHandle,
            io_status: *mut IoStatusBlock,
            info: *mut c_void,
            length: u32,
            class: u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetVolumePathNameW(name: *const u16, volume: *mut u16, len: u32) -> i32;
        fn GetDiskFreeSpaceW(
            root: *const u16,
            sectors_per_cluster: *mut u32,
            bytes_per_sector: *mut u32,
            free_clusters: *mut u32,
            total_clusters: *mut u32,
        ) -> i32;
        fn GetFinalPathNameByHandleW(h: RawHandle, path: *mut u16, len: u32, flags: u32) -> u32;
        fn GetStdHandle(which: u32) -> RawHandle;
        fn GetCurrentProcess() -> RawHandle;
        fn DuplicateHandle(
            source_process: RawHandle,
            source: RawHandle,
            target_process: RawHandle,
            target: *mut RawHandle,
            access: u32,
            inherit: i32,
            options: u32,
        ) -> i32;
        fn GetFileType(h: RawHandle) -> u32;
        fn GetConsoleMode(h: RawHandle, mode: *mut u32) -> i32;
        fn DeviceIoControl(
            h: RawHandle,
            code: u32,
            in_buf: *const c_void,
            in_len: u32,
            out_buf: *mut c_void,
            out_len: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(h: RawHandle) -> i32;
    }

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn fill_csprng(buf: &mut [u8]) -> bool {
        let mut offset = 0usize;
        while offset < buf.len() {
            let chunk = (buf.len() - offset).min(u32::MAX as usize) as u32;
            let ok = unsafe { SystemFunction036(buf[offset..].as_mut_ptr(), chunk) };
            if ok == 0 {
                return false;
            }
            offset += chunk as usize;
        }
        true
    }

    pub fn block_size_for(path: &Path) -> u64 {
        let name = wide(path.as_os_str());
        let mut vol = [0u16; 260];
        unsafe {
            if GetVolumePathNameW(name.as_ptr(), vol.as_mut_ptr(), vol.len() as u32) != 0 {
                let mut spc = 0u32;
                let mut bps = 0u32;
                let mut free = 0u32;
                let mut total = 0u32;
                if GetDiskFreeSpaceW(vol.as_ptr(), &mut spc, &mut bps, &mut free, &mut total) != 0
                    && spc > 0
                    && bps > 0
                {
                    return (spc as u64) * (bps as u64);
                }
            }
        }
        512
    }

    pub fn block_size_for_handle(file: &File) -> u64 {
        let mut buf = vec![0u16; 32768];
        let n = unsafe {
            GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
        } as usize;
        if n == 0 || n >= buf.len() {
            return 512;
        }
        block_size_for(&PathBuf::from(OsString::from_wide(&buf[..n])))
    }

    /// A duplicate of the process's standard output: it shares the file
    /// position with fd 1, and closing it leaves fd 1 open.
    pub fn stdout_file() -> io::Result<File> {
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        const DUPLICATE_SAME_ACCESS: u32 = 2;
        unsafe {
            let h = GetStdHandle(STD_OUTPUT_HANDLE);
            if h.is_null() || h as isize == -1 {
                return Err(io::Error::from_raw_os_error(6));
            }
            let mut dup: RawHandle = std::ptr::null_mut();
            let me = GetCurrentProcess();
            if DuplicateHandle(me, h, me, &mut dup, 0, 0, DUPLICATE_SAME_ACCESS) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(File::from_raw_handle(dup))
        }
    }

    /// The `O_APPEND` equivalent: a handle that may append but not write in
    /// place.
    pub fn is_append_only(file: &File) -> io::Result<bool> {
        const FILE_ACCESS_INFORMATION: u32 = 8;
        const FILE_WRITE_DATA: u32 = 0x2;
        const FILE_APPEND_DATA: u32 = 0x4;
        let mut iosb = IoStatusBlock {
            status: 0,
            information: 0,
        };
        let mut access = 0u32;
        let status = unsafe {
            NtQueryInformationFile(
                file.as_raw_handle(),
                &mut iosb,
                (&mut access as *mut u32).cast(),
                4,
                FILE_ACCESS_INFORMATION,
            )
        };
        if status < 0 {
            return Err(io::Error::from_raw_os_error(6));
        }
        if access & FILE_APPEND_DATA != 0 && access & FILE_WRITE_DATA == 0 {
            return Ok(true);
        }
        // `>>` in cmd.exe and the MSYS shells hands over a fully writable
        // handle positioned at the end; rewinding it would destroy the data
        // being appended to, so that shape is refused too.
        let size = file.metadata()?.len();
        let mut handle = file;
        Ok(size > 0 && std::io::Seek::stream_position(&mut handle)? >= size)
    }

    pub fn kind_of(file: &File) -> io::Result<Kind> {
        const FILE_TYPE_DISK: u32 = 1;
        const FILE_TYPE_CHAR: u32 = 2;
        const FILE_TYPE_PIPE: u32 = 3;
        let h = file.as_raw_handle();
        match unsafe { GetFileType(h) } {
            FILE_TYPE_CHAR => {
                let mut mode = 0u32;
                if unsafe { GetConsoleMode(h, &mut mode) } != 0 {
                    Ok(Kind::Tty)
                } else {
                    Ok(Kind::CharDevice)
                }
            }
            FILE_TYPE_PIPE => Ok(Kind::Pipe),
            // A volume or physical-drive handle answers no file
            // information query.
            FILE_TYPE_DISK => match file.metadata() {
                Ok(_) => Ok(Kind::Regular),
                // ERROR_INVALID_FUNCTION / ERROR_INVALID_PARAMETER
                Err(e) if matches!(e.raw_os_error(), Some(1) | Some(87)) => Ok(Kind::BlockDevice),
                Err(e) => Err(e),
            },
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// `IOCTL_DISK_GET_LENGTH_INFO`: the length of a volume or drive.
    pub fn disk_length(file: &File) -> Option<u64> {
        const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007_405C;
        let mut length = 0i64;
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                IOCTL_DISK_GET_LENGTH_INFO,
                std::ptr::null(),
                0,
                (&mut length as *mut i64).cast(),
                8,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        (ok != 0 && length > 0).then_some(length as u64)
    }

    pub fn close(file: File) -> io::Result<()> {
        if unsafe { CloseHandle(file.into_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Kind;
    use std::fs::File;
    use std::io::{self, Read};
    use std::path::Path;

    pub fn fill_csprng(buf: &mut [u8]) -> bool {
        File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(buf))
            .is_ok()
    }

    pub fn block_size_for(_path: &Path) -> u64 {
        4096
    }

    pub fn block_size_for_handle(_file: &File) -> u64 {
        4096
    }

    pub fn stdout_file() -> io::Result<File> {
        std::fs::OpenOptions::new().write(true).open("/dev/stdout")
    }

    pub fn is_append_only(_file: &File) -> io::Result<bool> {
        Ok(false)
    }

    pub fn kind_of(file: &File) -> io::Result<Kind> {
        Ok(if file.metadata()?.is_file() {
            Kind::Regular
        } else {
            Kind::CharDevice
        })
    }

    pub fn disk_length(_file: &File) -> Option<u64> {
        None
    }

    pub fn close(file: File) -> io::Result<()> {
        drop(file);
        Ok(())
    }
}

fn parse_passes(v: &str) -> Result<u64, String> {
    let trimmed = v.trim_start_matches([' ', '\t']);
    if trimmed.starts_with('-') {
        return Err(format!("shred: invalid number of passes: '{v}'"));
    }
    let digits = trimmed.strip_prefix('+').unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("shred: invalid number of passes: '{v}'"));
    }
    let max_allowed = u64::MAX / 4;
    let Ok(val) = digits.parse::<u64>() else {
        return Err(format!(
            "shred: invalid number of passes: '{v}': Value too large for defined data type"
        ));
    };
    if val > max_allowed {
        return Err(format!(
            "shred: invalid number of passes: '{v}': Value too large for defined data type"
        ));
    }
    Ok(val)
}

fn parse_size(s: &str) -> Result<u64, String> {
    let trimmed = s.trim_start_matches([' ', '\t']);
    if trimmed.starts_with('-') {
        return Err(format!("shred: invalid file size: '{s}'"));
    }
    if s.is_empty() {
        return Err(format!("shred: invalid file size: '{s}'"));
    }

    let (radix, rest) = if let Some(h) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        (16u32, h)
    } else if trimmed.starts_with('0')
        && trimmed.len() > 1
        && trimmed.as_bytes()[1].is_ascii_digit()
    {
        (8u32, &trimmed[1..])
    } else {
        (10u32, trimmed)
    };

    let mut split_idx = 0usize;
    for (i, b) in rest.bytes().enumerate() {
        let is_digit = match radix {
            16 => b.is_ascii_hexdigit(),
            8 => matches!(b, b'0'..=b'7'),
            _ => b.is_ascii_digit(),
        };
        if !is_digit {
            split_idx = i;
            break;
        }
        split_idx = i + 1;
    }

    let (num_str, suffix) = if split_idx == 0 {
        if radix == 8 {
            // "0" followed by non-octal digit
            let digits_end = trimmed
                .bytes()
                .position(|b| !b.is_ascii_digit())
                .unwrap_or(trimmed.len());
            (&trimmed[..digits_end], &trimmed[digits_end..])
        } else if radix == 16 {
            return Err(format!("shred: invalid file size: '{s}'"));
        } else {
            ("", trimmed)
        }
    } else {
        (&rest[..split_idx], &rest[split_idx..])
    };

    let mut overflow = false;
    let mut value: u64 = if num_str.is_empty() {
        1
    } else {
        match u64::from_str_radix(num_str, radix) {
            Ok(v) => v,
            Err(_) => {
                overflow = true;
                0
            }
        }
    };
    if value > i64::MAX as u64 {
        overflow = true;
    }

    let mut invalid = false;
    let mut mul = |m: u64| {
        if m != 0 && value > u64::MAX / m {
            overflow = true;
            return;
        }
        value *= m;
        if value > i64::MAX as u64 {
            overflow = true;
        }
    };

    if !suffix.is_empty() {
        let power_of = |c: char| -> Option<u32> {
            match c {
                'k' | 'K' => Some(1),
                'M' => Some(2),
                'G' => Some(3),
                'T' => Some(4),
                'P' => Some(5),
                'E' => Some(6),
                'Z' => Some(7),
                'Y' => Some(8),
                'R' => Some(9),
                'Q' => Some(10),
                _ => None,
            }
        };
        let chars: Vec<char> = suffix.chars().collect();
        let mut base = 0u64;
        let mut power = 0u32;
        if suffix == "b" {
            mul(512);
        } else if suffix == "c" {
            // x1
        } else if suffix == "B" {
            mul(1024);
        } else if chars.len() == 1 {
            if let Some(p) = power_of(chars[0]) {
                base = 1024;
                power = p;
            } else {
                invalid = true;
            }
        } else if chars.len() == 2 && (chars[1] == 'B' || chars[1] == 'D') {
            if let Some(p) = power_of(chars[0]) {
                base = 1000;
                power = p;
            } else {
                invalid = true;
            }
        } else if chars.len() == 3 && chars[1] == 'i' && chars[2] == 'B' {
            if let Some(p) = power_of(chars[0]) {
                base = 1024;
                power = p;
            } else {
                invalid = true;
            }
        } else {
            invalid = true;
        }
        if base != 0 {
            for _ in 0..power {
                mul(base);
            }
        }
    }

    if invalid {
        Err(format!("shred: invalid file size: '{s}'"))
    } else if overflow {
        Err(format!(
            "shred: invalid file size: '{s}': Value too large for defined data type"
        ))
    } else {
        Ok(value)
    }
}

/// gnulib `human_readable` with `human_autoscale | human_SI |
/// human_base_1024 | human_B`: one decimal below 10 units ("4.0KiB"), none
/// above ("411MiB"). `ceiling` selects the rounding direction.
fn human_size(n: u64, ceiling: bool) -> String {
    const UNITS: [&str; 7] = ["", "Ki", "Mi", "Gi", "Ti", "Pi", "Ei"];
    let n = n as u128;
    let mut exp = 0usize;
    let mut unit = 1u128;
    while exp + 1 < UNITS.len() && n >= unit * 1024 {
        unit *= 1024;
        exp += 1;
    }
    if exp == 0 {
        return format!("{n}B");
    }
    let round = |x: u128| {
        if ceiling {
            x.div_ceil(unit)
        } else {
            x / unit
        }
    };
    let tenths = round(n * 10);
    if tenths < 100 {
        return format!("{}.{}{}B", tenths / 10, tenths % 10, UNITS[exp]);
    }
    let whole = round(n);
    if whole >= 1024 && exp + 1 < UNITS.len() {
        return format!("1.0{}B", UNITS[exp + 1]);
    }
    format!("{whole}{}B", UNITS[exp])
}

/// strerror text for the failures the descriptor operations can report.
fn why(e: &io::Error) -> &'static str {
    match e.raw_os_error() {
        Some(6) => "Bad file descriptor",
        Some(39) | Some(112) => "No space left on device",
        Some(23) | Some(1117) => "Input/output error",
        _ => fsutil::reason(e),
    }
}

/// The write failures that mean "past the end" on a target of unknown size
/// (GNU: `ssize == 0 || errno == ENOSPC`).
fn is_end_of_target(e: &io::Error) -> bool {
    // ERROR_SECTOR_NOT_FOUND, ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
    matches!(e.raw_os_error(), Some(27) | Some(39) | Some(112))
}

/// GNU `ignorable_sync_errno`: the target does not support syncing.
fn sync_is_ignorable(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(1) | Some(5) | Some(6) | Some(50) | Some(87)
    )
}

struct Flags {
    passes: u64,
    size: Option<u64>,
    remove: bool,
    verbose: bool,
    exact: bool,
    zero: bool,
    update_interval: Duration,
}

type Fill<'a> = dyn FnMut(&mut [u8]) -> bool + 'a;

enum PassError {
    /// A bad block was skipped: later passes still run.
    Write,
    /// Stop wiping this target.
    Fatal,
}

fn do_sync(t: &mut dyn Target, qname: &str, err: &mut dyn Write) -> Result<(), io::Error> {
    match t.sync() {
        Err(e) if !sync_is_ignorable(&e) => {
            let _ = writeln!(err, "shred: {qname}: fdatasync failed: {}", why(&e));
            Err(e)
        }
        _ => Ok(()),
    }
}

/// One pass over the target (GNU `dopass`). `size` is filled in when it was
/// unknown and the end is reached; `progress` is `Some((k, n))` with `-v`.
#[allow(clippy::too_many_arguments)]
fn do_pass(
    t: &mut dyn Target,
    qname: &str,
    size: &mut Option<u64>,
    zero: bool,
    progress: Option<(u64, u64)>,
    fill: &mut Fill,
    interval: Duration,
    err: &mut dyn Write,
) -> Result<(), PassError> {
    if let Err(e) = t.seek_to(0) {
        let _ = writeln!(err, "shred: {qname}: cannot rewind: {}", why(&e));
        return Err(PassError::Fatal);
    }
    let pass_name = if zero { "000000" } else { "random" };
    let mut previous = String::new();
    let mut next_update = Instant::now() + interval;
    if let Some((k, n)) = progress {
        let _ = writeln!(err, "shred: {qname}: pass {k}/{n} ({pass_name})...");
    }

    let mut buf = vec![0u8; OUTPUT_SIZE];
    let mut offset = 0u64;
    let mut write_error = false;
    loop {
        let mut limit = OUTPUT_SIZE;
        if let Some(total) = *size {
            let left = total.saturating_sub(offset);
            if left == 0 {
                break;
            }
            limit = left.min(OUTPUT_SIZE as u64) as usize;
        }
        if !zero && !fill(&mut buf[..limit]) {
            return Err(PassError::Fatal);
        }
        let mut done_in_chunk = 0usize;
        while done_in_chunk < limit {
            let failure = match t.write(&buf[done_in_chunk..limit]) {
                Ok(0) => None,
                Ok(n) => {
                    done_in_chunk += n;
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => Some(e),
            };
            if size.is_none() && failure.as_ref().is_none_or(is_end_of_target) {
                *size = Some(offset + done_in_chunk as u64);
                break;
            }
            let failure = failure.unwrap_or_else(|| io::Error::from_raw_os_error(112));
            let at = offset + done_in_chunk as u64;
            let _ = writeln!(
                err,
                "shred: {qname}: error writing at offset {at}: {}",
                why(&failure)
            );
            // shred is used on bad media: skip the failing sector.
            let next = ((done_in_chunk as u64) | (SECTOR_SIZE - 1)) + 1;
            if matches!(failure.raw_os_error(), Some(23) | Some(1117))
                && size.is_some()
                && next < limit as u64
            {
                match t.seek_to(offset + next) {
                    Ok(()) => {
                        done_in_chunk = next as usize;
                        write_error = true;
                        continue;
                    }
                    Err(e) => {
                        let _ = writeln!(err, "shred: {qname}: lseek failed: {}", why(&e));
                    }
                }
            }
            return Err(PassError::Fatal);
        }
        offset += done_in_chunk as u64;
        let done = *size == Some(offset);

        if let Some((k, n)) = progress {
            if (done && !previous.is_empty()) || Instant::now() >= next_update {
                let mut shown = human_size(offset, false);
                if done || previous != shown {
                    match *size {
                        None => {
                            let _ = writeln!(
                                err,
                                "shred: {qname}: pass {k}/{n} ({pass_name})...{shown}"
                            );
                        }
                        Some(total) => {
                            let percent = if total == 0 {
                                100
                            } else {
                                (offset as u128 * 100 / total as u128) as u64
                            };
                            let whole = human_size(total, true);
                            if done {
                                shown = whole.clone();
                            }
                            let _ = writeln!(
                                err,
                                "shred: {qname}: pass {k}/{n} ({pass_name})...{shown}/{whole} {percent}%"
                            );
                        }
                    }
                    previous = shown;
                    next_update = Instant::now() + interval;
                    // Keep the displayed progress honest.
                    if let Err(e) = do_sync(t, qname, err) {
                        if !matches!(e.raw_os_error(), Some(23) | Some(1117)) {
                            return Err(PassError::Fatal);
                        }
                        write_error = true;
                    }
                }
            }
        }
        // A short chunk on an unknown-size target found the end.
        if done_in_chunk < limit {
            break;
        }
    }

    if let Err(e) = do_sync(t, qname, err) {
        if !matches!(e.raw_os_error(), Some(23) | Some(1117)) {
            return Err(PassError::Fatal);
        }
        write_error = true;
    }
    if write_error {
        Err(PassError::Write)
    } else {
        Ok(())
    }
}

/// Overwrite an open target (GNU `do_wipefd`). Returns success.
fn do_wipefd(
    t: &mut dyn Target,
    qname: &str,
    flags: &Flags,
    fill: &mut Fill,
    err: &mut dyn Write,
) -> bool {
    let st = match t.fstat() {
        Ok(st) => st,
        Err(e) => {
            let _ = writeln!(err, "shred: {qname}: fstat failed: {}", why(&e));
            return false;
        }
    };
    if matches!(st.kind, Kind::Tty | Kind::Pipe) {
        let _ = writeln!(err, "shred: {qname}: invalid file type");
        return false;
    }
    if st.kind == Kind::Regular && st.size < 0 {
        let _ = writeln!(err, "shred: {qname}: file has negative size");
        return false;
    }

    let regular = st.kind == Kind::Regular;
    let blksize = st.blksize.max(1);
    // Small files may live in the inode (NTFS: resident in the MFT record),
    // so their exact size is overwritten first.
    let mut inode_size = 0u64;
    let size: Option<u64> = match flags.size {
        Some(wanted) => {
            if regular && (st.size as u64) < blksize.min(wanted) {
                inode_size = st.size as u64;
            }
            Some(wanted)
        }
        None if regular => {
            let mut size = st.size as u64;
            if !flags.exact {
                if size != 0 && size < blksize {
                    inode_size = size;
                }
                size = size
                    .div_ceil(blksize)
                    .saturating_mul(blksize)
                    .min(i64::MAX as u64);
            }
            Some(size)
        }
        None => match t.device_size().filter(|&n| n > 0) {
            Some(n) => Some(n),
            // NUL and friends accept writes forever: nothing to size.
            None if st.kind == Kind::CharDevice => Some(0),
            // Found by the first pass.
            None => None,
        },
    };

    let total = flags.passes + u64::from(flags.zero);
    let mut stages: Vec<(Option<u64>, bool)> = Vec::new();
    if inode_size != 0 {
        stages.push((Some(inode_size), false));
    }
    if size != Some(0) {
        stages.push((size, flags.verbose));
    }

    let mut ok = true;
    for (mut pass_size, report) in stages {
        for i in 0..total {
            let progress = report.then_some((i + 1, total));
            match do_pass(
                t,
                qname,
                &mut pass_size,
                i >= flags.passes,
                progress,
                fill,
                flags.update_interval,
                err,
            ) {
                Ok(()) => {}
                Err(PassError::Write) => ok = false,
                Err(PassError::Fatal) => return false,
            }
        }
    }

    if flags.remove {
        if let Err(e) = t.truncate() {
            if regular {
                let _ = writeln!(err, "shred: {qname}: error truncating: {}", why(&e));
                return false;
            }
        }
    }
    ok
}

/// `do_wipefd` followed by the checked close.
fn wipe_and_close(
    t: &mut dyn Target,
    qname: &str,
    flags: &Flags,
    fill: &mut Fill,
    err: &mut dyn Write,
) -> bool {
    let mut ok = do_wipefd(t, qname, flags, fill, err);
    if let Err(e) = t.close() {
        let _ = writeln!(err, "shred: {qname}: failed to close: {}", why(&e));
        ok = false;
    }
    ok
}

/// The `-` operand (GNU `wipefd` on `STDOUT_FILENO`).
fn wipe_stdout(
    stdout: io::Result<File>,
    flags: &Flags,
    fill: &mut Fill,
    err: &mut dyn Write,
) -> bool {
    let file = match stdout {
        Ok(f) => f,
        Err(e) => {
            let _ = writeln!(err, "shred: -: fcntl failed: {}", why(&e));
            return false;
        }
    };
    // Only disk handles carry a meaningful access mask for this question; a
    // failed query is left to fstat to report.
    if matches!(sys::kind_of(&file), Ok(Kind::Regular)) {
        match sys::is_append_only(&file) {
            Ok(false) => {}
            Ok(true) => {
                let _ = writeln!(err, "shred: -: cannot shred append-only file descriptor");
                return false;
            }
            Err(e) => {
                let _ = writeln!(err, "shred: -: fcntl failed: {}", why(&e));
                return false;
            }
        }
    }
    let mut target = FileTarget {
        file: Some(file),
        path: None,
    };
    // fd 1 itself stays open; dropping the duplicate is not a user close.
    do_wipefd(&mut target, "-", flags, fill, err)
}

fn sync_parent_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

fn remove_one(
    resolved: &Path,
    display: &str,
    remove_how: &str,
    verbose: bool,
    io: &mut Io,
) -> bool {
    let fail_remove = |io: &mut Io, e: &std::io::Error| -> bool {
        let _ = writeln!(
            io.stderr,
            "shred: {display}: failed to remove: {}",
            fsutil::reason(e)
        );
        false
    };

    if remove_how == "unlink" {
        return match fs::remove_file(resolved) {
            Ok(()) => true,
            Err(e) => fail_remove(io, &e),
        };
    }

    let dir_part = resolved.parent().unwrap_or_else(|| Path::new("."));
    let Some(base_name) = resolved
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
    else {
        let _ = writeln!(
            io.stderr,
            "shred: {display}: failed to remove: Invalid argument"
        );
        return false;
    };
    if base_name.is_empty() {
        let _ = writeln!(
            io.stderr,
            "shred: {display}: failed to remove: Invalid argument"
        );
        return false;
    }
    if verbose {
        let _ = writeln!(io.stderr, "shred: {display}: removing");
    }

    const NAMESET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut odometer = vec![0usize; base_name.len()];
    let advance_odometer = |odo: &mut [usize]| {
        for slot in odo.iter_mut().rev() {
            if *slot + 1 < NAMESET.len() {
                *slot += 1;
                return;
            }
            *slot = 0;
        }
    };

    let mut current = resolved.to_path_buf();
    for len in (1..=base_name.len()).rev() {
        let mut target: Option<PathBuf> = None;
        for _ in 0..4096 {
            let mut cand_name = String::with_capacity(len);
            for &idx in &odometer[..len] {
                cand_name.push(NAMESET[idx] as char);
            }
            let cand = dir_part.join(&cand_name);
            if fs::symlink_metadata(&cand).is_err() {
                target = Some(cand);
                break;
            }
            advance_odometer(&mut odometer);
        }
        let Some(tgt) = target else {
            let _ = writeln!(io.stderr, "shred: {display}: failed to remove: File exists");
            return false;
        };
        if let Err(e) = fs::rename(&current, &tgt) {
            return fail_remove(io, &e);
        }
        if verbose {
            let _ = writeln!(
                io.stderr,
                "shred: {display}: renamed to {}",
                tgt.to_string_lossy()
            );
        }
        if remove_how == "wipesync" {
            sync_parent_dir(dir_part);
        }
        current = tgt;
        advance_odometer(&mut odometer);
    }

    if let Err(e) = fs::remove_file(&current) {
        return fail_remove(io, &e);
    }
    if verbose {
        let _ = writeln!(io.stderr, "shred: {display}: removed");
    }
    true
}

fn open_for_wipe(path: &Path) -> io::Result<File> {
    // Sizing a raw device needs read access as well.
    if path.to_string_lossy().starts_with(r"\\.\") {
        if let Ok(f) = OpenOptions::new().read(true).write(true).open(path) {
            return Ok(f);
        }
    }
    OpenOptions::new().write(true).open(path)
}

pub fn shred_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    shred_with_stdout(args, io, ctx, &sys::stdout_file)
}

/// [`shred_cmd`] with the handle behind the `-` operand supplied by the
/// caller.
fn shred_with_stdout(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    open_stdout: &dyn Fn() -> io::Result<File>,
) -> CmdResult {
    let (remove_vals, rest_args) = argopt::extract_optional_long_values(args, "remove", "remove");
    let parsed = match argopt::parse("shred", &rest_args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("shred", "WinuxCmd")
        );
        return Ok(0);
    }

    let mut passes = 3u64;
    if let Some(n_val) = parsed.value_of("iterations") {
        match parse_passes(n_val) {
            Ok(p) => passes = p,
            Err(msg) => {
                let _ = writeln!(io.stderr, "{msg}");
                return Ok(1);
            }
        }
    }

    let force = parsed.has("force");
    let remove = parsed.has("u") || parsed.has("remove") || !remove_vals.is_empty();
    let mut remove_how = "wipesync".to_string();
    if let Some((_, how)) = remove_vals.last() {
        const WORDS: &[&str] = &["unlink", "wipe", "wipesync"];
        let mut matched: Option<&str> = None;
        let mut matches = 0usize;
        for &w in WORDS {
            if w == how {
                matched = Some(w);
                matches = 1;
                break;
            }
            if w.starts_with(how.as_str()) {
                matched = Some(w);
                matches += 1;
            }
        }
        if matches != 1 {
            let kind = if matches == 0 {
                "invalid argument"
            } else {
                "ambiguous argument"
            };
            let _ = writeln!(io.stderr, "shred: {kind} '{how}' for '--remove'");
            let _ = writeln!(io.stderr, "Valid arguments are:");
            let _ = writeln!(io.stderr, "  - 'unlink'");
            let _ = writeln!(io.stderr, "  - 'wipe'");
            let _ = writeln!(io.stderr, "  - 'wipesync'");
            let _ = writeln!(io.stderr, "Try 'shred --help' for more information.");
            return Ok(1);
        }
        remove_how = matched.unwrap().to_string();
    }

    let zero_fill = parsed.has("zero");
    let verbose = parsed.has("verbose");
    let exact = parsed.has("exact");
    let mut size_limit: Option<u64> = None;
    if let Some(s) = parsed.value_of("size") {
        match parse_size(s) {
            Ok(v) => size_limit = Some(v),
            Err(msg) => {
                let _ = writeln!(io.stderr, "{msg}");
                return Ok(1);
            }
        }
    }

    if parsed.positionals.is_empty() {
        let _ = writeln!(io.stderr, "shred: missing file operand");
        let _ = writeln!(io.stderr, "Try 'shred --help' for more information.");
        return Ok(1);
    }

    let mut random_source = String::new();
    for (k, v) in &parsed.values {
        if k == "random-source" {
            if !random_source.is_empty() && random_source != *v {
                let _ = writeln!(io.stderr, "shred: multiple random sources specified");
                return Ok(1);
            }
            random_source = v.clone();
        }
    }

    let mut source_file: Option<File> = if !random_source.is_empty() {
        let resolved = fsutil::resolve(ctx, &random_source);
        match File::open(&resolved) {
            Ok(f) => Some(f),
            Err(e) => {
                let _ = writeln!(io.stderr, "shred: {random_source}: {}", fsutil::reason(&e));
                return Ok(1);
            }
        }
    } else {
        None
    };

    let mut fill_random = |buf: &mut [u8]| -> bool {
        if let Some(ref mut f) = source_file {
            f.read_exact(buf).is_ok()
        } else {
            sys::fill_csprng(buf)
        }
    };

    let flags = Flags {
        passes,
        size: size_limit,
        remove,
        verbose,
        exact,
        zero: zero_fill,
        update_interval: VERBOSE_UPDATE,
    };
    let mut exit_code = 0u32;

    for pos in &parsed.positionals {
        let filename = pos.to_string_lossy();
        let jobs: Vec<(PathBuf, String)> = if glob::contains_wildcard(&filename) {
            // The glob walks native directories, so a `/c/...` dialect
            // pattern is folded before it expands (#1240).
            let pattern = if filename.starts_with('/') {
                winux_core::path::prepare_operand(ctx.env, &filename)
            } else {
                filename.to_string()
            };
            match glob::glob_expand_in(ctx, &pattern) {
                Some(files) if !files.is_empty() => files
                    .into_iter()
                    .map(|f| (fsutil::resolve(ctx, &f), f))
                    .collect(),
                _ => vec![(
                    fsutil::resolve(ctx, filename.as_ref()),
                    filename.into_owned(),
                )],
            }
        } else {
            vec![(
                fsutil::resolve(ctx, filename.as_ref()),
                filename.into_owned(),
            )]
        };

        for (resolved, exp) in jobs {
            if exp == "-" {
                if !wipe_stdout(open_stdout(), &flags, &mut fill_random, io.stderr) {
                    exit_code = 1;
                }
                continue;
            }

            let file = match open_for_wipe(&resolved) {
                Ok(f) => f,
                Err(e) => {
                    if force {
                        if let Ok(meta) = fs::metadata(&resolved) {
                            let mut perms = meta.permissions();
                            if perms.readonly() {
                                perms.set_readonly(false);
                                let _ = fs::set_permissions(&resolved, perms);
                            }
                        }
                    }
                    match open_for_wipe(&resolved) {
                        Ok(f) => f,
                        Err(e2) => {
                            let reason = match fs::metadata(&resolved) {
                                Ok(m) if m.is_dir() => "Is a directory",
                                _ => fsutil::reason(if force { &e2 } else { &e }),
                            };
                            let _ = writeln!(
                                io.stderr,
                                "shred: {exp}: failed to open for writing: {reason}"
                            );
                            exit_code = 1;
                            continue;
                        }
                    }
                }
            };

            let mut target = FileTarget {
                file: Some(file),
                path: Some(resolved.clone()),
            };
            let mut ok = wipe_and_close(&mut target, &exp, &flags, &mut fill_random, io.stderr);
            if ok && remove {
                ok = remove_one(&resolved, &exp, &remove_how, verbose, io);
            }
            if !ok {
                exit_code = 1;
            }
        }
    }

    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    /// A scripted descriptor: a fixed capacity, injectable failures and a
    /// log of the length each pass wrote.
    struct Fake {
        stat: Option<Stat>,
        device_size: Option<u64>,
        capacity: u64,
        position: u64,
        passes: Vec<u64>,
        close_error: bool,
    }

    impl Fake {
        fn new(kind: Kind, size: i64) -> Self {
            Fake {
                stat: Some(Stat {
                    kind,
                    size,
                    blksize: 4096,
                }),
                device_size: None,
                capacity: u64::MAX,
                position: 0,
                passes: Vec::new(),
                close_error: false,
            }
        }
    }

    impl Target for Fake {
        fn fstat(&mut self) -> io::Result<Stat> {
            self.stat.ok_or_else(|| io::Error::from_raw_os_error(6))
        }
        fn device_size(&mut self) -> Option<u64> {
            self.device_size
        }
        fn seek_to(&mut self, offset: u64) -> io::Result<()> {
            if offset == 0 {
                self.passes.push(0);
            }
            self.position = offset;
            Ok(())
        }
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let room = self.capacity.saturating_sub(self.position);
            if room == 0 {
                return Err(io::Error::from_raw_os_error(112));
            }
            let n = room.min(buf.len() as u64);
            self.position += n;
            if let Some(last) = self.passes.last_mut() {
                *last += n;
            }
            Ok(n as usize)
        }
        fn sync(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn truncate(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn close(&mut self) -> io::Result<()> {
            if self.close_error {
                Err(io::Error::from_raw_os_error(6))
            } else {
                Ok(())
            }
        }
    }

    fn flags(passes: u64) -> Flags {
        Flags {
            passes,
            size: None,
            remove: false,
            verbose: false,
            exact: false,
            zero: false,
            update_interval: VERBOSE_UPDATE,
        }
    }

    fn wipe(fake: &mut Fake, flags: &Flags) -> (bool, String) {
        let mut err = Vec::new();
        let mut fill = |buf: &mut [u8]| {
            buf.fill(0xAA);
            true
        };
        let ok = wipe_and_close(fake, "f", flags, &mut fill, &mut err);
        (ok, String::from_utf8_lossy(&err).into_owned())
    }

    #[test]
    fn human_sizes_match_gnulib() {
        assert_eq!(human_size(512, false), "512B");
        assert_eq!(human_size(4096, false), "4.0KiB");
        assert_eq!(human_size(65536, false), "64KiB");
        assert_eq!(human_size(10 * 1024 - 1, false), "9.9KiB");
        assert_eq!(human_size(10 * 1024 - 1, true), "10KiB");
        assert_eq!(human_size(1024 * 1024 - 1, true), "1.0MiB");
        assert_eq!(human_size(3 << 30, true), "3.0GiB");
    }

    #[test]
    fn small_file_gets_an_inode_size_pass_first() {
        let mut fake = Fake::new(Kind::Regular, 6);
        assert!(wipe(&mut fake, &flags(2)).0);
        assert_eq!(fake.passes, vec![6, 6, 4096, 4096]);

        // --exact and large files have no extra pass.
        let mut fake = Fake::new(Kind::Regular, 6);
        let mut exact = flags(1);
        exact.exact = true;
        assert!(wipe(&mut fake, &exact).0);
        assert_eq!(fake.passes, vec![6]);

        // -s larger than a small file: the file's own size goes first.
        let mut fake = Fake::new(Kind::Regular, 5);
        let mut sized = flags(1);
        sized.size = Some(100);
        assert!(wipe(&mut fake, &sized).0);
        assert_eq!(fake.passes, vec![5, 100]);
    }

    #[test]
    fn unknown_device_size_is_found_by_the_first_pass() {
        let mut fake = Fake::new(Kind::BlockDevice, 0);
        fake.capacity = 150_000;
        let (ok, err) = wipe(&mut fake, &flags(2));
        assert!(ok, "{err}");
        assert_eq!(fake.passes, vec![150_000, 150_000]);

        let mut fake = Fake::new(Kind::BlockDevice, 0);
        fake.device_size = Some(8192);
        assert!(wipe(&mut fake, &flags(1)).0);
        assert_eq!(fake.passes, vec![8192]);

        // A character device of no length (NUL) writes nothing.
        let mut fake = Fake::new(Kind::CharDevice, 0);
        assert!(wipe(&mut fake, &flags(3)).0);
        assert!(fake.passes.is_empty());
    }

    #[test]
    fn verbose_progress_prints_percentages() {
        let mut fake = Fake::new(Kind::Regular, 200 * 1024);
        let mut verbose = flags(0);
        verbose.zero = true;
        verbose.verbose = true;
        verbose.update_interval = Duration::ZERO;
        let (ok, err) = wipe(&mut fake, &verbose);
        assert!(ok);
        assert_eq!(
            err,
            "shred: f: pass 1/1 (000000)...\n\
             shred: f: pass 1/1 (000000)...64KiB/200KiB 32%\n\
             shred: f: pass 1/1 (000000)...128KiB/200KiB 64%\n\
             shred: f: pass 1/1 (000000)...192KiB/200KiB 96%\n\
             shred: f: pass 1/1 (000000)...200KiB/200KiB 100%\n"
        );
    }

    #[test]
    fn quick_pass_prints_only_the_start_line() {
        let mut fake = Fake::new(Kind::Regular, 8192);
        let mut verbose = flags(1);
        verbose.verbose = true;
        let (_, err) = wipe(&mut fake, &verbose);
        assert_eq!(err, "shred: f: pass 1/1 (random)...\n");
    }

    #[test]
    fn descriptor_failures_are_reported() {
        let mut fake = Fake::new(Kind::Regular, 10);
        fake.stat = None;
        let (ok, err) = wipe(&mut fake, &flags(1));
        assert!(!ok);
        assert_eq!(err, "shred: f: fstat failed: Bad file descriptor\n");

        let mut fake = Fake::new(Kind::Regular, -1);
        let (ok, err) = wipe(&mut fake, &flags(1));
        assert!(!ok);
        assert_eq!(err, "shred: f: file has negative size\n");

        for kind in [Kind::Tty, Kind::Pipe] {
            let (ok, err) = wipe(&mut Fake::new(kind, 0), &flags(1));
            assert!(!ok);
            assert_eq!(err, "shred: f: invalid file type\n");
        }

        let mut fake = Fake::new(Kind::Regular, 8192);
        fake.close_error = true;
        let (ok, err) = wipe(&mut fake, &flags(1));
        assert!(!ok);
        assert_eq!(err, "shred: f: failed to close: Bad file descriptor\n");

        let mut fake = Fake::new(Kind::Regular, 8192);
        fake.capacity = 4096;
        let (ok, err) = wipe(&mut fake, &flags(1));
        assert!(!ok);
        assert_eq!(
            err,
            "shred: f: error writing at offset 4096: No space left on device\n"
        );
    }

    fn run_stdout(args: &[&str], path: &Path, append: bool) -> (u32, String) {
        let sc = ScratchCtx::new("shred-stdout-ctx");
        let mut io = MemIo::new("");
        let open = || {
            if append {
                OpenOptions::new().append(true).open(path)
            } else {
                OpenOptions::new().write(true).open(path)
            }
        };
        let rc = shred_with_stdout(&os(args), &mut io.split(), &sc.ctx(), &open).unwrap();
        assert!(io.out().is_empty());
        (rc, io.err())
    }

    #[test]
    fn dash_rewinds_a_regular_stdout_and_rounds_to_a_block() {
        let sc = ScratchCtx::new("shred-dash");
        let path = sc.path("out.bin");
        fs::write(&path, "abcdef").unwrap();
        let (rc, err) = run_stdout(&["-n", "1", "-"], &path, false);
        assert_eq!(rc, 0, "{err}");
        let after = fs::read(&path).unwrap();
        assert_eq!(after.len() as u64, sys::block_size_for(&path));
        assert_ne!(&after[..6], b"abcdef");

        // -u deallocates the data but there is no name to remove.
        let (rc, err) = run_stdout(&["-u", "-n", "1", "-"], &path, false);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    }

    #[test]
    fn dash_refuses_an_append_only_stdout() {
        let sc = ScratchCtx::new("shred-append");
        let path = sc.path("log");
        fs::write(&path, "keep").unwrap();
        let (rc, err) = run_stdout(&["-"], &path, true);
        assert_eq!(rc, 1);
        assert_eq!(err, "shred: -: cannot shred append-only file descriptor\n");
        assert_eq!(fs::read(&path).unwrap(), b"keep");

        // The cmd.exe / MSYS `>>` shape: writable, positioned at the end.
        let mut io = MemIo::new("");
        let open = || {
            let mut f = OpenOptions::new().write(true).open(&path)?;
            f.seek(SeekFrom::End(0))?;
            Ok(f)
        };
        let rc = shred_with_stdout(&os(&["-"]), &mut io.split(), &sc.ctx(), &open).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(
            io.err(),
            "shred: -: cannot shred append-only file descriptor\n"
        );
        assert_eq!(fs::read(&path).unwrap(), b"keep");
    }

    #[test]
    fn empty_iteration_count_is_rejected() {
        let sc = ScratchCtx::new("shred-empty-n");
        fs::write(sc.path("f"), "keep").unwrap();
        let mut io = MemIo::new("");
        let rc = shred_cmd(&os(&["-n", "", "f"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.err(), "shred: invalid number of passes: ''\n");
        assert_eq!(fs::read(sc.path("f")).unwrap(), b"keep");
    }

    #[test]
    fn help_uses_upstream_wording() {
        let sc = ScratchCtx::new("shred-help");
        let mut io = MemIo::new("");
        assert_eq!(
            shred_cmd(&os(&["--help"]), &mut io.split(), &sc.ctx()).unwrap(),
            0
        );
        assert!(io
            .out()
            .contains("deallocate and remove file after overwriting"));
        assert!(io.out().contains("If FILE is -, shred standard output."));
    }

    #[test]
    fn shred_exact_zero_and_remove() {
        let sc = ScratchCtx::new("shred-basic");
        let ctx = sc.ctx();
        std::fs::write(sc.path("s.bin"), "top-secret").unwrap();

        let mut io1 = MemIo::new("");
        let args1 = os(&["-n", "1", "-z", "-x", "s.bin"]);
        assert_eq!(shred_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        let wiped = std::fs::read(sc.path("s.bin")).unwrap();
        assert_eq!(wiped, vec![0u8; 10]);

        let mut io2 = MemIo::new("");
        let args2 = os(&["-n", "1", "-u", "s.bin"]);
        assert_eq!(shred_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert!(!sc.path("s.bin").exists());
    }

    #[test]
    fn invalid_options_reported_before_missing_operand() {
        let sc = ScratchCtx::new("shred-opts");
        let ctx = sc.ctx();

        let mut io = MemIo::new("");
        let args = os(&["--remove="]);
        assert_eq!(shred_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert!(io.err().contains("ambiguous argument '' for '--remove'"));
    }
}
