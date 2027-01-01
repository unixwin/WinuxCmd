//! `shred` — overwrite a file repeatedly to hide its contents (`#1488`).
//!
//! Ported from `src/commands/shred.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use winux_core::{tr, CmdResult, Ctx, Io};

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
        long: "",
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
    argopt::H_REJECT_SPEC,
];

const HELP: &str = r#"Usage: shred [OPTION]... FILE...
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

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/shred>
or available locally via: info '(coreutils) shred invocation'
"#;

#[cfg(windows)]
mod sys {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn SystemFunction036(buf: *mut u8, len: u32) -> u8;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetVolumePathNameW(
            lpszFileName: *const u16,
            lpszVolumePathName: *mut u16,
            cchBufferLength: u32,
        ) -> i32;
        fn GetDiskFreeSpaceW(
            lpRootPathName: *const u16,
            lpSectorsPerCluster: *mut u32,
            lpBytesPerSector: *mut u32,
            lpNumberOfFreeClusters: *mut u32,
            lpTotalNumberOfClusters: *mut u32,
        ) -> i32;
        fn GetFinalPathNameByHandleW(h: isize, path: *mut u16, len: u32, flags: u32) -> u32;
        fn GetStdHandle(nStdHandle: u32) -> isize;
        fn GetFileType(hFile: isize) -> u32;
        fn GetConsoleMode(hConsoleHandle: isize, lpMode: *mut u32) -> i32;
        fn GetFileSizeEx(hFile: isize, lpFileSize: *mut u64) -> i32;
        fn SetFilePointerEx(
            hFile: isize,
            liDistanceToMove: i64,
            lpNewFilePointer: *mut i64,
            dwMoveMethod: u32,
        ) -> i32;
        fn WriteFile(
            hFile: isize,
            lpBuffer: *const u8,
            nNumberOfBytesToWrite: u32,
            lpNumberOfBytesWritten: *mut u32,
            lpOverlapped: *mut std::ffi::c_void,
        ) -> i32;
        fn SetEndOfFile(hFile: isize) -> i32;
        fn FlushFileBuffers(hFile: isize) -> i32;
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
        let wide: Vec<u16> = OsStr::new(path.as_os_str())
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut vol = [0u16; 260];
        unsafe {
            if GetVolumePathNameW(wide.as_ptr(), vol.as_mut_ptr(), vol.len() as u32) != 0 {
                let mut spc = 0u32;
                let mut bps = 0u32;
                let mut unused1 = 0u32;
                let mut unused2 = 0u32;
                if GetDiskFreeSpaceW(vol.as_ptr(), &mut spc, &mut bps, &mut unused1, &mut unused2)
                    != 0
                    && spc > 0
                    && bps > 0
                {
                    return (spc as u64) * (bps as u64);
                }
            }
        }
        4096
    }

    // For a disk device GetFileSizeEx can fail even when its extent is
    // known. Ask the storage driver before attempting a seek. Never round
    // an actual device up to the allocation unit of its containing volume.
    fn disk_length(handle: isize) -> std::io::Result<u64> {
        const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007405c;
        let mut length = 0i64;
        let mut bytes = 0u32;
        let ok = unsafe {
            crate::winproc::sys::DeviceIoControl(
                handle as _,
                IOCTL_DISK_GET_LENGTH_INFO,
                std::ptr::null(),
                0,
                (&mut length as *mut i64).cast(),
                8,
                &mut bytes,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && bytes == 8 && length > 0 {
            return Ok(length as u64);
        }
        let mut start = 0;
        if unsafe { SetFilePointerEx(handle, 0, &mut start, 1) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if unsafe { SetFilePointerEx(handle, 0, &mut length, 2) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if unsafe { SetFilePointerEx(handle, start, std::ptr::null_mut(), 0) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if length <= 0 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok(length as u64)
    }

    pub fn named_size(file: &std::fs::File, path: &Path) -> std::io::Result<(u64, u64)> {
        use std::os::windows::io::AsRawHandle;
        let h = file.as_raw_handle() as isize;
        match file.metadata() {
            Ok(m) if m.is_file() && m.len() != 0 => Ok((m.len(), block_size_for(path))),
            Ok(m) if m.is_file() && !super::raw_disk(path) => Ok((0, block_size_for(path))),
            Ok(m) if unsafe { GetFileType(h) } != 1 => Ok((m.len(), 1)),
            Ok(_) => disk_length(h).map(|len| (len, 1)),
            Err(e) if unsafe { GetFileType(h) } == 1 => {
                disk_length(h).map(|len| (len, 1)).map_err(|_| e)
            }
            Err(e) => Err(e),
        }
    }

    /// The shape of the `shred -` sink.
    ///
    /// `Disk` is a regular file: it has a size and a rewindable offset, so
    /// GNU's dopass can put every pass on the SAME bytes (`dorewind`,
    /// shred.c:466-484). `Device` is a non-terminal character device (NUL
    /// and friends): no size, no meaningful offset.
    pub enum StdoutSink {
        Disk {
            handle: isize,
            size: u64,
            block: u64,
        },
        AppendOnly,
        StatError(std::io::Error),
        Device,
    }

    /// `do_wipefd`'s type gate (shred.c:816-853): only a terminal char
    /// device, a FIFO and a socket are refused; a regular file and a
    /// non-terminal character device are wiped (#917).
    pub fn stdout_shred_sink() -> Option<StdoutSink> {
        const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
        const FILE_TYPE_DISK: u32 = 0x0001;
        const FILE_TYPE_CHAR: u32 = 0x0002;
        const FILE_TYPE_PIPE: u32 = 0x0003;
        let h = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if h == 0 || h == -1 {
            return None;
        }
        let ftype = unsafe { GetFileType(h) };
        if ftype == FILE_TYPE_PIPE {
            return None;
        }
        if ftype == FILE_TYPE_CHAR {
            let mut mode = 0u32;
            if unsafe { GetConsoleMode(h, &mut mode) } != 0 {
                return None;
            }
            return Some(StdoutSink::Device);
        }
        if ftype == FILE_TYPE_DISK {
            #[link(name = "ntdll")]
            unsafe extern "system" {
                fn RtlNtStatusToDosError(status: i32) -> u32;
                fn NtQueryInformationFile(
                    h: isize,
                    status: *mut [usize; 2],
                    info: *mut u32,
                    len: u32,
                    class: u32,
                ) -> i32;
            }
            let mut access = 0;
            let mut status = [0; 2];
            // FileAccessInformation: FILE_APPEND_DATA without FILE_WRITE_DATA.
            let rc = unsafe { NtQueryInformationFile(h, &mut status, &mut access, 4, 8) };
            // Without the granted access mask an append-only write could
            // succeed without overwriting any original bytes before -u.
            if rc != 0 {
                let code = unsafe { RtlNtStatusToDosError(rc) };
                return Some(StdoutSink::StatError(std::io::Error::from_raw_os_error(
                    code as i32,
                )));
            }
            if access & 6 == 4 {
                return Some(StdoutSink::AppendOnly);
            }
            let mut size = 0;
            if unsafe { GetFileSizeEx(h, &mut size) } == 0 {
                let e = std::io::Error::last_os_error();
                return Some(match disk_length(h) {
                    Ok(size) => StdoutSink::Disk {
                        handle: h,
                        size,
                        block: 1,
                    },
                    Err(_) => StdoutSink::StatError(e),
                });
            }
            let mut path = vec![0; 32768];
            let n = unsafe { GetFinalPathNameByHandleW(h, path.as_mut_ptr(), path.len() as u32, 0) }
                as usize;
            let block = if n > 0 && n < path.len() {
                block_size_for(Path::new(&String::from_utf16_lossy(&path[..n])))
            } else {
                4096
            };
            return Some(StdoutSink::Disk {
                handle: h,
                size,
                block,
            });
        }
        Some(StdoutSink::Device)
    }

    /// `dorewind` for a file-backed fd 1: seek to offset 0 so the pass
    /// overwrites the same bytes instead of appending.
    pub fn stdout_rewind(handle: isize) -> bool {
        let mut new_pos = 0i64;
        unsafe { SetFilePointerEx(handle, 0, &mut new_pos, 0) != 0 }
    }

    /// Write `buf` at the current offset through the process handle (the
    /// injected `Io::stdout` is an append-only stream in the ABI shape, so
    /// a rewound pass cannot be expressed through it).
    pub fn stdout_write_all(handle: isize, buf: &[u8]) -> bool {
        let mut done = 0usize;
        while done < buf.len() {
            let mut written = 0u32;
            let chunk = (buf.len() - done).min(u32::MAX as usize) as u32;
            let ok = unsafe {
                WriteFile(
                    handle,
                    buf[done..].as_ptr(),
                    chunk,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return false;
            }
            done += written as usize;
        }
        true
    }

    pub fn sync_disk(handle: isize) -> std::io::Result<()> {
        // The caller owns fd 1. Flush the same handle used by WriteFile
        // without closing it or taking ownership of it.
        if unsafe { FlushFileBuffers(handle) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// GNU's `ftruncate (fd, 0)` for `-u` on `-` (shred.c:938-947).
    pub fn stdout_truncate(handle: isize) -> bool {
        unsafe {
            SetFilePointerEx(handle, 0, std::ptr::null_mut(), 0) != 0 && SetEndOfFile(handle) != 0
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use std::fs::File;
    use std::io::Read;
    use std::path::Path;

    pub fn fill_csprng(buf: &mut [u8]) -> bool {
        if let Ok(mut f) = File::open("/dev/urandom") {
            return f.read_exact(buf).is_ok();
        }
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (i.wrapping_mul(31).wrapping_add(7)) as u8;
        }
        true
    }

    pub fn named_size(file: &File, path: &Path) -> std::io::Result<(u64, u64)> {
        file.metadata().map(|m| (m.len(), block_size_for(path)))
    }

    pub fn block_size_for(_path: &Path) -> u64 {
        4096
    }

    pub enum StdoutSink {
        Disk {
            handle: isize,
            size: u64,
            block: u64,
        },
        AppendOnly,
        StatError(std::io::Error),
        Device,
    }

    pub fn stdout_shred_sink() -> Option<StdoutSink> {
        // POSIX fd 1: fstat decides. Only the gate matters for the library
        // build; the host composes `Device` for the character-device face.
        Some(StdoutSink::Device)
    }

    pub fn stdout_rewind(_handle: isize) -> bool {
        true
    }

    pub fn stdout_write_all(_handle: isize, _buf: &[u8]) -> bool {
        false
    }

    pub fn stdout_truncate(_handle: isize) -> bool {
        false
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

/// Display spelling of one glob match. `glob::join_display` appends '/'
/// to a root that already ends with a separator (`C:\` + `/` + name), so
/// a matched name can read `C:\/Users/...` or `C://Users/...`. Collapse
/// that one boundary so the quoted spelling is a clean path; the UNC
/// `//server/share` root and every inner separator stay as they are.
fn glob_display(matched: &str) -> String {
    let b = matched.as_bytes();
    if b.len() >= 4 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        // "X:\/..." / "X://...": keep the drive designator and one '/'.
        let mut rest = 2usize;
        while rest < b.len() && (b[rest] == b'/' || b[rest] == b'\\') {
            rest += 1;
        }
        if rest > 2 {
            let mut out = String::with_capacity(matched.len());
            out.push_str(&matched[..2]);
            out.push('/');
            out.push_str(&matched[rest..]);
            return out;
        }
    }
    matched.to_string()
}

fn sync_parent_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

/// `dorewind` for the `shred -` sink: a file-backed fd 1 goes back to
/// offset 0 before every pass so each pass rewrites the same bytes; the
/// device face (NUL) has no offset and needs no rewind.
fn stdout_rewind_to_start(handle: Option<isize>) -> bool {
    match handle {
        Some(h) => sys::stdout_rewind(h),
        None => true,
    }
}

/// One write of a `shred -` pass. A file-backed fd 1 is written through
/// its own handle (the injected `io.stdout` is the caller's append-only
/// capture buffer, so it cannot express a rewound second pass); the
/// device face keeps the injected writer.
fn stdout_write(handle: Option<isize>, io: &mut Io, buf: &[u8]) -> bool {
    match handle {
        Some(h) => sys::stdout_write_all(h, buf),
        None => io.stdout.write_all(buf).is_ok(),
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

#[cfg(any(windows, test))]
fn raw_disk(path: &Path) -> bool {
    let name = path.to_string_lossy();
    let Some(rest) = name.strip_prefix(r"\\.\") else {
        return false;
    };
    (rest.len() == 2 && rest.as_bytes()[0].is_ascii_alphabetic() && rest.ends_with(':'))
        || (rest
            .get(..13)
            .is_some_and(|s| s.eq_ignore_ascii_case("physicaldrive"))
            && rest.len() > 13
            && rest[13..].bytes().all(|c| c.is_ascii_digit()))
}

fn wipe_lengths(original: u64, block: u64, limit: Option<u64>, exact: bool) -> [u64; 2] {
    let end = limit.unwrap_or_else(|| {
        if exact {
            original
        } else {
            (original.div_ceil(block) * block).min(i64::MAX as u64)
        }
    });
    // Overwrite resident data before extending the file out of its inode.
    [
        if original < block && original < end {
            original
        } else {
            0
        },
        end,
    ]
}

fn checked_close(file: File) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;
        unsafe extern "system" {
            fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
        }
        if unsafe { CloseHandle(file.into_raw_handle()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    #[cfg(not(windows))]
    drop(file);
    Ok(())
}

fn progress_bytes(n: u64, ceil: bool) -> String {
    let mut divisor = 1;
    let mut unit = "";
    for suffix in ["K", "M", "G", "T", "P", "E"] {
        if n / divisor < 1024 {
            break;
        }
        divisor *= 1024;
        unit = suffix;
    }
    if divisor == 1 {
        return n.to_string();
    }
    let scale = if n / divisor < 10 { 10 } else { 1 };
    let scaled = n as u128 * scale;
    let value = if ceil {
        scaled.div_ceil(divisor as u128)
    } else {
        scaled / divisor as u128
    };
    if scale == 10 && value < 100 {
        format!("{}.{}{unit}", value / 10, value % 10)
    } else {
        format!("{}{unit}", value / scale)
    }
}

pub fn shred_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    shred_with_truncate(args, io, ctx, |file| file.set_len(0))
}

fn shred_with_truncate(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    truncate: impl Fn(&File) -> std::io::Result<()>,
) -> CmdResult {
    let remove_mode = std::cell::Cell::new("wipesync");
    let check_mode = |key: &str, value: Option<&str>, io: &mut Io, ctx: &Ctx, prog: &str| {
        if key == argopt::H_REJECT_MARKER {
            let _ = winux_core::usage_error_in(
                ctx,
                io,
                prog,
                &argopt::invalid_option(ctx, "h"),
                winux_core::TryHelpFamily::Bare,
            );
            return Some(1);
        }
        if key != "remove" {
            return None;
        }
        let how = value?;
        const WORDS: &[&str] = &["unlink", "wipe", "wipesync"];
        let mut matched: Option<&str> = None;
        let mut matches = 0usize;
        for &w in WORDS {
            if w == how {
                matched = Some(w);
                matches = 1;
                break;
            }
            if w.starts_with(how) {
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
            return Some(1);
        }
        remove_mode.set(matched.unwrap());
        None
    };
    let parsed = match argopt::parse_with_optional_long(
        "shred",
        args,
        OPTS,
        io,
        ctx,
        1,
        Some(&check_mode),
        None,
        None,
        winux_core::TryHelpFamily::Bare,
        &["remove"],
    ) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = io
            .stdout
            .write_all(winux_core::i18n::text(ctx, "command.shred.help", HELP).as_bytes());
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("shred", "Colin Plumb")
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
    let remove = parsed.has("u") || parsed.has("remove");
    let remove_how = remove_mode.get();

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
                let _ = writeln!(
                    io.stderr,
                    "shred: {}: {}",
                    fsutil::quotef(&random_source),
                    fsutil::reason(&e)
                );
                return Ok(1);
            }
        }
    } else {
        None
    };

    // A failed source cannot supply later passes or later operands either.
    let source_failed = std::cell::Cell::new(false);
    let mut fill_random = |buf: &mut [u8], io: &mut Io| -> std::io::Result<bool> {
        let Some(f) = source_file.as_mut() else {
            return Ok(sys::fill_csprng(buf));
        };
        if let Err(e) = f.read_exact(buf) {
            source_failed.set(true);
            let reason = if e.kind() == std::io::ErrorKind::UnexpectedEof {
                winux_core::i18n::text(ctx, "command.shred.error.source_eof", "end of file")
            } else {
                fsutil::reason(&e).to_string()
            };
            writeln!(
                io.stderr,
                "shred: {}: {reason}",
                fsutil::quoteaf(&random_source)
            )?;
            return Ok(false);
        }
        Ok(true)
    };

    let mut wipe = |mut file: Option<&mut File>,
                    handle: Option<isize>,
                    original: u64,
                    block: u64,
                    target_exact: bool,
                    exp: &str,
                    io: &mut Io|
     -> std::io::Result<bool> {
        if original > i64::MAX as u64 {
            let message = winux_core::i18n::text(
                ctx,
                "command.shred.error.negative_size",
                "file has negative size",
            );
            writeln!(io.stderr, "shred: {exp}: {message}")?;
            return Ok(false);
        }
        let total = passes + u64::from(zero_fill);
        let mut buf = vec![0; 64 * 1024];
        for (stage, size) in wipe_lengths(original, block, size_limit, target_exact)
            .into_iter()
            .enumerate()
        {
            if size == 0 {
                continue;
            }
            for pass in 0..total {
                let zero = pass == passes;
                let label = if zero { "000000" } else { "random" };
                let show = verbose && stage == 1;
                let mut timer = std::time::Instant::now();
                let mut reported = false;
                if show {
                    writeln!(
                        io.stderr,
                        "shred: {exp}: pass {}/{total} ({label})...",
                        pass + 1
                    )?;
                }
                if let Some(f) = file.as_mut() {
                    if f.seek(SeekFrom::Start(0)).is_err() {
                        return Ok(false);
                    }
                } else if !stdout_rewind_to_start(handle) {
                    return Ok(false);
                }
                if zero {
                    buf.fill(0);
                }
                let mut done = 0;
                while done < size {
                    let count = (size - done).min(buf.len() as u64) as usize;
                    let chunk = &mut buf[..count];
                    if !zero && !fill_random(chunk, io)? {
                        return Ok(false);
                    }
                    if let Some(f) = file.as_mut() {
                        if f.write_all(chunk).is_err() {
                            return Ok(false);
                        }
                    } else if !stdout_write(handle, io, chunk) {
                        return Ok(false);
                    }
                    done += count as u64;
                    if show && (timer.elapsed().as_secs() >= 5 || (reported && done == size)) {
                        let pct = done as u128 * 100 / size as u128;
                        writeln!(
                            io.stderr,
                            "shred: {exp}: pass {}/{total} ({label})...{}/{} {pct}%",
                            pass + 1,
                            progress_bytes(done, done == size),
                            progress_bytes(size, true)
                        )?;
                        reported = true;
                        timer = std::time::Instant::now();
                    }
                }
                let sync = match (file.as_mut(), handle) {
                    (Some(f), _) => f.sync_data(),
                    #[cfg(windows)]
                    (None, Some(h)) => sys::sync_disk(h),
                    (None, _) => io.stdout.flush(),
                };
                if let Err(e) = sync {
                    let message =
                        winux_core::i18n::text(ctx, "command.shred.error.sync", "error syncing");
                    writeln!(io.stderr, "shred: {exp}: {message}: {}", fsutil::reason(&e))?;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    };

    let mut exit_code = 0u32;

    for pos in &parsed.positionals {
        let filename = pos.to_string_lossy();
        // #1240: fold the POSIX drive dialect ("/c/...", "/mnt/c/...",
        // "/cygdrive/c/...") BEFORE the glob pass, so a wildcard expands
        // against the drive the operand names. glob_expand_in's
        // split_glob_root only understands native roots ("C:\", "\\server"),
        // so the raw "/c/.../g*.txt" text was enumerated as "/c" under the
        // root "/": the read_dir of the folded spelling "//c/..." failed,
        // the pattern came back unmatched, and shred then opened the
        // literal pattern ("failed to open for writing", rc 1) instead of
        // the file it matched.
        let glob_pattern = winux_core::path::normalize_operand(ctx.env, &ctx.cwd, &filename);
        let jobs: Vec<(PathBuf, String)> = if glob::contains_wildcard(&glob_pattern) {
            match glob::glob_expand_in(ctx, &glob_pattern) {
                Some(files) if !files.is_empty() => files
                    .into_iter()
                    // The expansion joins its native root ("C:\") with the
                    // remaining segments on '/', so a matched name reads
                    // "C:\/Users/..."; collapse that redundant separator
                    // boundary for the quoted spelling (1.x quoted the
                    // folded normalized path, shred.cpp jobs.push_back).
                    .map(|f| {
                        let shown = glob_display(&f);
                        (fsutil::resolve(ctx, &f), shown)
                    })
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
            if source_failed.get() {
                return Ok(1);
            }
            let is_stdout = exp == "-";
            if is_stdout {
                // GNU do_wipefd's type gate (shred.c:816-853) and the size
                // it wipes: -s N, else the regular file's st_size rounded
                // up to the block size (shred.c:867-875). A non-regular
                // sink (NUL) has no size and covers nothing without -s.
                let sink = match sys::stdout_shred_sink() {
                    Some(s) => s,
                    None => {
                        let _ = writeln!(io.stderr, "shred: -: invalid file type");
                        exit_code = 1;
                        continue;
                    }
                };
                let (handle, original, block) = match sink {
                    sys::StdoutSink::Disk {
                        handle,
                        size,
                        block,
                    } => (Some(handle), size, block),
                    sys::StdoutSink::Device => (None, 0, 1),
                    sys::StdoutSink::AppendOnly => {
                        let message = winux_core::i18n::text(
                            ctx,
                            "command.shred.error.append",
                            "cannot shred append-only file descriptor",
                        );
                        writeln!(io.stderr, "shred: -: {message}")?;
                        exit_code = 1;
                        continue;
                    }
                    sys::StdoutSink::StatError(e) => {
                        writeln!(io.stderr, "shred: -: fstat failed: {}", fsutil::reason(&e))?;
                        exit_code = 1;
                        continue;
                    }
                };
                if handle.is_some() {
                    io.stdout.flush()?;
                }
                let wipe_ok = wipe(None, handle, original, block, exact, &exp, io)?;
                if !wipe_ok {
                    exit_code = 1;
                }
                // GNU's ftruncate (fd, 0) for -u on '-' (shred.c:938-947).
                if remove && wipe_ok {
                    if let Some(h) = handle {
                        if !sys::stdout_truncate(h) {
                            exit_code = 1;
                        }
                    }
                }
                continue;
            }

            let mut file = match OpenOptions::new().write(true).open(&resolved) {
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
                    match OpenOptions::new().write(true).open(&resolved) {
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

            let (size, block) = match sys::named_size(&file, &resolved) {
                Ok(pair) => pair,
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "shred: {exp}: fstat failed: {}",
                        fsutil::reason(&e)
                    );
                    exit_code = 1;
                    continue;
                }
            };
            let target_exact = exact || file.metadata().is_ok_and(|m| !m.is_file());
            let mut wipe_ok = wipe(Some(&mut file), None, size, block, target_exact, &exp, io)?;
            if !wipe_ok {
                exit_code = 1;
            }
            if remove && wipe_ok {
                if let Err(e) = truncate(&file) {
                    // GNU ignores truncate failures on non-regular targets.
                    // Preserve the name if the file type is unknown.
                    if !file.metadata().is_ok_and(|m| !m.is_file()) {
                        // fsutil::reason interprets InvalidInput as a path error.
                        let reason = if e.kind() == std::io::ErrorKind::InvalidInput {
                            "Invalid argument"
                        } else {
                            fsutil::reason(&e)
                        };
                        let detail = tr!(
                            ctx,
                            "command.shred.error.truncate",
                            "error truncating: {reason}",
                            reason = reason
                        );
                        let _ = writeln!(io.stderr, "shred: {exp}: {detail}");
                        wipe_ok = false;
                        exit_code = 1;
                    }
                }
            }
            if let Err(e) = checked_close(file) {
                let message =
                    winux_core::i18n::text(ctx, "command.shred.error.close", "failed to close");
                writeln!(io.stderr, "shred: {exp}: {message}: {}", fsutil::reason(&e))?;
                exit_code = 1;
                continue;
            }
            if remove && wipe_ok && !remove_one(&resolved, &exp, remove_how, verbose, io) {
                exit_code = 1;
            }
        }
    }

    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[cfg(windows)]
    #[test]
    fn disk_sync_reports_errors_and_leaves_the_handle_open() {
        use std::os::windows::io::AsRawHandle;
        let sc = ScratchCtx::new("shred-disk-sync");
        let mut file = File::create(sc.path("disk")).unwrap();
        file.write_all(b"first").unwrap();
        sys::sync_disk(file.as_raw_handle() as isize).unwrap();
        file.write_all(b"second").unwrap();
        assert!(sys::sync_disk(0).is_err());
    }

    #[test]
    fn verbose_zero_pass_reports_the_actual_pattern() {
        let sc = ScratchCtx::new("shred-zero-verbose");
        std::fs::write(sc.path("f"), b"123456").unwrap();
        let args = ["-n", "0", "-z", "-v", "f"].map(OsString::from);
        let mut io = MemIo::new("");
        assert_eq!(shred_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(io.err(), "shred: f: pass 1/1 (000000)...\n");
        assert_eq!(std::fs::read(sc.path("f")).unwrap(), vec![0; 4096]);
    }

    #[test]
    fn device_extents_have_no_slack() {
        assert!(raw_disk(Path::new(r"\\.\PhysicalDrive10")));
        assert!(raw_disk(Path::new(r"\\.\Z:")));
        assert!(!raw_disk(Path::new(r"\\.\Z:\file")));
        assert!(!raw_disk(Path::new(r"\\.\PhysicalDrive0\file")));
        assert_eq!(wipe_lengths(4608, 1, None, false), [0, 4608]);
    }

    #[test]
    fn small_files_before_slack() {
        assert_eq!(wipe_lengths(6, 4096, None, false), [6, 4096]);
        assert_eq!(wipe_lengths(6, 4096, None, true), [0, 6]);
        assert_eq!(wipe_lengths(6, 4096, Some(8), true), [6, 8]);
        assert_eq!(wipe_lengths(6, 4096, Some(0), false), [0, 0]);
        assert_eq!(progress_bytes(4096, true), "4.0K");
    }

    #[test]
    fn shred_exact_zero_and_remove() {
        let sc = ScratchCtx::new("shred-basic");
        let ctx = sc.ctx();
        std::fs::write(sc.path("s.bin"), "top-secret").unwrap();

        let mut io1 = MemIo::new("");
        let args1 = vec![
            OsString::from("-n"),
            OsString::from("1"),
            OsString::from("-z"),
            OsString::from("-x"),
            OsString::from("s.bin"),
        ];
        assert_eq!(shred_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        let wiped = std::fs::read(sc.path("s.bin")).unwrap();
        assert_eq!(wiped, vec![0u8; 10]);

        let mut io2 = MemIo::new("");
        let args2 = vec![
            OsString::from("-n"),
            OsString::from("1"),
            OsString::from("-u"),
            OsString::from("s.bin"),
        ];
        assert_eq!(shred_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert!(!sc.path("s.bin").exists());
    }

    #[test]
    fn incomplete_pass_never_truncates_or_removes() {
        let sc = ScratchCtx::new("shred-short-source");
        fs::write(sc.path("f"), b"secret").unwrap();
        fs::write(sc.path("source"), b"abc").unwrap();
        let args = ["-x", "-n", "1", "-u", "--random-source=source", "f"].map(OsString::from);
        let mut io = MemIo::new("");
        let rc = shred_with_truncate(&args, &mut io.split(), &sc.ctx(), |_| {
            panic!("truncate after failed overwrite")
        });
        assert_eq!(rc.unwrap(), 1);
        assert_eq!(io.err(), "shred: 'source': end of file\n");
        assert_eq!(fs::read(sc.path("f")).unwrap(), b"secret");
    }

    #[test]
    fn failed_truncate_keeps_the_file() {
        let sc = ScratchCtx::new("shred-truncate");
        let path = sc.path("f");
        std::fs::write(&path, b"data").unwrap();
        for size in ["4", "0"] {
            let mut io = MemIo::new("");
            let args = ["-n", "0", "-s", size, "-u", "f"].map(OsString::from);
            let rc = shred_with_truncate(&args, &mut io.split(), &sc.ctx(), |_| {
                Err(std::io::ErrorKind::InvalidInput.into())
            });
            assert_eq!(rc.unwrap(), 1);
            assert_eq!(io.err(), "shred: f: error truncating: Invalid argument\n");
            assert_eq!(std::fs::read(&path).unwrap(), b"data");
        }
    }

    #[test]
    fn remove_values_respect_option_boundaries() {
        let sc = ScratchCtx::new("shred-optional-remove");
        for opt in ["--re=unlink", "--rem=unlink", "--remove=unlink", "--remove"] {
            fs::write(sc.path("f"), b"secret").unwrap();
            let mut io = MemIo::new("");
            let args = ["-n0", opt, "f"].map(OsString::from);
            assert_eq!(shred_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
            assert!(!sc.path("f").exists());
        }
        let name = "--remove=unlink";
        fs::write(sc.path(name), b"secret").unwrap();
        let mut io = MemIo::new("");
        let args = ["-n0", "-z", "-x", "--", name].map(OsString::from);
        assert_eq!(shred_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(fs::read(sc.path(name)).unwrap(), [0; 6]);
        let args = ["--rem=bad", "--help"].map(OsString::from);
        assert_eq!(shred_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 1);
        assert!(io.err().contains("invalid argument 'bad'"));
    }

    #[test]
    fn invalid_options_reported_before_missing_operand() {
        let sc = ScratchCtx::new("shred-opts");
        let ctx = sc.ctx();

        let mut io = MemIo::new("");
        let args = vec![OsString::from("--remove=")];
        assert_eq!(shred_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert!(io.err().contains("ambiguous argument '' for '--remove'"));
    }

    #[test]
    fn rejects_long_u_and_short_h_without_touching_file() {
        let sc = ScratchCtx::new("shred-reject-u-h");
        let ctx = sc.ctx();
        let path = sc.path("keep.txt");
        fs::write(&path, b"important").unwrap();

        let mut io = MemIo::new("");
        let args = ["-n0", "--u", "keep.txt"].map(OsString::from);
        assert_eq!(shred_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert!(io.err().contains("unrecognized option '--u'"));
        assert_eq!(fs::read(&path).unwrap(), b"important");

        let mut io = MemIo::new("");
        let args = ["-h"].map(OsString::from);
        assert_eq!(shred_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert!(io.err().contains("invalid option -- 'h'"));

        let mut io = MemIo::new("");
        let args = ["-h", "--help"].map(OsString::from);
        assert_eq!(shred_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert!(io.err().contains("invalid option -- 'h'"));

        let mut io = MemIo::new("");
        let args = ["--help", "-h"].map(OsString::from);
        assert_eq!(shred_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert!(io.out().contains("Usage: shred"));
    }
}
