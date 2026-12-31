//! Windows filesystem FFI shared by the wave3a commands that touch the
//! Windows value model (`stat`, `touch`, `ln`): raw kernel32/advapi32
//! declarations in the same family the 1.x C++ applets use, so the Rust
//! value model matches `src/commands/{stat,touch,ln}.cpp` on main.
//!
//! * times: FILETIME (100ns since 1601-01-01) <-> Unix epoch seconds;
//!   naive local datetimes go through TzSpecificLocalTimeToSystemTime so
//!   DST-aware conversion never touches the CRT global timezone.
//! * metadata: CreateFileW(FILE_FLAG_BACKUP_SEMANTICS [+ OPEN_REPARSE_POINT
//!   for lstat]) -> GetFileInformationByHandleEx(FileBasicInfo) for the
//!   four timestamps plus GetFileInformationByHandle for size / link count
//!   / volume serial / file index.
//! * owner/group: GetNamedSecurityInfoW -> LookupAccountSidW; the numeric
//!   id is the 1.x formula from `src/utils/win32.cppm` (0x30000+RID for
//!   domain accounts, 0x60000+RID for mandatory-label authority, else RID).
//! * links: CreateHardLinkW; CreateSymbolicLinkW with the
//!   SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE bit (fails with
//!   ERROR_PRIVILEGE_NOT_HELD -> "Operation not permitted" outside
//!   Developer Mode, the documented 1.x behavior).
//!
//! Linux implements path metadata, link creation and unlink. Other
//! non-Windows operations below still include stubs.

use std::ffi::c_void;
use std::path::Path;

use winux_core::Ctx;

#[allow(clippy::upper_case_acronyms)]
pub type DWORD = u32;
#[allow(clippy::upper_case_acronyms)]
pub type WCHAR = u16;
#[allow(clippy::upper_case_acronyms)]
pub type WORD = u16;
pub type Handle = *mut c_void;

pub const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
pub const FILE_FLAG_BACKUP_SEMANTICS: DWORD = 0x0200_0000;
pub const FILE_FLAG_OPEN_REPARSE_POINT: DWORD = 0x0020_0000;
pub const FILE_READ_ATTRIBUTES: DWORD = 0x0080;
pub const ERROR_PRIVILEGE_NOT_HELD: DWORD = 1314;
pub const ERROR_CANT_ACCESS_FILE: DWORD = 1920;
/// ERROR_INVALID_HANDLE: the closed-stdin shape `stat -` reports as GNU's
/// EBADF ("Bad file descriptor").
pub const ERROR_INVALID_HANDLE: DWORD = 6;

/// POSIX MAXSYMLINKS: the resolve budget for a chain of links the object
/// manager does not follow by itself (#1652).
pub const MAX_SYMLINK_FOLLOW: u32 = 40;

/// WSL DrvFs POSIX symlink reparse tag (ntifs.h
/// IO_REPARSE_TAG_LX_SYMLINK). Windows' object manager does not resolve
/// these links, so any GNU-style dereference has to read the stored POSIX
/// target and resolve it in user space.
pub const IO_REPARSE_TAG_LX_SYMLINK: DWORD = 0xA000_001D;
pub const IO_REPARSE_TAG_MOUNT_POINT: DWORD = 0xA000_0003;
pub const FSCTL_GET_REPARSE_POINT: DWORD = 0x0009_00A8;
pub const FSCTL_SET_REPARSE_POINT: DWORD = 0x0009_00A4;

pub const STD_INPUT_HANDLE: DWORD = -10i32 as DWORD;
pub const FILE_TYPE_DISK: DWORD = 0x0001;
pub const FILE_TYPE_CHAR: DWORD = 0x0002;
pub const FILE_TYPE_PIPE: DWORD = 0x0003;

pub const SYMBOLIC_LINK_FLAG_FILE: DWORD = 0;
pub const SYMBOLIC_LINK_FLAG_DIRECTORY: DWORD = 0x1;
pub const SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE: DWORD = 0x2;

pub const FILE_BASIC_INFO_CLASS: i32 = 0; // FileBasicInfo

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct FileTime {
    pub low: DWORD,
    pub high: DWORD,
}

impl FileTime {
    pub fn as_u64(&self) -> u64 {
        (self.high as u64) << 32 | self.low as u64
    }
    pub fn from_u64(v: u64) -> Self {
        FileTime {
            low: v as u32,
            high: (v >> 32) as u32,
        }
    }
    /// Unix epoch seconds (may be negative) and the 100ns remainder.
    pub fn to_epoch(&self) -> (i64, i64) {
        let ticks = self.as_u64() as i64;
        let delta = ticks - 116_444_736_000_000_000i64;
        (delta.div_euclid(10_000_000), delta.rem_euclid(10_000_000))
    }
    pub fn from_epoch(secs: i64, nanos: u32) -> Self {
        let ticks = secs * 10_000_000 + (nanos / 100) as i64 + 116_444_736_000_000_000i64;
        FileTime::from_u64(ticks as u64)
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SystemTime {
    pub year: WORD,
    pub month: WORD,
    pub day_of_week: WORD,
    pub day: WORD,
    pub hour: WORD,
    pub minute: WORD,
    pub second: WORD,
    pub milliseconds: WORD,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct FileBasicInfo {
    pub creation_time: i64,
    pub last_access_time: i64,
    pub last_write_time: i64,
    pub change_time: i64,
    pub file_attributes: DWORD,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct ByHandleFileInformation {
    pub attributes: DWORD,
    pub creation_time: FileTime,
    pub last_access_time: FileTime,
    pub last_write_time: FileTime,
    pub volume_serial: DWORD,
    pub size_high: DWORD,
    pub size_low: DWORD,
    pub links: DWORD,
    pub index_high: DWORD,
    pub index_low: DWORD,
}

/// Metadata snapshot for one path (stat's Windows value model).
#[derive(Default, Clone)]
pub struct FileMeta {
    pub is_symlink: bool,
    pub is_dir: bool,
    pub size: u64,
    pub links: u64,
    pub volume_serial: u32,
    pub index: u64,
    pub atime: FileTime,
    pub mtime: FileTime,
    pub ctime: FileTime,
    pub btime: FileTime,
    pub read_only: bool,
    pub character_device: bool,
    /// Native pipe node. Windows marker files still need the bridge probe.
    pub is_fifo: bool,
}

/// `fstat(0)` shape for `stat -` (#1653): GNU's FIFO / character-special /
/// regular-file distinction comes from the HANDLE's file type, not from a
/// path's attributes.
pub struct StdinMeta {
    pub meta: FileMeta,
    pub fifo: bool,
}

#[cfg(windows)]
pub mod imp {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: DWORD,
            share: DWORD,
            security: *mut c_void,
            disposition: DWORD,
            flags: DWORD,
            template: Handle,
        ) -> Handle;
        fn CloseHandle(h: Handle) -> i32;
        fn GetFileInformationByHandle(h: Handle, info: *mut ByHandleFileInformation) -> i32;
        fn GetFileInformationByHandleEx(
            h: Handle,
            class: i32,
            info: *mut c_void,
            size: DWORD,
        ) -> i32;
        fn DeleteFileW(name: *const u16) -> i32;
        fn SetFileTime(
            h: Handle,
            ctime: *const FileTime,
            atime: *const FileTime,
            mtime: *const FileTime,
        ) -> i32;
        fn CreateHardLinkW(link: *const u16, existing: *const u16, security: *mut c_void) -> i32;
        // CreateSymbolicLinkW returns BOOLEAN (winnt.h: UCHAR), NOT BOOL
        // (windef.h: int, like every `-> i32` above). Declaring the 1-byte
        // return as i32 reads the full EAX whose upper bits are undefined
        // for a sub-register return on x64 — a refusal (AL = 0) could
        // masquerade as success. This declaration is the wave3a ln -s fix.
        fn CreateSymbolicLinkW(link: *const u16, target: *const u16, flags: DWORD) -> u8;
        fn SystemTimeToFileTime(st: *const SystemTime, ft: *mut FileTime) -> i32;
        fn FileTimeToSystemTime(ft: *const FileTime, st: *mut SystemTime) -> i32;
        // fifo-bridge endpoint plumbing (#1038 port; 1.x file_io.cppm
        // open_fifo_read/write_handle): the reader creates the server end
        // and blocks in ConnectNamedPipe, the writer polls CreateFileW.
        fn ReadFile(
            h: Handle,
            buf: *mut c_void,
            to_read: DWORD,
            read: *mut DWORD,
            overlapped: Handle,
        ) -> i32;
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: DWORD,
            pipe_mode: DWORD,
            max_instances: DWORD,
            out_size: DWORD,
            in_size: DWORD,
            default_timeout: DWORD,
            security: *mut c_void,
        ) -> Handle;
        fn ConnectNamedPipe(pipe: Handle, overlapped: Handle) -> i32;
        fn WaitNamedPipeW(name: *const u16, timeout: DWORD) -> i32;
        fn Sleep(ms: DWORD);
        fn SystemTimeToTzSpecificLocalTime(
            tz: *mut c_void,
            utc: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
        fn TzSpecificLocalTimeToSystemTime(
            tz: *mut c_void,
            local: *const SystemTime,
            utc: *mut SystemTime,
        ) -> i32;
        fn GetFileAttributesW(name: *const u16) -> DWORD;
        fn GetFileType(h: Handle) -> DWORD;
        fn DeviceIoControl(
            h: Handle,
            code: DWORD,
            in_buf: *mut c_void,
            in_size: DWORD,
            out_buf: *mut c_void,
            out_size: DWORD,
            returned: *mut DWORD,
            overlapped: *mut c_void,
        ) -> i32;
        #[allow(dead_code)]
        fn SetFileAttributesW(name: *const u16, attrs: DWORD) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn GetNamedSecurityInfoW(
            name: *const u16,
            object_type: DWORD,
            info: DWORD,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut c_void,
            security: *mut *mut c_void,
        ) -> DWORD;
        fn LookupAccountSidW(
            system: *const u16,
            sid: *mut c_void,
            name: *const u16,
            name_size: *mut DWORD,
            domain: *const u16,
            domain_size: *mut DWORD,
            use_: *mut DWORD,
        ) -> i32;
        fn IsValidSid(sid: *mut c_void) -> i32;
        fn GetSidSubAuthorityCount(sid: *mut c_void) -> *mut u8;
        fn GetSidSubAuthority(sid: *mut c_void, index: DWORD) -> *mut DWORD;
        fn GetSidIdentifierAuthority(sid: *mut c_void) -> *mut u8;
        fn LocalFree(h: Handle) -> Handle;
        fn SetNamedSecurityInfoW(
            name: *mut u16,
            object_type: DWORD,
            info: DWORD,
            owner: *mut c_void,
            group: *mut c_void,
            dacl: *mut c_void,
            sacl: *mut c_void,
        ) -> DWORD;
        fn InitializeAcl(acl: *mut c_void, acl_length: DWORD, revision: DWORD) -> i32;
        fn AddAccessAllowedAceEx(
            acl: *mut c_void,
            ace_revision: DWORD,
            ace_flags: DWORD,
            mask: DWORD,
            sid: *mut c_void,
        ) -> i32;
        fn AllocateAndInitializeSid(
            authority: *const SidIdentifierAuthority,
            sub_count: u8,
            s0: DWORD,
            s1: DWORD,
            s2: DWORD,
            s3: DWORD,
            s4: DWORD,
            s5: DWORD,
            s6: DWORD,
            s7: DWORD,
            sid: *mut *mut c_void,
        ) -> i32;
        fn FreeSid(sid: *mut c_void) -> *mut c_void;
        fn EqualSid(a: *mut c_void, b: *mut c_void) -> i32;
        fn GetLengthSid(sid: *mut c_void) -> DWORD;
        fn GetAce(acl: *mut Acl, index: DWORD, ace: *mut *mut c_void) -> i32;
    }

    #[repr(C)]
    struct SidIdentifierAuthority {
        value: [u8; 6],
    }

    /// NT ACL / ACE layout (winnt.h ACL, ACE_HEADER, ACCESS_ALLOWED_ACE):
    /// the same shape getfacl.rs walks.
    #[repr(C)]
    struct Acl {
        acl_revision: u8,
        sbz1: u8,
        acl_size: u16,
        ace_count: u16,
        sbz2: u16,
    }

    #[repr(C)]
    struct AceHeader {
        ace_type: u8,
        ace_flags: u8,
        ace_size: u16,
    }

    #[repr(C)]
    struct AccessAce {
        header: AceHeader,
        mask: DWORD,
        sid_start: DWORD,
    }

    const SE_FILE_OBJECT: DWORD = 1;
    const OWNER_SECURITY_INFORMATION: DWORD = 0x1;
    const GROUP_SECURITY_INFORMATION: DWORD = 0x2;
    const DACL_SECURITY_INFORMATION: DWORD = 0x4;
    // The PROTECTED flag lives in the high bits (winnt.h): PROTECTED_DACL
    // is 0x80000000, NOT the low-nibble OWNER bit 0x1.
    const PROTECTED_DACL_SECURITY_INFORMATION: DWORD = 0x8000_0000;
    const ACL_REVISION: DWORD = 2;
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const ACCESS_DENIED_ACE_TYPE: u8 = 1;
    const OBJECT_INHERIT_ACE: DWORD = 0x1;
    const CONTAINER_INHERIT_ACE: DWORD = 0x2;
    const SECURITY_WORLD_SID_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 1];
    const SECURITY_WORLD_RID: DWORD = 0;
    const SECURITY_NULL_SID_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 0];
    const SECURITY_NULL_RID: DWORD = 0;
    const SECURITY_NT_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 5];
    const SECURITY_LOCAL_SYSTEM_RID: DWORD = 18;
    const SECURITY_BUILTIN_DOMAIN_RID: DWORD = 32;
    const DOMAIN_ALIAS_RID_ADMINS: DWORD = 544;
    const FILE_READ_DATA: DWORD = 0x0001;
    const FILE_WRITE_DATA: DWORD = 0x0002;
    const FILE_APPEND_DATA: DWORD = 0x0004;
    const FILE_READ_EA: DWORD = 0x0008;
    const FILE_WRITE_EA: DWORD = 0x0010;
    const FILE_EXECUTE: DWORD = 0x0020;
    const FILE_DELETE_CHILD: DWORD = 0x0040;
    const FILE_READ_ATTRIBUTES: DWORD = 0x0080;
    const FILE_WRITE_ATTRIBUTES: DWORD = 0x0100;
    const DELETE: DWORD = 0x0001_0000;
    const SYNCHRONIZE: DWORD = 0x0010_0000;
    const STANDARD_RIGHTS_READ: DWORD = 0x0002_0000;
    const STANDARD_RIGHTS_WRITE: DWORD = 0x0002_0000;
    const GENERIC_EXECUTE: DWORD = 0x2000_0000;
    const GENERIC_WRITE: DWORD = 0x4000_0000;
    const GENERIC_ALL: DWORD = 0x1000_0000;
    const FILE_GENERIC_READ: DWORD =
        STANDARD_RIGHTS_READ | FILE_READ_DATA | FILE_READ_ATTRIBUTES | FILE_READ_EA | SYNCHRONIZE;
    const FILE_GENERIC_WRITE: DWORD = STANDARD_RIGHTS_WRITE
        | FILE_WRITE_DATA
        | FILE_WRITE_ATTRIBUTES
        | FILE_WRITE_EA
        | FILE_APPEND_DATA
        | SYNCHRONIZE;
    const FILE_GENERIC_EXECUTE: DWORD =
        STANDARD_RIGHTS_READ | FILE_EXECUTE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
    const GENERIC_READ: DWORD = 0x8000_0000;
    const FILE_SHARE_ALL: DWORD = 0x7;
    const OPEN_EXISTING: DWORD = 3;
    const FILE_ATTRIBUTE_READONLY: DWORD = 0x1;
    const FILE_ATTRIBUTE_DIRECTORY: DWORD = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: DWORD = 0x400;
    const FILE_ATTRIBUTE_DEVICE: DWORD = 0x40;
    const FILE_ATTRIBUTE_NORMAL: DWORD = 0x80;
    const FILE_ATTRIBUTE_SYSTEM: DWORD = 0x4;

    // Named-pipe open modes / error codes for the fifo bridge (1.x
    // file_io.cppm used the same literals).
    const PIPE_ACCESS_INBOUND: DWORD = 0x1;
    const PIPE_TYPE_BYTE: DWORD = 0x0;
    const PIPE_READMODE_BYTE: DWORD = 0x0;
    const PIPE_WAIT: DWORD = 0x0;
    const PIPE_UNLIMITED_INSTANCES: DWORD = 0xff;
    const NMPWAIT_WAIT_FOREVER: DWORD = 0xffff_ffff;
    const ERROR_FILE_NOT_FOUND: DWORD = 2;
    const ERROR_PIPE_BUSY: DWORD = 231;
    const ERROR_PIPE_CONNECTED: DWORD = 539;

    pub fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Whole-operand DOS device probe — the existence gate that replaces
    /// the CRT stat / GetFileAttributesExW path, both of which reject
    /// device names outright (1.x native_path file_attribute_data_w). The
    /// probe itself lives in winux_core::path::imp since the wave3b
    /// shell-namespace port (#1488): one table, one probe, shared by every
    /// crate.
    fn dos_device_meta(dev: &'static str) -> Result<FileMeta, u32> {
        if !winux_core::path::imp::probe_dos_device(dev) && raw_attributes(dev).is_none() {
            // neither an open nor an attribute answer: report the probe
            // error (raw_attributes was the last failing call)
            return Err(kernel32_last_error());
        }
        Ok(FileMeta {
            links: 1,
            character_device: true,
            ..FileMeta::default()
        })
    }

    /// Build an extended-length (\\?\) path for API calls; relative paths
    /// are absolutized against `ctx.cwd` first. Forward slashes are folded
    /// to backslashes because \\?\-prefixed paths get no normalization.
    ///
    /// This is THE operand boundary (1.x native_path.cppm
    /// make_api_path_operand_w + normalize_api_operand_w, routed through
    /// the winux-core port in wave3b #1488): pseudo-devices resolve to
    /// their Windows device names, the /cygdrive/X and /mnt/X prefixes
    /// fold onto the MSYS /X spelling, /X folds onto X:\, carrier colons
    /// fold onto U+F03A, and the remaining POSIX spellings (/tmp, /home,
    /// /usr/..., the bare "/") map through the configured shell tree.
    pub fn api_path(ctx: &Ctx, operand: &str) -> String {
        // #1726: an explicit empty operand is a path, never the cwd —
        // pass it through so every consumer stats "" and reports ENOENT
        // like GNU (the cwd join below used to absolutize "" onto ctx.cwd).
        if operand.is_empty() {
            return String::new();
        }
        // A DOS device name keeps its device magic only WITHOUT the \\?\
        // prefix ("\\?\D:\dir\NUL" is a literal file named NUL, not the
        // null device), so the canonical device name passes through
        // verbatim (any reserved name: NUL, CON, COM4, ...;
        // make_api_path_operand_w keeps it in both normalized and
        // extended).
        if let Some(dev) = winux_core::path::resolve_pseudo_device(operand) {
            return dev.to_string();
        }
        let operand = winux_core::path::normalize_operand(ctx.env, &ctx.cwd, operand);
        let p = if Path::new(&operand).is_absolute() {
            std::path::PathBuf::from(&operand)
        } else {
            ctx.cwd.join(&operand)
        };
        let s = p.to_string_lossy().replace('/', "\\");
        // Collapse dot segments ("." and "..") lexically: the \\?\
        // prefix gets no normalization from the NT loader, so a
        // caller-spelled ".\name" joined against the cwd would reach
        // CreateFileW / CreateHardLinkW as "...\.\name" and fail with
        // ERROR_INVALID_FILENAME, and a ".." component fails exactly
        // the same way (#1872: stat/touch on ANY ".." operand, probed
        // on a real host — GetFileAttributesW("\\?\C:\dir\..") is
        // error 123 while the collapsed spelling answers). 1.x
        // native_path normalized the same segments at the operand
        // boundary.
        let s = collapse_dot_segments(&s);
        // #1869: a result landing on the bare drive ("C:" — however it
        // got there) is not a path at all: "\\?\C:" fails every
        // consumer with ERROR_INVALID_PARAMETER where GNU stats the
        // root. Restore the root separator so a bare-drive result
        // spells the root it names.
        let mut s = s;
        if s.len() == 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
            s.push('\\');
        }
        let s = s;
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return format!(r"\\?\{rest}");
        }
        if let Some(rest) = s.strip_prefix(r"\\") {
            // UNC: \\?\UNC\server\share
            return format!(r"\\?\UNC\{rest}");
        }
        format!(r"\\?\{s}")
    }

    /// Lexically collapse the "." / ".." components of an
    /// already-absolute, backslash-folded path (the `api_path` input
    /// domain). Pure string math — no filesystem touch: "." drops,
    /// ".." pops the previous component, and the pop clamps at the
    /// root (a drive keeps its letter, a UNC spelling keeps
    /// server+share), matching how the Win32 layer resolves a plain
    /// (non-verbatim) path. A climb landing on a bare drive re-gains
    /// the root separator (the #1869 rule), and a trailing separator
    /// survives. A spelling with no dot segment returns byte-for-byte:
    /// doubled separators and other caller spellings stay untouched.
    fn collapse_dot_segments(s: &str) -> String {
        if !s.split('\\').any(|c| c == "." || c == "..") {
            return s.to_string();
        }
        // The head is the prefix ".." may never eat into; `floor` is
        // how many leading components of the rest are the root itself.
        let (head, rest) = if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
            (r"\\?\UNC\", r)
        } else if let Some(r) = s.strip_prefix(r"\\?\") {
            (r"\\?\", r)
        } else if let Some(r) = s.strip_prefix(r"\\") {
            (r"\\", r)
        } else if let Some(r) = s.strip_prefix('\\') {
            ("\\", r)
        } else {
            ("", s)
        };
        let unc = head.ends_with(r"UNC\") || head == r"\\";
        let drive_led = rest.len() >= 2
            && rest.as_bytes()[1] == b':'
            && rest.as_bytes()[0].is_ascii_alphabetic();
        let floor = if unc {
            2 // server + share
        } else if drive_led {
            1 // the drive letter component
        } else {
            0
        };
        let trailing = rest.ends_with('\\');
        let mut stack: Vec<&str> = Vec::new();
        for part in rest.split('\\') {
            match part {
                "" | "." => {}
                ".." => {
                    if stack.len() > floor {
                        stack.pop();
                    }
                }
                _ => stack.push(part),
            }
        }
        let mut joined = stack.join("\\");
        // A landing on the bare drive names the root, not the drive's
        // current directory (the #1869 rule, applied to the core
        // before the head goes back on).
        if stack.len() == 1 && stack[0].len() == 2 && stack[0].ends_with(':') {
            joined.push('\\');
        } else if trailing && !joined.is_empty() && !joined.ends_with('\\') {
            joined.push('\\');
        }
        if joined.is_empty() {
            // Everything popped away under a rooted head: the root
            // itself (only reachable for a rooted, drive-less head —
            // the drive and UNC floors keep their root components).
            return head.to_string();
        }
        format!("{head}{joined}")
    }

    fn filetime_to_systemtime(ft: i64) -> Option<SystemTime> {
        let raw = FileTime::from_u64(ft as u64);
        let mut st = SystemTime::default();
        unsafe {
            if FileTimeToSystemTime(&raw, &mut st) == 0 {
                return None;
            }
        }
        Some(st)
    }

    fn systemtime_to_filetime(st: &SystemTime) -> Option<FileTime> {
        let mut ft = FileTime::default();
        unsafe {
            if SystemTimeToFileTime(st, &mut ft) == 0 {
                return None;
            }
        }
        Some(ft)
    }

    /// UTC FILETIME -> local broken-down time plus the UTC offset in
    /// minutes (local = utc - offset... printed offset = utc - local).
    pub fn to_local(ft: i64) -> Option<(SystemTime, i32)> {
        let utc = filetime_to_systemtime(ft)?;
        let mut local = SystemTime::default();
        unsafe {
            if SystemTimeToTzSpecificLocalTime(std::ptr::null_mut(), &utc, &mut local) == 0 {
                return None;
            }
        }
        // offset minutes = local - utc (positive east of Greenwich),
        // rounded to the nearest minute (SYSTEMTIME drops sub-seconds)
        let local_ft = systemtime_to_filetime(&local)?;
        let delta = local_ft.as_u64() as i64 - ft;
        let diff_min = ((delta + 30_000_000) / 600_000_000) as i32;
        Some((local, diff_min))
    }

    /// Naive local broken-down time -> UTC FILETIME (DST aware).
    pub fn from_local(st: &SystemTime) -> Option<FileTime> {
        let mut utc = SystemTime::default();
        unsafe {
            if TzSpecificLocalTimeToSystemTime(std::ptr::null_mut(), st, &mut utc) == 0 {
                return None;
            }
        }
        systemtime_to_filetime(&utc)
    }

    #[allow(dead_code)]
    fn now_filetime() -> FileTime {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        FileTime::from_epoch(now.as_secs() as i64, now.subsec_nanos())
    }

    /// GetFileAttributesW-based probe (no handle open) for existence/type.
    fn raw_attributes(extended: &str) -> Option<DWORD> {
        let w = wide(extended);
        let attrs = unsafe { GetFileAttributesW(w.as_ptr()) };
        if attrs == 0xFFFF_FFFF {
            None
        } else {
            Some(attrs)
        }
    }

    /// Open the path and snapshot its metadata. `lstat` keeps reparse
    /// points unopened (symlink operands report the link itself).
    pub fn file_meta(ctx: &Ctx, operand: &str, lstat: bool) -> Result<FileMeta, u32> {
        file_meta_depth(ctx, operand, lstat, 0)
    }

    /// The stored target of a symbolic link in the spelling the link
    /// records — exactly what GNU prints in `%N` / `File:` (a relative LX
    /// target stays relative). Native NTFS symlinks and junctions go
    /// through std; WSL DrvFs POSIX links carry a tag Win32 has no reader
    /// for, so `std::fs::read_link` fails on them and the raw reparse
    /// buffer is decoded here (#1654).
    pub fn read_symlink_target(api_path: &str) -> Option<String> {
        if let Ok(target) = std::fs::read_link(api_path) {
            return Some(target.to_string_lossy().into_owned());
        }
        read_lx_symlink_target(api_path)
    }

    /// IO_REPARSE_TAG_LX_SYMLINK payload: `u32 version` followed by the
    /// link's POSIX target bytes (no NUL). WSL writes these for every
    /// `ln -s` on a DrvFs mount; Windows itself cannot traverse them.
    pub fn read_lx_symlink_target(api_path: &str) -> Option<String> {
        let w = wide(api_path);
        let handle = unsafe {
            CreateFileW(
                w.as_ptr(),
                0, // no data access: the reparse point is all we read
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return None;
        }
        let mut buf = vec![0u8; 16 * 1024];
        let mut returned: DWORD = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_GET_REPARSE_POINT,
                std::ptr::null_mut(),
                0,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as DWORD,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return None;
        }
        let len = (returned as usize).min(buf.len());
        // REPARSE_DATA_BUFFER: ReparseTag u32, ReparseDataLength u16,
        // Reserved u16, then the tag-specific payload at offset 8.
        if len < 12 {
            return None;
        }
        let tag = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        if tag != IO_REPARSE_TAG_LX_SYMLINK {
            return None;
        }
        let data_len = u16::from_le_bytes([buf[4], buf[5]]) as usize;
        if data_len < 4 || 8 + data_len > len {
            return None;
        }
        let raw = &buf[12..8 + data_len];
        let target = String::from_utf8_lossy(raw);
        let target = target.trim_end_matches('\0');
        if target.is_empty() {
            None
        } else {
            Some(target.to_string())
        }
    }

    /// Resolve a link's stored target against the link's own directory the
    /// way the object manager would: POSIX-drive spellings ("/mnt/d/x",
    /// "/d/x") and the shell tree fold through the shared operand layer,
    /// everything else is relative to the link (#1652).
    pub fn resolve_symlink_target(ctx: &Ctx, link_api_path: &str, target: &str) -> String {
        let folded = winux_core::path::normalize_operand(ctx.env, &ctx.cwd, target);
        if Path::new(&folded).is_absolute() {
            return folded;
        }
        match Path::new(link_api_path).parent() {
            Some(dir) => dir.join(&folded).to_string_lossy().into_owned(),
            None => folded,
        }
    }

    fn file_meta_depth(ctx: &Ctx, operand: &str, lstat: bool, depth: u32) -> Result<FileMeta, u32> {
        // DOS device operands take the synthesized device record before the
        // ordinary handle snapshot (see dos_device_meta): the C++ 1.x stat
        // applet took the same attribute-record path (#276).
        if let Some(dev) = winux_core::path::resolve_pseudo_device(operand) {
            return dos_device_meta(dev);
        }
        // niubash#993 §5: /dev/{zero,random,urandom,full} have no Win32
        // object at all — report the character-device record the C++
        // operand boundary hands `test -c`, `stat` and `ls`.
        if winux_core::path::synthesized_device(operand).is_some() {
            return Ok(FileMeta {
                links: 1,
                character_device: true,
                ..FileMeta::default()
            });
        }
        let extended = api_path(ctx, operand);
        let mut meta = FileMeta::default();
        // symlink check first: affects both open flags and reporting
        let attrs = raw_attributes(&extended);
        let is_reparse = attrs.map(|a| a & FILE_ATTRIBUTE_REPARSE_POINT != 0);
        let handle = unsafe {
            let mut flags = FILE_FLAG_BACKUP_SEMANTICS;
            if lstat && is_reparse == Some(true) {
                flags |= FILE_FLAG_OPEN_REPARSE_POINT;
            }
            let w = wide(&extended);
            CreateFileW(
                w.as_ptr(),
                GENERIC_READ | FILE_READ_ATTRIBUTES,
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                flags,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            // Dangling symlink with lstat: FindFirstFileW gives the link's
            // own metadata (the C++ lstat path does the same).
            if lstat {
                return find_first_meta(ctx, &extended);
            }
            // [GNU] -L on a link the object manager cannot traverse: WSL
            // DrvFs LX symlinks store a POSIX target that Win32 leaves
            // unresolved, so CreateFileW on the link fails with
            // ERROR_CANT_ACCESS_FILE although the target exists (#1652).
            // GNU's dereference reads the stored target and stats it; do
            // the same in user space, bounded like MAXSYMLINKS.
            if depth < MAX_SYMLINK_FOLLOW {
                if let Some(target) = read_symlink_target(&extended) {
                    let next = resolve_symlink_target(ctx, &extended, &target);
                    return file_meta_depth(ctx, &next, lstat, depth + 1);
                }
            }
            return Err(kernel32_last_error());
        }
        unsafe {
            let mut info = ByHandleFileInformation::default();
            if GetFileInformationByHandle(handle, &mut info) == 0 {
                let e = kernel32_last_error();
                CloseHandle(handle);
                return Err(e);
            }
            let mut basic = FileBasicInfo::default();
            let got_basic = GetFileInformationByHandleEx(
                handle,
                FILE_BASIC_INFO_CLASS,
                &mut basic as *mut _ as *mut c_void,
                std::mem::size_of::<FileBasicInfo>() as DWORD,
            ) != 0;
            meta.is_symlink = info.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            meta.is_dir = info.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
            meta.read_only = info.attributes & FILE_ATTRIBUTE_READONLY != 0;
            meta.character_device = info.attributes & FILE_ATTRIBUTE_DEVICE != 0;
            meta.size = (info.size_high as u64) << 32 | info.size_low as u64;
            meta.links = info.links as u64;
            meta.volume_serial = info.volume_serial;
            meta.index = (info.index_high as u64) << 32 | info.index_low as u64;
            meta.btime = info.creation_time;
            meta.atime = info.last_access_time;
            meta.mtime = info.last_write_time;
            if got_basic {
                meta.ctime = FileTime::from_u64(basic.change_time as u64);
                if basic.creation_time != 0 {
                    meta.btime = FileTime::from_u64(basic.creation_time as u64);
                }
                if basic.last_access_time != 0 {
                    meta.atime = FileTime::from_u64(basic.last_access_time as u64);
                }
                if basic.last_write_time != 0 {
                    meta.mtime = FileTime::from_u64(basic.last_write_time as u64);
                }
            }
            if lstat && meta.is_symlink {
                // GNU lstat: a symlink's st_size is the target-path byte
                // length (platform contract #1310, src/commands/find.cpp
                // find_size_bytes: "target-path length on this platform");
                // a reparse-point-opened handle reports 0/allocated bytes,
                // so the size comes from the stored target like the
                // find_first_meta fallback path below (#1611 — the CreateFileW
                // main path; the fallback already had the fixup). The
                // reader also decodes WSL DrvFs LX links, whose tag
                // std::fs::read_link rejects (#1654).
                if let Some(t) = read_symlink_target(&extended) {
                    meta.size = t.len() as u64;
                }
            }
            CloseHandle(handle);
        }
        Ok(meta)
    }

    fn find_first_meta(ctx: &Ctx, extended: &str) -> Result<FileMeta, u32> {
        // FindFirstFileW on the \\?\ path's parent + name
        let full = api_path(ctx, &strip_extended(extended));
        let w = wide(&full);
        let mut meta = FileMeta::default();
        #[repr(C)]
        struct FindData {
            attrs: DWORD,
            ctime: FileTime,
            atime: FileTime,
            mtime: FileTime,
            size_high: DWORD,
            size_low: DWORD,
            _reserved0: DWORD,
            _reserved1: DWORD,
            _reserved2: DWORD,
            _reserved3: DWORD,
            _reserved4: DWORD,
            _reserved5: DWORD,
            name: [u16; 260],
            alt: [u16; 14],
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn FindFirstFileW(name: *const u16, data: *mut FindData) -> Handle;
            fn FindClose(h: Handle) -> i32;
        }
        let mut data = FindData {
            attrs: 0,
            ctime: FileTime::default(),
            atime: FileTime::default(),
            mtime: FileTime::default(),
            size_high: 0,
            size_low: 0,
            _reserved0: 0,
            _reserved1: 0,
            _reserved2: 0,
            _reserved3: 0,
            _reserved4: 0,
            _reserved5: 0,
            name: [0; 260],
            alt: [0; 14],
        };
        let h = unsafe { FindFirstFileW(w.as_ptr(), &mut data) };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Err(kernel32_last_error());
        }
        unsafe {
            FindClose(h);
            meta.is_symlink = data.attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            meta.is_dir = data.attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
            meta.read_only = data.attrs & FILE_ATTRIBUTE_READONLY != 0;
            meta.character_device = data.attrs & FILE_ATTRIBUTE_DEVICE != 0;
            meta.size = (data.size_high as u64) << 32 | data.size_low as u64;
            meta.links = 1;
            meta.btime = data.ctime;
            meta.atime = data.atime;
            meta.mtime = data.mtime;
            meta.ctime = data.mtime;
        }
        // lstat of a symlink reports the target name length as the size
        if meta.is_symlink {
            if let Some(target) = read_symlink_target(&full) {
                meta.size = target.len() as u64;
            }
        }
        Ok(meta)
    }

    fn strip_extended(p: &str) -> String {
        if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = p.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            p.to_string()
        }
    }

    /// `fstat(0)` for the `-` operand (#1653): GNU's type name comes from
    /// the open descriptor's kind — a pipe is a FIFO, a console a
    /// character special file, a redirected file the file itself. A
    /// closed/invalid stdin is EBADF ("Bad file descriptor").
    pub fn stdin_meta() -> Result<StdinMeta, u32> {
        // [GNU] '-' is fstat(fd 0): a closed descriptor is EBADF. The CRT
        // sentinel is the same one the 1.x file_io::stdin_is_bad used
        // (_lseek(0) == -1 && errno == EBADF).
        extern "C" {
            fn _get_osfhandle(fd: i32) -> isize;
        }
        let raw = unsafe { _get_osfhandle(0) };
        if raw == -1 {
            return Err(ERROR_INVALID_HANDLE);
        }
        // The red line forbids GetStdHandle in the library: the CRT's
        // descriptor-to-handle mapping is the one explicit fact we use.
        let handle = raw as Handle;
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(ERROR_INVALID_HANDLE);
        }
        let kind = unsafe { GetFileType(handle) };
        let mut meta = FileMeta::default();
        // GNU's lstat of a pipe/console reports one link; Windows has no
        // per-descriptor inode or volume, so those stay 0 (platform form).
        meta.links = 1;
        let now = now_filetime();
        meta.atime = now;
        meta.mtime = now;
        meta.ctime = now;
        meta.btime = now;
        match kind {
            FILE_TYPE_PIPE => Ok(StdinMeta { meta, fifo: true }),
            FILE_TYPE_CHAR => {
                meta.character_device = true;
                Ok(StdinMeta { meta, fifo: false })
            }
            FILE_TYPE_DISK => {
                let mut info = ByHandleFileInformation::default();
                if unsafe { GetFileInformationByHandle(handle, &mut info) } != 0 {
                    meta.is_symlink = info.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
                    meta.is_dir = info.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
                    meta.read_only = info.attributes & FILE_ATTRIBUTE_READONLY != 0;
                    meta.character_device = info.attributes & FILE_ATTRIBUTE_DEVICE != 0;
                    meta.size = (info.size_high as u64) << 32 | info.size_low as u64;
                    meta.links = info.links as u64;
                    meta.volume_serial = info.volume_serial;
                    meta.index = (info.index_high as u64) << 32 | info.index_low as u64;
                    meta.btime = info.creation_time;
                    meta.atime = info.last_access_time;
                    meta.mtime = info.last_write_time;
                    meta.ctime = info.last_write_time;
                }
                Ok(StdinMeta { meta, fifo: false })
            }
            _ => {
                let err = kernel32_last_error();
                Err(if err == 0 { ERROR_INVALID_HANDLE } else { err })
            }
        }
    }

    pub fn kernel32_last_error() -> u32 {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLastError() -> DWORD;
        }
        unsafe { GetLastError() }
    }

    /// SetFileTime on the path; None fields keep their current value.
    /// `no_dereference` opens reparse points directly (touch -h).
    pub fn set_file_times(
        ctx: &Ctx,
        operand: &str,
        ctime: Option<FileTime>,
        atime: Option<FileTime>,
        mtime: Option<FileTime>,
        is_dir_hint: bool,
        no_dereference: bool,
    ) -> Result<(), u32> {
        let extended = api_path(ctx, operand);
        let mut flags = FILE_FLAG_BACKUP_SEMANTICS;
        if no_dereference {
            flags |= FILE_FLAG_OPEN_REPARSE_POINT;
        }
        let w = wide(&extended);
        let handle = unsafe {
            CreateFileW(
                w.as_ptr(),
                0x0100, // FILE_WRITE_ATTRIBUTES
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                flags,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            // directory operands may need the backup-semantics open only
            if is_dir_hint && no_dereference {
                return set_file_times(ctx, operand, ctime, atime, mtime, is_dir_hint, false);
            }
            return Err(kernel32_last_error());
        }
        let c = ctime.unwrap_or_else(zero_ft);
        let a = atime.unwrap_or_else(zero_ft);
        let m = mtime.unwrap_or_else(zero_ft);
        let rc = unsafe { SetFileTime(handle, &c, &a, &m) };
        let err = if rc == 0 {
            Some(kernel32_last_error())
        } else {
            None
        };
        unsafe { CloseHandle(handle) };
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn zero_ft() -> FileTime {
        FileTime { low: 0, high: 0 }
    }

    /// Remove a file through DeleteFileW directly (1.x remove semantics):
    /// the NT delete fails on a read-only file with ERROR_ACCESS_DENIED,
    /// which is the GNU-on-Windows/MSYS "failed to remove 'X': Permission
    /// denied" shape the ln -f corpus pins. std::fs::remove_file is NOT
    /// usable here — it silently clears the read-only attribute first.
    pub fn delete_file(ctx: &Ctx, operand: &str) -> Result<(), u32> {
        let w = wide(&api_path(ctx, operand));
        let rc = unsafe { DeleteFileW(w.as_ptr()) };
        if rc == 0 {
            Err(kernel32_last_error())
        } else {
            Ok(())
        }
    }

    // ------------------------------------------------------------------
    // The #1038 fifo-marker bridge (rust2 port of 1.x file_io.cppm
    // open_fifo_read_handle/open_fifo_write_handle and native_path.cppm
    // is_winux_fifo_w / winux_fifo_pipe_name_w). An on-disk `!<fifo>`
    // marker (FILE_ATTRIBUTE_SYSTEM regular file, mkfifo's product) is
    // bridged to a \\.\pipe\winuxcmd-fifo-<hash> endpoint with POSIX
    // open() semantics: a reader creates the server end and blocks in
    // ConnectNamedPipe until a writer arrives; a writer polls CreateFileW
    // until a reader has created the endpoint. The 16-hex hash key is
    // FNV-1a over the UTF-16LE bytes of the lowercased, backslash-folded
    // canonical path — byte-identical to the C++ derivation so the two
    // sides rendezvous on the same endpoint. rust2 commands that touch
    // operand files (tee writes, paste reads, stat classifies) MUST go
    // through these helpers for markers; a plain std::fs open would clobber
    // the marker / read its 7 bytes (the wave3a CI regression family).
    // ------------------------------------------------------------------

    const FIFO_MARKER: &[u8; 7] = b"!<fifo>";

    /// \\.\pipe endpoint name for a fifo marker (native_path.cppm
    /// winux_fifo_pipe_name_w port). The C++ side derives the name from its
    /// canonicalized path; callers here pass the api_path() spelling, so
    /// the \\?\ and \\?\UNC\ prefixes are stripped first to recover the
    /// same plain path shape, then the identical fold (lowercase,
    /// '/'->'\\') and FNV-1a hash run.
    fn winux_fifo_pipe_name(extended: &str) -> String {
        let plain = if let Some(rest) = extended.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = extended.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            extended.to_string()
        };
        let mut canon: Vec<u16> = plain
            .chars()
            .map(|ch| {
                let ch = if ch == '/' { '\\' } else { ch };
                let ch = if ch.is_ascii_uppercase() {
                    ch.to_ascii_lowercase()
                } else {
                    ch
                };
                ch as u16
            })
            .collect();
        let mut hash: u64 = 14_695_981_039_346_656_037; // FNV-1a 64-bit offset
        for ch in canon.drain(..) {
            for byte in [ch & 0xFF, ch >> 8] {
                hash = (hash ^ u64::from(byte)).wrapping_mul(1_099_511_628_211);
            }
        }
        format!(r"\\.\pipe\winuxcmd-fifo-{hash:016x}")
    }

    /// Does `extended` name a fifo marker? (native_path.cppm
    /// is_winux_fifo_w port: SYSTEM attribute, non-directory, content is
    /// exactly the 7-byte marker.)
    pub fn is_winux_fifo(extended: &str) -> bool {
        // strip trailing separators like the C++ probe (1.x
        // strip_trailing_separators); api_path output rarely carries one.
        let path = extended.trim_end_matches(['\\', '/']);
        if path.is_empty() {
            return false;
        }
        let attrs = match raw_attributes(path) {
            Some(a) => a,
            None => return false,
        };
        if attrs & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_SYSTEM) != FILE_ATTRIBUTE_SYSTEM {
            return false;
        }
        let w = wide(path);
        let handle = unsafe {
            CreateFileW(
                w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return false;
        }
        let mut buffer = [0u8; FIFO_MARKER.len()];
        let mut read: DWORD = 0;
        let ok = unsafe {
            ReadFile(
                handle,
                buffer.as_mut_ptr().cast(),
                buffer.len() as DWORD,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };
        ok != 0 && read == buffer.len() as DWORD && buffer.as_slice() == FIFO_MARKER
    }

    /// Reader side of the bridge (file_io.cppm open_fifo_read_handle port):
    /// create the endpoint server and block in ConnectNamedPipe until a
    /// writer connects. Returns a std::fs::File owning the pipe handle so
    /// reads stream and the handle closes on drop.
    pub fn open_fifo_read(extended: &str) -> std::io::Result<std::fs::File> {
        use std::os::windows::io::FromRawHandle;
        let name = winux_fifo_pipe_name(extended);
        let w = wide(&name);
        let pipe = unsafe {
            CreateNamedPipeW(
                w.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                std::ptr::null_mut(),
            )
        };
        if pipe == INVALID_HANDLE_VALUE || pipe.is_null() {
            return Err(std::io::Error::from_raw_os_error(
                kernel32_last_error() as i32
            ));
        }
        let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) };
        if connected == 0 && kernel32_last_error() != ERROR_PIPE_CONNECTED {
            unsafe { CloseHandle(pipe) };
            return Err(std::io::Error::from_raw_os_error(
                kernel32_last_error() as i32
            ));
        }
        Ok(unsafe { std::fs::File::from_raw_handle(pipe as _) })
    }

    /// Writer side of the bridge (file_io.cppm open_fifo_write_handle
    /// port): poll CreateFileW until the reader's endpoint appears —
    /// ERROR_PIPE_BUSY waits via WaitNamedPipeW, ERROR_FILE_NOT_FOUND
    /// sleeps 1ms and retries, exactly like the C++ loop. GNU O_WRONLY on
    /// a fifo blocks until a reader opens; the marker file itself is never
    /// opened for writing, so its content stays intact.
    pub fn open_fifo_write(extended: &str) -> std::io::Result<std::fs::File> {
        use std::os::windows::io::FromRawHandle;
        let name = winux_fifo_pipe_name(extended);
        let w = wide(&name);
        loop {
            let pipe = unsafe {
                CreateFileW(
                    w.as_ptr(),
                    0x4000_0000, // GENERIC_WRITE
                    0,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                )
            };
            if pipe != INVALID_HANDLE_VALUE && !pipe.is_null() {
                return Ok(unsafe { std::fs::File::from_raw_handle(pipe as _) });
            }
            match kernel32_last_error() {
                ERROR_PIPE_BUSY => {
                    unsafe { WaitNamedPipeW(w.as_ptr(), NMPWAIT_WAIT_FOREVER) };
                }
                ERROR_FILE_NOT_FOUND => unsafe { Sleep(1) },
                err => {
                    return Err(std::io::Error::from_raw_os_error(err as i32));
                }
            }
        }
    }

    /// Create the file if missing and set both times (GNU touch default).
    pub fn create_file(ctx: &Ctx, operand: &str) -> Result<(), u32> {
        let extended = api_path(ctx, operand);
        let w = wide(&extended);
        const CREATE_ALWAYS: DWORD = 2;
        const GENERIC_WRITE: DWORD = 0x4000_0000;
        let handle = unsafe {
            CreateFileW(
                w.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                CREATE_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(kernel32_last_error());
        }
        unsafe { CloseHandle(handle) };
        Ok(())
    }

    pub fn hard_link(ctx: &Ctx, existing: &str, link: &str) -> Result<(), u32> {
        let e = wide(&api_path(ctx, existing));
        let l = wide(&api_path(ctx, link));
        let rc = unsafe { CreateHardLinkW(l.as_ptr(), e.as_ptr(), std::ptr::null_mut()) };
        if rc == 0 {
            Err(kernel32_last_error())
        } else {
            Ok(())
        }
    }

    /// Serialize a mount-point `REPARSE_DATA_BUFFER` for a Windows directory
    /// junction (`IO_REPARSE_TAG_MOUNT_POINT`).
    pub fn mount_point_reparse_buffer(substitute: &[u16], print: &[u16]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(16 + (substitute.len() + print.len() + 2) * 2);
        let data_len = (8 + (substitute.len() + print.len() + 2) * 2) as u16;
        bytes.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes()); // reserved
        bytes.extend_from_slice(&0_u16.to_le_bytes()); // substitute offset
        bytes.extend_from_slice(&((substitute.len() * 2) as u16).to_le_bytes());
        bytes.extend_from_slice(&((substitute.len() + 1) as u16 * 2).to_le_bytes());
        bytes.extend_from_slice(&((print.len() * 2) as u16).to_le_bytes());
        for ch in substitute {
            bytes.extend_from_slice(&ch.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        for ch in print {
            bytes.extend_from_slice(&ch.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes
    }

    /// Create a Windows directory junction (`IO_REPARSE_TAG_MOUNT_POINT`)
    /// at `link` pointing to `target_abs` (must be an absolute local path,
    /// without UNC). Requires no elevation or Developer Mode.
    pub fn create_junction(ctx: &Ctx, target_abs: &str, link: &str) -> Result<(), u32> {
        let link_api = api_path(ctx, link);
        std::fs::create_dir(&link_api).map_err(|e| e.raw_os_error().unwrap_or(5) as u32)?;

        let slash_norm = target_abs.replace('/', "\\");
        let plain_target = slash_norm
            .strip_prefix("\\\\?\\")
            .unwrap_or(&slash_norm)
            .to_string();
        let substitute = format!("\\??\\{plain_target}");
        let substitute_wide: Vec<u16> = substitute.encode_utf16().collect();
        let print_wide: Vec<u16> = plain_target.encode_utf16().collect();
        let buffer = mount_point_reparse_buffer(&substitute_wide, &print_wide);

        let link_w = wide(&link_api);
        let handle = unsafe {
            CreateFileW(
                link_w.as_ptr(),
                0x4000_0000, // GENERIC_WRITE
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            let err = kernel32_last_error();
            let _ = std::fs::remove_dir(&link_api);
            return Err(err);
        }
        let mut returned: DWORD = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_SET_REPARSE_POINT,
                buffer.as_ptr() as *mut c_void,
                buffer.len() as DWORD,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        let err = if ok == 0 { kernel32_last_error() } else { 0 };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            let _ = std::fs::remove_dir(&link_api);
            return Err(err);
        }
        Ok(())
    }

    pub fn create_symlink(ctx: &Ctx, target: &str, link: &str, dir: bool) -> Result<(), u32> {
        // GNU symlink(2) stores the target string verbatim and readlink
        // prints it back unchanged; the 1.x pipeline fed CreateSymbolicLinkW
        // the raw text with only '/' folded to '\' (src/utils/win32.cppm
        // win32_normalize_symlink_target: "store the user-visible link text
        // unchanged, but normalize what goes into the reparse point").
        // The operand-boundary folds (normalize_operand) stay applied to the
        // TARGET because a POSIX-absolute spelling cannot resolve natively
        // from a reparse point: "/c/x" must land on drive C (the drive
        // dialect fold, ctest ln_symlink_drive_dialect_lands_on_operand_drive).
        // normalize_operand is identity for relative and already-native
        // spellings, so those keep the verbatim text — api_path would have
        // absolutized a relative target against ctx.cwd, baking an absolute
        // path into the reparse point (#1609). The LINK operand keeps
        // api_path.
        let t = wide(
            &winux_core::path::normalize_operand(ctx.env, &ctx.cwd, target).replace('/', "\\"),
        );
        let l = wide(&api_path(ctx, link));
        let mut flags = if dir {
            SYMBOLIC_LINK_FLAG_DIRECTORY
        } else {
            SYMBOLIC_LINK_FLAG_FILE
        };
        let mut rc = unsafe { CreateSymbolicLinkW(l.as_ptr(), t.as_ptr(), flags) };
        if rc == 0 {
            // retry with the unprivileged-create bit when the first call
            // is rejected (older systems: ERROR_INVALID_PARAMETER)
            flags |= SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE;
            rc = unsafe { CreateSymbolicLinkW(l.as_ptr(), t.as_ptr(), flags) };
            if rc == 0 {
                flags = if dir {
                    SYMBOLIC_LINK_FLAG_DIRECTORY
                } else {
                    SYMBOLIC_LINK_FLAG_FILE
                };
                rc = unsafe { CreateSymbolicLinkW(l.as_ptr(), t.as_ptr(), flags) };
            }
        }
        if rc == 0 {
            Err(kernel32_last_error())
        } else {
            Ok(())
        }
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct SidAuthority {
        value: [u8; 6],
    }

    /// Owner/group account of a path: (name, numeric id) per side, using
    /// the 1.x id formula (src/utils/win32.cppm win32_account_id_from_sid).
    pub fn file_accounts(ctx: &Ctx, operand: &str) -> ((String, String), (String, String)) {
        let extended = api_path(ctx, operand);
        let w = wide(&extended);
        let mut owner: *mut c_void = std::ptr::null_mut();
        let mut group: *mut c_void = std::ptr::null_mut();
        let mut sd: *mut c_void = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                w.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION,
                &mut owner,
                &mut group,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        let fallback = (
            ("0".to_string(), String::new()),
            ("0".to_string(), String::new()),
        );
        if status != 0 {
            return fallback;
        }
        let o = if owner.is_null() {
            ("0".to_string(), String::new())
        } else {
            account_from_sid(owner)
        };
        let g = if group.is_null() {
            ("0".to_string(), String::new())
        } else {
            account_from_sid(group)
        };
        if !sd.is_null() {
            unsafe { LocalFree(sd) };
        }
        (o, g)
    }

    fn account_from_sid(sid: *mut c_void) -> (String, String) {
        let id = sid_to_id(sid).unwrap_or_else(|| "0".to_string());
        let name = lookup_sid_name(sid);
        (id, name)
    }

    // ==================================================================
    // Creation-mode persistence over the DACL (#2143, FS-D1).
    //
    // The read-only attribute can only carry the owner-write bit, so a
    // umask-restricted creation mode (0666 & ~umask -> 600/640, 0777 &
    // ~umask -> 700) is invisible to stat/ls unless the full 9-bit shape
    // is persisted elsewhere. The creation layer lands the mode on the
    // object's DACL (the "Windows ACL mapping" the issue names): allow
    // ACEs for the POSIX classes — owner SID, group SID, Everyone for
    // others — with SYSTEM and Administrators kept at full control for
    // service access, applied PROTECTED (a POSIX mode does not inherit).
    //
    // The readback is a MARKER, not a shape match: the writer appends an
    // allow ACE for the NULL SID (S-1-0-0) whose access mask IS the 9-bit
    // mode. No token ever matches the NULL SID, so the ACE is inert to
    // every access check while it survives untouched no matter what else
    // the platform puts in the DACL (Server 2025 directories, for
    // instance, carry ACEs beyond the ones the writer supplies). A DACL
    // without the marker — every file created by other tools — keeps the
    // synthesized attribute model, so pre-existing files report exactly
    // as before; only WinuxCmd's own restrictive creations answer from
    // the marker.
    // ==================================================================

    /// One POSIX rwx class (u/g/o, bits 4/2/1) -> the NT access mask one
    /// allow ACE grants. w carries DELETE (the file itself) and
    /// FILE_DELETE_CHILD (directory entries), the rights POSIX folds into
    /// the write bit (Cygwin sec/acl.cc FILE_DENY_WRITE includes
    /// FILE_DELETE_CHILD).
    fn posix_class_mask(rwx: u32) -> DWORD {
        let mut m = 0;
        if rwx & 4 != 0 {
            m |= FILE_GENERIC_READ;
        }
        if rwx & 2 != 0 {
            m |= FILE_GENERIC_WRITE | DELETE | FILE_DELETE_CHILD;
        }
        if rwx & 1 != 0 {
            m |= FILE_GENERIC_EXECUTE;
        }
        m
    }

    fn alloc_wellknown_sid(authority: &[u8; 6], subs: &[DWORD]) -> Result<*mut c_void, DWORD> {
        let mut sid: *mut c_void = std::ptr::null_mut();
        let auth = SidIdentifierAuthority { value: *authority };
        let ok = unsafe {
            AllocateAndInitializeSid(
                &auth,
                subs.len() as u8,
                *subs.get(0).unwrap_or(&0),
                *subs.get(1).unwrap_or(&0),
                *subs.get(2).unwrap_or(&0),
                *subs.get(3).unwrap_or(&0),
                *subs.get(4).unwrap_or(&0),
                *subs.get(5).unwrap_or(&0),
                *subs.get(6).unwrap_or(&0),
                *subs.get(7).unwrap_or(&0),
                &mut sid,
            )
        };
        if ok == 0 || sid.is_null() {
            Err(kernel32_last_error())
        } else {
            Ok(sid)
        }
    }

    struct WellknownSids {
        null_sid: *mut c_void,
        everyone: *mut c_void,
        system: *mut c_void,
        admins: *mut c_void,
    }

    impl WellknownSids {
        fn alloc() -> Result<Self, DWORD> {
            Ok(WellknownSids {
                // S-1-0-0 ("Nobody"): the marker SID — no token ever
                // carries it, so an allow ACE for it is inert to every
                // access check while its mask stores our mode.
                null_sid: alloc_wellknown_sid(&SECURITY_NULL_SID_AUTHORITY, &[SECURITY_NULL_RID])?,
                everyone: alloc_wellknown_sid(
                    &SECURITY_WORLD_SID_AUTHORITY,
                    &[SECURITY_WORLD_RID],
                )?,
                system: alloc_wellknown_sid(&SECURITY_NT_AUTHORITY, &[SECURITY_LOCAL_SYSTEM_RID])?,
                admins: alloc_wellknown_sid(
                    &SECURITY_NT_AUTHORITY,
                    &[SECURITY_BUILTIN_DOMAIN_RID, DOMAIN_ALIAS_RID_ADMINS],
                )?,
            })
        }
    }

    impl Drop for WellknownSids {
        fn drop(&mut self) {
            unsafe {
                if !self.null_sid.is_null() {
                    FreeSid(self.null_sid);
                }
                if !self.everyone.is_null() {
                    FreeSid(self.everyone);
                }
                if !self.system.is_null() {
                    FreeSid(self.system);
                }
                if !self.admins.is_null() {
                    FreeSid(self.admins);
                }
            }
        }
    }

    /// Read the 9-bit creation mode back from the marker ACE: an allow
    /// ACE for the NULL SID whose mask IS the mode. Everything else in
    /// the DACL is ignored — platform-added extra ACEs (directories on
    /// Server 2025 gain ACEs beyond the ones the writer supplies) and
    /// foreign ACEs cannot break the round-trip.
    fn mode_from_marker(dacl: *mut Acl) -> Option<u32> {
        let well = WellknownSids::alloc().ok()?;
        let mut mode: Option<u32> = None;
        let count = unsafe { (*dacl).ace_count } as u32;
        for i in 0..count {
            let mut raw: *mut c_void = std::ptr::null_mut();
            if unsafe { GetAce(dacl, i, &mut raw) } == 0 || raw.is_null() {
                return None;
            }
            let header = unsafe { &*(raw as *const AceHeader) };
            let ace = unsafe { &*(raw as *const AccessAce) };
            let sid = (&ace.sid_start as *const DWORD) as *mut c_void;
            if unsafe { EqualSid(sid, well.null_sid) } != 0 {
                if header.ace_type != ACCESS_ALLOWED_ACE_TYPE {
                    return None; // deny marker: not ours
                }
                if mode.is_some() {
                    return None; // duplicated marker: not ours
                }
                mode = Some(ace.mask & 0o7777);
            }
        }
        mode
    }

    // Some filesystems preserve named streams but discard the null-SID
    // ACE. Keep the mode on the file, so renames and unlink/recreate work
    // across separate invocations. This is metadata, never authorization.
    fn mode_stream(path: &Path) -> Option<std::ffi::OsString> {
        use std::os::windows::ffi::OsStrExt;
        if path.file_name()?.encode_wide().any(|c| c == b':' as u16)
            || !std::fs::symlink_metadata(path).ok()?.is_file()
        {
            return None;
        }
        let mut name = path.as_os_str().to_owned();
        name.push(":WinuxCmd.install.mode");
        Some(name)
    }

    pub fn write_install_mode(path: &Path, mode: u32) -> std::io::Result<()> {
        let name = mode_stream(path).ok_or(std::io::ErrorKind::InvalidInput)?;
        std::fs::write(name, mode.to_le_bytes())
    }

    pub fn read_install_mode(path: &Path) -> Option<u32> {
        use std::io::Read;
        let mut file = std::fs::File::open(mode_stream(path)?).ok()?;
        if file.metadata().ok()?.len() != 4 {
            return None;
        }
        let mut data = [0; 4];
        file.read_exact(&mut data).ok()?;
        let mode = u32::from_le_bytes(data);
        let readonly = std::fs::metadata(path).ok()?.permissions().readonly();
        (mode <= 0o7777 && readonly == (mode & 0o200 == 0)).then_some(mode)
    }

    /// Read back the creation mode from the marker ACE.
    /// Path-level variant (the caller has already resolved the spelling).
    pub fn acl_mode_path(path: &Path) -> Option<u32> {
        let w = wide(&path.to_string_lossy());
        let mut dacl: *mut Acl = std::ptr::null_mut();
        let mut sd: *mut c_void = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                w.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut dacl as *mut *mut Acl as *mut *mut c_void,
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        if status != 0 {
            if !sd.is_null() {
                unsafe { LocalFree(sd) };
            }
            return None;
        }
        let mode = if dacl.is_null() {
            None
        } else {
            mode_from_marker(dacl)
        };
        if !sd.is_null() {
            unsafe { LocalFree(sd) };
        }
        mode
    }

    /// Land a 9-bit creation mode on the object's DACL (PROTECTED, no
    /// inheritance merge — a POSIX mode is explicit). The ACEs follow the
    /// mode: owner / group / Everyone carry their rwx class, SYSTEM and
    /// Administrators stay full for service access. Directory ACEs also
    /// inherit (OI|CI) so children created by other tools inside keep the
    /// owner-usable shape.
    pub fn apply_acl_mode_path(path: &Path, mode: u32, is_dir: bool) -> Result<(), u32> {
        let mut w = wide(&path.to_string_lossy());
        let mut owner: *mut c_void = std::ptr::null_mut();
        let mut group: *mut c_void = std::ptr::null_mut();
        let mut sd: *mut c_void = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                w.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION,
                &mut owner,
                &mut group,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        if status != 0 {
            if !sd.is_null() {
                unsafe { LocalFree(sd) };
            }
            return Err(status);
        }
        // NOTE: owner/group point INTO the security descriptor — the SD
        // must stay allocated until the ACEs are built (AddAccessAllowed-
        // AceEx copies the SID bytes), so it is freed at the end.
        let well = WellknownSids::alloc();
        let well = match well {
            Ok(w) => w,
            Err(e) => {
                if !sd.is_null() {
                    unsafe { LocalFree(sd) };
                }
                return Err(e);
            }
        };
        let owner_bits = (mode >> 6) & 7;
        let group_bits = (mode >> 3) & 7;
        let other_bits = mode & 7;
        let group_is_owner =
            !group.is_null() && !owner.is_null() && unsafe { EqualSid(group, owner) } != 0;

        // POSIX grants the owner the meta-operations regardless of the
        // mode bits: utimensat (touch) and chmod work by ownership alone.
        // FILE_WRITE_ATTRIBUTES and WRITE_DAC ride on the owner ACE so a
        // write-denied mode (0400) still lets the owner retime/chmod the
        // object; the readback never classifies them into rwx.
        const FILE_WRITE_ATTRIBUTES_ACE: DWORD = FILE_WRITE_ATTRIBUTES;
        const WRITE_DAC_ACE: DWORD = 0x0004_0000;
        let owner_mask = posix_class_mask(owner_bits) | FILE_WRITE_ATTRIBUTES_ACE | WRITE_DAC_ACE;

        // ACE budget: header + owner + group + everyone + SYSTEM + admins
        // + the marker ACE (the NULL SID, 12 bytes -> 20-byte ACE).
        let mut bytes = 8usize;
        let mut entries: Vec<(DWORD, *mut c_void)> = Vec::new();
        entries.push((owner_mask, owner));
        if !group_is_owner && group_bits != 0 && !group.is_null() {
            entries.push((posix_class_mask(group_bits), group));
        }
        if other_bits != 0 {
            entries.push((posix_class_mask(other_bits), well.everyone));
        }
        entries.push((GENERIC_ALL, well.system));
        entries.push((GENERIC_ALL, well.admins));
        for (_, sid) in &entries {
            if sid.is_null() {
                if !sd.is_null() {
                    unsafe { LocalFree(sd) };
                }
                return Err(1);
            }
            bytes += 8 + unsafe { GetLengthSid(*sid) } as usize;
        }
        bytes += 8 + unsafe { GetLengthSid(well.null_sid) } as usize;
        let mut buf: Vec<u32> = vec![0; (bytes + 3) / 4];
        let acl = buf.as_mut_ptr() as *mut c_void;
        if unsafe { InitializeAcl(acl, bytes as DWORD, ACL_REVISION) } == 0 {
            if !sd.is_null() {
                unsafe { LocalFree(sd) };
            }
            return Err(kernel32_last_error());
        }
        let flags = if is_dir {
            OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE
        } else {
            0
        };
        for (mask, sid) in &entries {
            if unsafe { AddAccessAllowedAceEx(acl, ACL_REVISION, flags, *mask, *sid) } == 0 {
                if !sd.is_null() {
                    unsafe { LocalFree(sd) };
                }
                return Err(kernel32_last_error());
            }
        }
        // The mode marker: allow ACE for the NULL SID (S-1-0-0) whose
        // mask IS the 9-bit mode. No token matches the NULL SID, so the
        // ACE is inert to every access check while it makes the mode
        // round-trip immune to platform-added ACEs. Flags stay 0 even on
        // directories: the marker describes THIS object and must not
        // inherit into children.
        if unsafe { AddAccessAllowedAceEx(acl, ACL_REVISION, 0, mode & 0o7777, well.null_sid) } == 0
        {
            if !sd.is_null() {
                unsafe { LocalFree(sd) };
            }
            return Err(kernel32_last_error());
        }
        let status = unsafe {
            SetNamedSecurityInfoW(
                w.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                acl,
                std::ptr::null_mut(),
            )
        };
        if !sd.is_null() {
            unsafe { LocalFree(sd) };
        }
        if status != 0 {
            return Err(status);
        }
        Ok(())
    }

    /// Owner/group accounts AND the recognized creation-mode ACL in one
    /// security-descriptor read (ls -l and stat fetch all three per
    /// entry; folding keeps the long-format cost at one open per entry).
    pub fn file_accounts_mode(
        ctx: &Ctx,
        operand: &str,
    ) -> ((String, String), (String, String), Option<u32>) {
        let extended = api_path(ctx, operand);
        let w = wide(&extended);
        let mut owner: *mut c_void = std::ptr::null_mut();
        let mut group: *mut c_void = std::ptr::null_mut();
        let mut dacl: *mut Acl = std::ptr::null_mut();
        let mut sd: *mut c_void = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                w.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                &mut group,
                &mut dacl as *mut *mut Acl as *mut *mut c_void,
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        let fallback = (
            ("0".to_string(), String::new()),
            ("0".to_string(), String::new()),
        );
        if status != 0 {
            return (fallback.0, fallback.1, read_install_mode(Path::new(&extended)));
        }
        let o = if owner.is_null() {
            ("0".to_string(), String::new())
        } else {
            account_from_sid(owner)
        };
        let g = if group.is_null() {
            ("0".to_string(), String::new())
        } else {
            account_from_sid(group)
        };
        let mode = if dacl.is_null() {
            None
        } else {
            mode_from_marker(dacl)
        };
        if !sd.is_null() {
            unsafe { LocalFree(sd) };
        }
        (o, g, mode.or_else(|| read_install_mode(Path::new(&extended))))
    }

    fn sid_to_id(sid: *mut c_void) -> Option<String> {
        unsafe {
            if sid.is_null() || IsValidSid(sid) == 0 {
                return None;
            }
            let count = *GetSidSubAuthorityCount(sid);
            if count == 0 {
                return None;
            }
            let rid = *GetSidSubAuthority(sid, (count - 1) as DWORD);
            let auth = GetSidIdentifierAuthority(sid);
            let mut authority: u64 = 0;
            let value: [u8; 6] = std::ptr::read_unaligned(auth as *const [u8; 6]);
            for b in value {
                authority = (authority << 8) | b as u64;
            }
            let first = *GetSidSubAuthority(sid, 0);
            if authority == 5 && first == 21 && count >= 5 {
                return Some((0x30000u64 + rid as u64).to_string());
            }
            if authority == 16 {
                return Some((0x60000u64 + rid as u64).to_string());
            }
            Some(rid.to_string())
        }
    }

    fn lookup_sid_name(sid: *mut c_void) -> String {
        unsafe {
            let mut name_size = 0u32;
            let mut domain_size = 0u32;
            let mut use_: DWORD = 0;
            LookupAccountSidW(
                std::ptr::null(),
                sid,
                std::ptr::null(),
                &mut name_size,
                std::ptr::null(),
                &mut domain_size,
                &mut use_,
            );
            if name_size == 0 {
                return String::new();
            }
            let mut name = vec![0u16; name_size as usize];
            let mut domain = vec![0u16; domain_size.max(1) as usize];
            let mut dsize = domain_size;
            let rc = LookupAccountSidW(
                std::ptr::null(),
                sid,
                name.as_mut_ptr(),
                &mut name_size,
                domain.as_mut_ptr(),
                &mut dsize,
                &mut use_,
            );
            if rc == 0 {
                return String::new();
            }
            let len = name.iter().take_while(|&&c| c != 0).count();
            String::from_utf16_lossy(&name[..len])
        }
    }
}

#[cfg(not(windows))]
pub mod imp {
    use super::*;

    // These applets still expect Win32 codes, not raw errno values.
    #[cfg(target_os = "linux")]
    pub(crate) fn linux_error(err: std::io::Error) -> u32 {
        use std::io::ErrorKind;
        match err.kind() {
            ErrorKind::NotFound => 2,
            ErrorKind::PermissionDenied => 5,
            ErrorKind::AlreadyExists => 80,
            ErrorKind::NotADirectory => 267,
            ErrorKind::InvalidFilename => 206,
            _ if err.raw_os_error() == Some(40) => 1921, // Linux ELOOP
            _ => 1,
        }
    }

    #[cfg(target_os = "linux")]
    pub fn file_meta(ctx: &Ctx, operand: &str, lstat: bool) -> Result<FileMeta, u32> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};

        let path = api_path(ctx, operand);
        let m = if lstat {
            std::fs::symlink_metadata(path)
        } else {
            std::fs::metadata(path)
        }
        .map_err(linux_error)?;

        // The consumers interpret FILETIME ticks as signed. Avoid overflow
        // for filesystem dates outside that representation.
        fn timestamp(sec: i64, nsec: i64) -> FileTime {
            let ticks = (i128::from(sec) + 11_644_473_600) * 10_000_000 + i128::from(nsec) / 100;
            FileTime::from_u64(ticks.clamp(0, i128::from(i64::MAX)) as u64)
        }

        Ok(FileMeta {
            is_symlink: m.is_symlink(),
            is_dir: m.is_dir(),
            size: m.len(),
            links: m.nlink(),
            volume_serial: m.dev() as u32,
            index: m.ino(),
            atime: timestamp(m.atime(), m.atime_nsec()),
            mtime: timestamp(m.mtime(), m.mtime_nsec()),
            ctime: timestamp(m.ctime(), m.ctime_nsec()),
            btime: m
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| timestamp(d.as_secs() as i64, i64::from(d.subsec_nanos())))
                .unwrap_or_else(|| FileTime::from_epoch(0, 0)),
            read_only: m.permissions().readonly(),
            character_device: m.file_type().is_char_device(),
            is_fifo: m.file_type().is_fifo(),
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn file_meta(_ctx: &Ctx, _operand: &str, _lstat: bool) -> Result<FileMeta, u32> {
        Err(2)
    }
    pub fn read_symlink_target(api_path: &str) -> Option<String> {
        std::fs::read_link(api_path)
            .ok()
            .map(|t| t.to_string_lossy().into_owned())
    }
    pub fn read_lx_symlink_target(_api_path: &str) -> Option<String> {
        None
    }
    pub fn resolve_symlink_target(ctx: &Ctx, link_api_path: &str, target: &str) -> String {
        let folded = winux_core::path::normalize_operand(ctx.env, &ctx.cwd, target);
        if std::path::Path::new(&folded).is_absolute() {
            return folded;
        }
        match std::path::Path::new(link_api_path).parent() {
            Some(dir) => dir.join(&folded).to_string_lossy().into_owned(),
            None => folded,
        }
    }
    pub fn stdin_meta() -> Result<StdinMeta, u32> {
        Err(ERROR_INVALID_HANDLE)
    }
    pub fn set_file_times(
        _ctx: &Ctx,
        _operand: &str,
        _ctime: Option<FileTime>,
        _atime: Option<FileTime>,
        _mtime: Option<FileTime>,
        _is_dir_hint: bool,
        _no_dereference: bool,
    ) -> Result<(), u32> {
        Err(1)
    }
    #[cfg(target_os = "linux")]
    pub fn delete_file(ctx: &Ctx, operand: &str) -> Result<(), u32> {
        std::fs::remove_file(api_path(ctx, operand)).map_err(linux_error)
    }
    #[cfg(not(target_os = "linux"))]
    pub fn delete_file(_ctx: &Ctx, _operand: &str) -> Result<(), u32> {
        Err(1)
    }
    pub fn create_file(_ctx: &Ctx, _operand: &str) -> Result<(), u32> {
        Err(1)
    }
    #[cfg(target_os = "linux")]
    pub fn hard_link(ctx: &Ctx, existing: &str, link: &str) -> Result<(), u32> {
        std::fs::hard_link(api_path(ctx, existing), api_path(ctx, link)).map_err(linux_error)
    }
    #[cfg(not(target_os = "linux"))]
    pub fn hard_link(_ctx: &Ctx, _e: &str, _l: &str) -> Result<(), u32> {
        Err(1)
    }
    pub fn mount_point_reparse_buffer(substitute: &[u16], print: &[u16]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(16 + (substitute.len() + print.len() + 2) * 2);
        let data_len = (8 + (substitute.len() + print.len() + 2) * 2) as u16;
        bytes.extend_from_slice(&0xA000_0003u32.to_le_bytes());
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&((substitute.len() * 2) as u16).to_le_bytes());
        bytes.extend_from_slice(&((substitute.len() + 1) as u16 * 2).to_le_bytes());
        bytes.extend_from_slice(&((print.len() * 2) as u16).to_le_bytes());
        for ch in substitute {
            bytes.extend_from_slice(&ch.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        for ch in print {
            bytes.extend_from_slice(&ch.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes
    }
    pub fn create_junction(_ctx: &Ctx, _t: &str, _l: &str) -> Result<(), u32> {
        Err(1)
    }
    #[cfg(target_os = "linux")]
    pub fn create_symlink(ctx: &Ctx, target: &str, link: &str, _dir: bool) -> Result<(), u32> {
        // Keep a relative target relative to the link's parent.
        std::os::unix::fs::symlink(target, api_path(ctx, link)).map_err(linux_error)
    }
    #[cfg(not(target_os = "linux"))]
    pub fn create_symlink(_ctx: &Ctx, _t: &str, _l: &str, _d: bool) -> Result<(), u32> {
        Err(1)
    }
    pub fn file_accounts(_ctx: &Ctx, _operand: &str) -> ((String, String), (String, String)) {
        (
            ("0".to_string(), String::new()),
            ("0".to_string(), String::new()),
        )
    }
    pub fn file_accounts_mode(
        _ctx: &Ctx,
        _operand: &str,
    ) -> ((String, String), (String, String), Option<u32>) {
        (
            ("0".to_string(), String::new()),
            ("0".to_string(), String::new()),
            None,
        )
    }
    pub fn acl_mode_path(_path: &Path) -> Option<u32> {
        None
    }
    pub fn apply_acl_mode_path(_path: &Path, _mode: u32, _is_dir: bool) -> Result<(), u32> {
        Err(1)
    }
    pub fn to_local(_ft: i64) -> Option<(SystemTime, i32)> {
        None
    }
    pub fn from_local(_st: &SystemTime) -> Option<FileTime> {
        None
    }
    pub fn api_path(ctx: &Ctx, operand: &str) -> String {
        // #1726: an explicit empty operand is a path, never the cwd —
        // pass it through so every consumer stats "" and reports ENOENT
        // like GNU (the cwd join below used to absolutize "" onto ctx.cwd).
        if operand.is_empty() {
            return String::new();
        }
        if cfg!(target_os = "linux") {
            return ctx.cwd.join(operand).to_string_lossy().into_owned();
        }
        let mapped = winux_core::path::normalize_operand(ctx.env, &ctx.cwd, operand);
        if Path::new(&mapped).is_absolute() {
            mapped
        } else {
            ctx.cwd.join(&mapped).to_string_lossy().into_owned()
        }
    }
}

pub use imp::*;

/// Bare-name `.exe` transparency for the stat family (unixwin/WinuxCmd#1572):
/// `file_meta` on an extensionless operand that does not exist retries with
/// `.exe` appended, so `stat`/`ls` answer the same bare name the engine's
/// `test -e/-x` and the child-process PATHEXT resolution already answer.
///
/// The retry is deliberately narrow and stat-family-only: it lives in this
/// wrapper (used by `stat.rs` only), NOT in `file_meta`/`api_path`, so
/// create/open callers (`touch`, `ln`, `cp`, ...) keep creating exactly the
/// name they were given. Only `.exe` is tried (the issue's `java.exe` case
/// and the MSYS/Cygwin stat rule); `.com`/`.bat`/`.cmd` stay exec-only.
/// An explicit extension suppresses the retry (the childproc PATHEXT rule),
/// as does a trailing separator (a directory operand must stay a directory
/// probe). On retry failure the ORIGINAL error is returned, so the message
/// still names the operand as typed.
fn exe_retry_candidate(operand: &str) -> Option<String> {
    if operand.is_empty() || operand.ends_with('/') || operand.ends_with('\\') {
        return None;
    }
    // A dot in the final component means the caller named the extension
    // (mirrors childproc::lowercase_extension).
    let slash = operand.rfind(['/', '\\']);
    if let Some(dot) = operand.rfind('.') {
        if slash.is_none_or(|s| dot > s) {
            return None;
        }
    }
    Some(format!("{operand}.exe"))
}

/// `file_meta` plus the bare-name `.exe` retry above. Returns the metadata
/// and the operand actually statted (the typed name, or the `+ ".exe"`
/// candidate); callers that re-probe the path (owner/group, symlink target)
/// must use the returned name, while display keeps the typed name.
pub fn file_meta_exe(ctx: &Ctx, operand: &str, lstat: bool) -> Result<(FileMeta, String), u32> {
    match file_meta(ctx, operand, lstat) {
        Ok(m) => Ok((m, operand.to_string())),
        Err(e) if e == 2 || e == 3 => match exe_retry_candidate(operand) {
            Some(candidate) => match file_meta(ctx, &candidate, lstat) {
                Ok(m) => Ok((m, candidate)),
                Err(_) => Err(e),
            },
            None => Err(e),
        },
        Err(e) => Err(e),
    }
}

/// Win32 error -> GNU strerror-style reason string (the same mapping the
/// 1.x C++ applets use; 1314 is the documented no-Developer-Mode case).
pub fn win32_reason(err: u32) -> &'static str {
    match err {
        2 => "No such file or directory", // ERROR_FILE_NOT_FOUND
        3 => "No such file or directory", // ERROR_PATH_NOT_FOUND
        5 => "Permission denied",         // ERROR_ACCESS_DENIED
        6 => "Bad file descriptor",       // ERROR_INVALID_HANDLE (stat - on closed stdin)
        32 => "Device or resource busy",  // ERROR_SHARING_VIOLATION (the
        // Cygwin/MSYS EBUSY mapping; #2050 — a probe intercepted by a
        // filter driver or a share=0 holder must not read as EINVAL)
        33 => "Device or resource busy", // ERROR_LOCK_VIOLATION
        80 => "File exists",             // ERROR_FILE_EXISTS
        183 => "File exists",            // ERROR_ALREADY_EXISTS
        206 => "File name too long",     // ERROR_FILENAME_EXCED_RANGE
        267 => "Not a directory",        // ERROR_DIRECTORY (ENOTDIR shape;
        // touch's trailing-separator operand reports GNU's exact wording
        // with it: probed `touch f.txt/` -> "setting times of 'f.txt/':
        // Not a directory")
        2062 => "No such file or directory", // ERROR_CANT_ACCESS_FILE alt
        1314 => "Operation not permitted",   // ERROR_PRIVILEGE_NOT_HELD
        1 => "Operation not permitted",      // ERROR_INVALID_FUNCTION
        50 => "Operation not supported",     // ERROR_NOT_SUPPORTED
        1920 => "No such file or directory", // ERROR_CANT_ACCESS_FILE
        1921 => "Too many levels of symbolic links", // ERROR_CANT_RESOLVE_FILENAME (#2147)
        _ => "Invalid argument",
    }
}

/// Reader end of the #1038 fifo bridge (`open_fifo_read`): a std File
/// over the named-pipe handle whose EOF contract matches the C++
/// read_handle_to_string rule — once the writer closes, ReadFile fails
/// with ERROR_BROKEN_PIPE / ERROR_NO_DATA; that is clean EOF (GNU
/// read(2) returns 0), not an error, so buffered bytes survive.
pub struct FifoRead(std::fs::File);

impl std::io::Read for FifoRead {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buf) {
            Ok(n) => Ok(n),
            Err(e)
                if e.kind() == std::io::ErrorKind::BrokenPipe
                    || e.raw_os_error() == Some(232) /* ERROR_NO_DATA */ =>
            {
                Ok(0)
            }
            Err(e) => Err(e),
        }
    }
}

/// Writer end of the #1038 fifo bridge (`open_fifo_write`): a std File
/// over the named-pipe handle whose flush is a no-op. GNU tee writes a
/// fifo through unbuffered write(2) and closes — there is no flushable
/// user-space layer; Win32's FlushFileBuffers on a pipe handle instead
/// blocks until the reader consumes every buffered byte, which deadlocks
/// against line-interleaving readers (paste over two fifos) and reports
/// failure shapes GNU never produces.
pub struct FifoWrite(std::fs::File);

impl std::io::Write for FifoWrite {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Does `path` (api_path spelling) name a fifo marker? Non-Windows builds
/// have no markers (the marker is a WinuxCmd-on-Windows convention), so
/// the answer is always false there.
#[cfg(windows)]
pub fn is_winux_fifo_path(path: &str) -> bool {
    imp::is_winux_fifo(path)
}

#[cfg(not(windows))]
pub fn is_winux_fifo_path(_path: &str) -> bool {
    false
}

/// Blocking read open of a fifo operand (#1038). Non-Windows builds have
/// no bridge (see `is_winux_fifo_path`).
#[cfg(windows)]
pub fn open_fifo_read(path: &str) -> std::io::Result<FifoRead> {
    imp::open_fifo_read(path).map(FifoRead)
}

#[cfg(not(windows))]
pub fn open_fifo_read(_path: &str) -> std::io::Result<FifoRead> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "no fifo bridge on this platform",
    ))
}

/// Blocking write open of a fifo operand (#1038). Non-Windows builds have
/// no bridge (see `is_winux_fifo_path`).
#[cfg(windows)]
pub fn open_fifo_write(path: &str) -> std::io::Result<FifoWrite> {
    imp::open_fifo_write(path).map(FifoWrite)
}

#[cfg(not(windows))]
pub fn open_fifo_write(_path: &str) -> std::io::Result<FifoWrite> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "no fifo bridge on this platform",
    ))
}

#[cfg(test)]
mod api_path_probes {
    use super::*;
    use winux_core::MapEnv;

    /// A Ctx with cwd = base and no environment (no shell root: the
    /// shell-namespace legs stay inert and the drive folds run bare).
    #[cfg(windows)]
    fn plain_ctx(base: &Path) -> Ctx<'static> {
        let env: &'static MapEnv = Box::leak(Box::new(MapEnv::new()));
        Ctx::new(base.to_path_buf(), env)
    }

    #[test]
    fn issue1726_empty_operand_is_not_the_cwd() {
        // The operand boundary used to absolutize "" onto the cwd, so
        // every consumer statted the cwd for an empty operand (GNU:
        // open("") is ENOENT, never the cwd).
        let env: &'static MapEnv = Box::leak(Box::new(MapEnv::new()));
        let ctx = Ctx::new(Path::new(r"D:\wd").to_path_buf(), env);
        assert_eq!(imp::api_path(&ctx, ""), "");
    }

    #[test]
    fn probe_drive_folds() {
        #[cfg(windows)]
        {
            let ctx = plain_ctx(Path::new(r"D:\wd"));
            let out = imp::api_path(&ctx, "/cygdrive/d/repo/x/f.txt");
            assert_eq!(out, r"\\?\D:\repo\x\f.txt", "cygdrive fold");
            let out = imp::api_path(&ctx, "/mnt/d/repo/x/f.txt");
            assert_eq!(out, r"\\?\D:\repo\x\f.txt", "mnt fold");
            let out = imp::api_path(&ctx, "/d/repo/x/f.txt");
            assert_eq!(out, r"\\?\D:\repo\x\f.txt", "dialect fold");
        }
    }

    #[test]
    #[cfg(windows)]
    fn issue1869_root_cwd_dot_operand() {
        // cwd IS the drive root and the operand is ".": the join spells
        // "C:\.", the tail truncation shaves it to the bare drive, and
        // api_path used to emit the invalid "\\?\C:" — every consumer
        // then failed with ERROR_INVALID_PARAMETER where GNU stats the
        // root (#1869).
        let ctx = plain_ctx(Path::new(r"C:\"));
        assert_eq!(imp::api_path(&ctx, "."), r"\\?\C:\");
    }

    #[test]
    #[cfg(windows)]
    fn issue1869_drive_root_dot_suffix() {
        // The absolute spelling of the same landing: "C:\." itself.
        let ctx = plain_ctx(Path::new(r"D:\wd"));
        assert_eq!(imp::api_path(&ctx, r"C:\."), r"\\?\C:\");
    }

    #[test]
    #[cfg(windows)]
    fn issue1869_root_cwd_dot_backslash_dot() {
        // ".\." from the root: the "\.\" collapse leaves "C:\.", which
        // the tail truncation then shaves to the bare drive as well.
        let ctx = plain_ctx(Path::new(r"C:\"));
        assert_eq!(imp::api_path(&ctx, r".\."), r"\\?\C:\");
    }

    #[test]
    #[cfg(windows)]
    fn issue1869_drive_root_guards() {
        // Shapes that already land on the root (or below it) must not
        // move: the plain root spelling, a non-root cwd's ".", and a
        // root cwd's "./x".
        let root = plain_ctx(Path::new(r"C:\"));
        assert_eq!(imp::api_path(&root, r"C:\"), r"\\?\C:\");
        let sub = plain_ctx(Path::new(r"C:\dir"));
        assert_eq!(imp::api_path(&sub, "."), r"\\?\C:\dir");
        assert_eq!(imp::api_path(&root, "./x"), r"\\?\C:\x");
    }

    #[test]
    #[cfg(windows)]
    fn issue1872_dotdot_trailing_and_mid() {
        // #1872: a ".." component anywhere in the operand used to reach
        // the API verbatim ("\\?\C:\l4probe\.."), where the attribute
        // layer rejects dot segments outright (ERROR_INVALID_FILENAME)
        // — stat/touch failed with Invalid argument on shapes GNU
        // resolves to the parent. The collapse is lexical, at this one
        // operand boundary.
        // trailing "..", cwd-relative
        let ctx = plain_ctx(Path::new(r"C:\l4probe\ctrl"));
        assert_eq!(imp::api_path(&ctx, ".."), r"\\?\C:\l4probe");
        // trailing "..", absolute
        let ctx = plain_ctx(Path::new(r"D:\wd"));
        assert_eq!(imp::api_path(&ctx, r"C:\l4probe\.."), r"\\?\C:\");
        // mid-path ".."
        assert_eq!(
            imp::api_path(&ctx, r"C:\l4probe\..\l4probe"),
            r"\\?\C:\l4probe"
        );
        assert_eq!(imp::api_path(&ctx, r"C:\a\b\..\..\c"), r"\\?\C:\c");
        // leading ".." against the cwd join
        let ctx = plain_ctx(Path::new(r"C:\l4probe"));
        assert_eq!(imp::api_path(&ctx, r"..\ctrl"), r"\\?\C:\ctrl");
        assert_eq!(imp::api_path(&ctx, r"ctrl\..\ctrl"), r"\\?\C:\l4probe\ctrl");
    }

    #[test]
    #[cfg(windows)]
    fn issue1872_dotdot_root_climb_clamps() {
        // Climbing past the drive root stays at the root (the POSIX
        // rule), and a climb landing exactly on the root keeps the root
        // separator — the #1869 bare-drive rule.
        let root = plain_ctx(Path::new(r"C:\"));
        assert_eq!(imp::api_path(&root, ".."), r"\\?\C:\");
        assert_eq!(imp::api_path(&root, r"..\.."), r"\\?\C:\");
        assert_eq!(imp::api_path(&root, r"C:\.."), r"\\?\C:\");
        assert_eq!(imp::api_path(&root, r"C:\a\..\.."), r"\\?\C:\");
    }

    #[test]
    #[cfg(windows)]
    fn issue1872_dotdot_guards() {
        // ".." as part of a longer component is a plain name, not a
        // segment; non-dot shapes must not move.
        let ctx = plain_ctx(Path::new(r"C:\wd"));
        assert_eq!(imp::api_path(&ctx, r"C:\a\..\b"), r"\\?\C:\b");
        assert_eq!(imp::api_path(&ctx, r"C:\a\..b\c.."), r"\\?\C:\a\..b\c..");
        assert_eq!(imp::api_path(&ctx, r"C:\a\b"), r"\\?\C:\a\b");
    }

    #[test]
    fn dos_device_names_resolve() {
        // POSIX pseudo-devices and bare reserved names (1.x
        // resolve_pseudo_device_w / is_dos_device_name_w; the table moved
        // to winux_core::path in the wave3b port — C++ table verbatim,
        // which has no /dev/zero entry)
        assert_eq!(
            winux_core::path::resolve_pseudo_device("/dev/null"),
            Some("NUL")
        );
        assert_eq!(
            winux_core::path::resolve_pseudo_device("/dev/tty"),
            Some("CONIN$")
        );
        assert_eq!(winux_core::path::resolve_pseudo_device("nul"), Some("NUL"));
        assert_eq!(
            winux_core::path::resolve_pseudo_device("ConIN$"),
            Some("CONIN$")
        );
        assert_eq!(
            winux_core::path::resolve_pseudo_device("com4"),
            Some("COM4")
        );
        assert_eq!(
            winux_core::path::resolve_pseudo_device("LPT7"),
            Some("LPT7")
        );
        // whole operand only: a separator or extension names an ordinary file
        assert_eq!(winux_core::path::resolve_pseudo_device("dir/NUL"), None);
        assert_eq!(winux_core::path::resolve_pseudo_device("dir\\NUL"), None);
        assert_eq!(winux_core::path::resolve_pseudo_device("nul.txt"), None);
        assert_eq!(winux_core::path::resolve_pseudo_device("NULX"), None);
        assert_eq!(winux_core::path::resolve_pseudo_device("COM0"), None);
        assert_eq!(winux_core::path::resolve_pseudo_device("COM10"), None);
    }

    #[test]
    #[cfg(windows)]
    fn nul_device_probe_and_meta() {
        // the CI-safe device assertion: CreateFileW opens NUL
        assert!(winux_core::path::imp::probe_dos_device("NUL"));
        // file_meta synthesizes a character-device record (GNU %F
        // "character special file", size 0) instead of the CRT stat
        // EINVAL/EPERM refusal (#276)
        let ctx = plain_ctx(Path::new("wd"));
        let m = imp::file_meta(&ctx, "/dev/null", true).expect("/dev/null meta");
        assert!(m.character_device);
        assert!(!m.is_dir && !m.is_symlink);
        assert_eq!(m.size, 0);
        assert_eq!(m.links, 1);
        let m = imp::file_meta(&ctx, "NUL", false).expect("NUL meta");
        assert!(m.character_device);
        // a device name with a separator is an ordinary (missing) file
        assert!(imp::file_meta(&ctx, "dir/NUL", true).is_err());
        // the device name passes through api_path verbatim (no \\?\ prefix)
        assert_eq!(imp::api_path(&ctx, "/dev/null"), "NUL");
        assert_eq!(imp::api_path(&ctx, "con"), "CON");
    }

    #[test]
    fn exe_retry_candidate_rules() {
        // #1572: bare names retry with ".exe"; anything that already names
        // an extension, or a directory probe, does not.
        assert_eq!(
            super::exe_retry_candidate("java"),
            Some("java.exe".to_string())
        );
        assert_eq!(
            super::exe_retry_candidate(r"bin\java"),
            Some(r"bin\java.exe".to_string())
        );
        assert_eq!(
            super::exe_retry_candidate("bin/java"),
            Some("bin/java.exe".to_string())
        );
        assert_eq!(super::exe_retry_candidate("java.exe"), None);
        assert_eq!(super::exe_retry_candidate("java.txt"), None);
        assert_eq!(
            super::exe_retry_candidate("dir.with.dots/java"),
            Some("dir.with.dots/java.exe".to_string())
        );
        assert_eq!(super::exe_retry_candidate("java/"), None);
        assert_eq!(super::exe_retry_candidate(r"java\"), None);
        assert_eq!(super::exe_retry_candidate(""), None);
    }

    #[test]
    fn win32_reason_maps_eloop_ebusy_and_enotdir() {
        assert_eq!(super::win32_reason(32), "Device or resource busy");
        assert_eq!(super::win32_reason(33), "Device or resource busy");
        assert_eq!(super::win32_reason(267), "Not a directory");
        assert_eq!(
            super::win32_reason(1921),
            "Too many levels of symbolic links"
        );
    }

    #[test]
    #[cfg(windows)]
    fn shell_tree_maps_through_winux_core() {
        // wave3b: with a shell root configured, the "/"-prefixed spellings
        // resolve through the tree; /tmp pins to TMPDIR (the per-user temp
        // namespace, niubash#94).
        let env: &'static MapEnv = Box::leak(Box::new({
            let mut e = MapEnv::new();
            e.set("WINUXSH_ROOT", r"D:\shellroot");
            e.set("TMPDIR", r"C:\tmproot");
            e
        }));
        let ctx = Ctx::new(std::path::PathBuf::from(r"D:\wd"), env);
        assert_eq!(imp::api_path(&ctx, "/"), r"\\?\D:\shellroot");
        assert_eq!(
            imp::api_path(&ctx, "/tmp/probe/dir"),
            r"\\?\C:\tmproot\probe\dir"
        );
        assert_eq!(
            imp::api_path(&ctx, "/etc/passwd"),
            r"\\?\D:\shellroot\etc\passwd"
        );
        assert_eq!(imp::api_path(&ctx, "/mnt/d/x"), r"\\?\D:\x");
    }
}
