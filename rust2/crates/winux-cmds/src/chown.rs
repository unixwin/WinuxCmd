//! `chown` — GNU coreutils grammar with real Windows ownership semantics.
//!
//! Spec grammar matches GNU (probed against coreutils 9.4):
//! `[OWNER][:[GROUP]]`; an empty spec or a bare `:` is a no-op (rc 0);
//! `OWNER:` (trailing colon, named owner) also selects the owner's login
//! group on POSIX — Windows has no login-group model, so the owner part is
//! applied and the group left untouched (documented deviation); a numeric
//! owner with trailing colon is `invalid spec` because the login-group
//! lookup fails on POSIX too (verified: `1234:` -> invalid spec,
//! `root:` -> ok). Two colons report the whole spec as `invalid user`
//! (verified); validation order is user first, then group
//! (`invalid user: 'u'` / `invalid group: ':g'`, verified).
//!
//! Windows capability matrix (this is what the OS can honestly do):
//! * `:group` named — real change via SetNamedSecurityInfoW
//!   (GROUP_SECURITY_INFORMATION); the file owner holds implicit
//!   WRITE_OWNER, so an unprivileged owner can set the primary group.
//! * named owner — real change via OWNER_SECURITY_INFORMATION: setting
//!   your own SID succeeds (no-op when already owner); changing to another
//!   account needs SeTakeOwnershipPrivilege and maps to GNU's
//!   `changing ownership of 'f': Operation not permitted`, rc 1,
//!   continuing with the remaining operands (verified GNU behavior).
//! * numeric uid/gid — no Windows model; validated and applied as an
//!   honest no-op (rc 0), matching the root-oracle's rc.
//! * `--from=SPEC` filters by current owner/group SID (named parts);
//!   numeric parts cannot match on Windows (documented) — non-matching
//!   operands skip the change, and `-v` still prints the retained line
//!   (GNU chown-core.c:401-405, :493-519; probe `--from=:daemon -v f`).
//! * `--reference=RFILE` copies owner+group SIDs from RFILE; a missing
//!   reference is `failed to get attributes of 'x': ...` rc 1 (verified);
//!   with `--reference` every positional is a file operand (verified:
//!   `chown root --reference=f g` reports `cannot access 'root'`).
//!
//! `-v`/`-c` wording (verified against the oracle): owner(+group) change
//! `changed ownership of 'f' from A:B to C:D`; group-only change also uses
//! the ownership noun (`chown :g`: `changed ownership ... to :g`, from
//! chown.c:342-345); no change `ownership of 'f' retained as A:B`
//! (owner-only specs show `as A`; a no-op spec shows bare `retained`).
//! A failed change with `-v` prints `failed to change ownership of 'f'
//! from A to B` on stdout (chown-core.c:176-191) beside the stderr
//! diagnosis; `-f` suppresses only the diagnosis. `-R` walks preorder and
//! refuses filesystem roots like chmod
//! (`it is dangerous to operate recursively on '/'`).
//!
//! Danger surface: tests only touch ScratchCtx temp files owned by the
//! current user, and never assign ownership to a different account.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::argopt::{self, OptSpec};
use crate::fsutil::{
    is_native_root_operand, is_preserve_root_operand, link_target_is_root,
    preserve_root_refusal_lines, resolve,
};
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

/// Registration order mirrors upstream chown.c's long_options table
/// (fetched 9.4 source: recursive, changes, dereference, from,
/// no-dereference, no-preserve-root, preserve-root, quiet, silent,
/// reference, verbose). -H/-L/-P are short-only upstream. The 1.x
/// invented longs were wrong on three counts: -L is not --dereference
/// (a standalone GNU option), -P is not --no-dereference (that is -h's
/// long form), and -H had no long at all — the invented names also broke
/// abbreviation (probed f4: `--no-d` resolves to --no-dereference
/// upstream, and the old table made it ambiguous).
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('R'),
        long: "recursive",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "changes",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "dereference",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "from",
        takes_value: true,
    },
    OptSpec {
        short: Some('h'),
        long: "no-dereference",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "no-preserve-root",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "preserve-root",
        takes_value: false,
    },
    OptSpec {
        short: Some('f'),
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "silent",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "reference",
        takes_value: true,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: Some('H'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('L'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('P'),
        long: "",
        takes_value: false,
    },
];

/// The upstream dereference state machine (chown.c 9.4; shared with
/// chgrp.rs). `-H`/`-L` imply dereference-on; `-P` forces the physical
/// bit; `--dereference`/`-h` set dereference directly; a `-R` seen while
/// dereference is still unspecified pins it to off. The `-R --dereference
/// requires either -H or -L` error is decided after the full parse when
/// the traversal bit is still physical and dereference is on (probed
/// H7: `-P -R --dereference` still errors; e9/e10 fix the order).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum BitMode {
    Physical,
    Comfollow,
    Logical,
}

pub(crate) struct DerefMachine {
    pub bit: BitMode,
    deref: i32,
    pub recursive: bool,
}

impl DerefMachine {
    pub fn new() -> Self {
        Self {
            bit: BitMode::Physical,
            deref: -1,
            recursive: false,
        }
    }

    pub fn feed(&mut self, key: &str) {
        match key {
            "H" => {
                self.bit = BitMode::Comfollow;
                self.deref = 1;
            }
            "L" => {
                self.bit = BitMode::Logical;
                self.deref = 1;
            }
            "P" => self.bit = BitMode::Physical,
            "dereference" => self.deref = 1,
            "no-dereference" => self.deref = 0,
            "recursive" => {
                self.recursive = true;
                if self.deref == -1 {
                    self.deref = 0;
                }
            }
            _ => {}
        }
    }

    pub fn parse(p: &argopt::Parsed) -> Self {
        let mut m = Self::new();
        for f in &p.flags {
            m.feed(f);
        }
        m
    }

    /// Upstream error, decided post-parse. rc 1, no Try line (error(),
    /// not usage() — probed G5/O5). The wording lives at the call site as
    /// an I18N fallback (`command.<cmd>.error.dereference_requires`).
    pub fn has_combo_error(&self) -> bool {
        self.recursive && self.bit == BitMode::Physical && self.deref == 1
    }

    pub fn affect_symlink_referent(&self) -> bool {
        self.deref != 0
    }
}

/// One resolved spec part: absent, numeric (no Windows model), or a
/// resolved SID with a display name.
#[derive(Clone, Debug)]
enum Part {
    Absent,
    Numeric(String),
    Sid(Vec<u8>, String),
}

#[derive(Clone, Debug)]
struct Spec {
    owner: Part,
    group: Part,
    /// spec contained `:` (or the deprecated `.` alias — both drive the
    /// `owner:group` wording shape)
    colon: bool,
    /// nothing was requested at all (`""` or `":"`) — bare `retained`
    noop: bool,
    /// deprecated BSD dot form was used (drives the should-be-':' warning)
    dot: bool,
}

// ---------------------------------------------------------------- FFI

#[cfg(windows)]
mod ffi {
    pub const SE_FILE_OBJECT: u32 = 1;
    pub const OWNER_SECURITY_INFORMATION: u32 = 0x1;
    pub const GROUP_SECURITY_INFORMATION: u32 = 0x2;
    pub const ERROR_SUCCESS: u32 = 0;
    pub const ERROR_ACCESS_DENIED: u32 = 5;
    pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    pub const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
    pub const READ_CONTROL: u32 = 0x0002_0000;
    pub const WRITE_OWNER: u32 = 0x0008_0000;
    pub const FILE_SHARE_ALL: u32 = 0x0000_0007;
    pub const OPEN_EXISTING: u32 = 3;
    pub const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    pub const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    pub const INVALID_HANDLE_VALUE: *mut core::ffi::c_void = -1isize as *mut core::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const core::ffi::c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: *mut core::ffi::c_void,
        ) -> *mut core::ffi::c_void;
        pub fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
        pub fn GetLastError() -> u32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        pub fn LookupAccountNameW(
            lp_system_name: *const u16,
            lp_account_name: *const u16,
            sid: *mut u8,
            cb_sid: *mut u32,
            referenced_domain_name: *mut u16,
            cch_referenced_domain_name: *mut u32,
            pe_use: *mut i32,
        ) -> i32;
        pub fn LookupAccountSidW(
            lp_system_name: *const u16,
            sid: *mut core::ffi::c_void,
            lp_name: *mut u16,
            cch_name: *mut u32,
            referenced_domain_name: *mut u16,
            cch_referenced_domain_name: *mut u32,
            pe_use: *mut u32,
        ) -> i32;
        pub fn GetLengthSid(psid: *const u8) -> u32;
        // Get/SetNamedSecurityInfoW are in Advapi32.lib (MSDN: header
        // aclapi.h, library Advapi32.lib) — no aclapi.lib dependency.
        pub fn GetNamedSecurityInfoW(
            object_name: *const u16,
            object_type: u32,
            security_info: u32,
            ppsid_owner: *mut *mut u8,
            ppsid_group: *mut *mut u8,
            pp_dacl: *mut *mut u8,
            pp_sacl: *mut *mut u8,
            pp_security_descriptor: *mut *mut core::ffi::c_void,
        ) -> u32;
        pub fn GetSecurityInfo(
            handle: *mut core::ffi::c_void,
            object_type: u32,
            security_info: u32,
            ppsid_owner: *mut *mut u8,
            ppsid_group: *mut *mut u8,
            pp_dacl: *mut *mut u8,
            pp_sacl: *mut *mut u8,
            pp_security_descriptor: *mut *mut core::ffi::c_void,
        ) -> u32;
        pub fn SetSecurityInfo(
            handle: *mut core::ffi::c_void,
            object_type: u32,
            security_info: u32,
            psid_owner: *const u8,
            psid_group: *const u8,
            p_dacl: *const u8,
            p_sacl: *const u8,
        ) -> u32;
        pub fn SetNamedSecurityInfoW(
            object_name: *const u16,
            object_type: u32,
            security_info: u32,
            psid_owner: *const u8,
            psid_group: *const u8,
            p_dacl: *const u8,
            p_sacl: *const u8,
        ) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Resolve an account name to its SID + bare display name.
#[cfg(windows)]
pub(crate) fn lookup_account(name: &str) -> Option<(Vec<u8>, String)> {
    unsafe {
        let wname = wide(name);
        let mut cb_sid = 0u32;
        let mut cb_domain = 0u32;
        let mut use_type = 0i32;
        // first call with NULL buffers to size them
        if ffi::LookupAccountNameW(
            std::ptr::null(),
            wname.as_ptr(),
            std::ptr::null_mut(),
            &mut cb_sid,
            std::ptr::null_mut(),
            &mut cb_domain,
            &mut use_type,
        ) == 0
            && std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
                != ffi::ERROR_INSUFFICIENT_BUFFER as i32
        {
            return None;
        }
        if cb_sid == 0 {
            return None;
        }
        let mut sid = vec![0u8; cb_sid as usize];
        let mut domain = vec![0u16; (cb_domain as usize).max(1)];
        let mut cb_domain2 = domain.len() as u32;
        if ffi::LookupAccountNameW(
            std::ptr::null(),
            wname.as_ptr(),
            sid.as_mut_ptr(),
            &mut cb_sid,
            domain.as_mut_ptr(),
            &mut cb_domain2,
            &mut use_type,
        ) == 0
        {
            return None;
        }
        let dn = String::from_utf16_lossy(&domain[..cb_domain2 as usize]);
        let full = if dn.is_empty() {
            name.to_string()
        } else {
            format!("{dn}\\{name}")
        };
        Some((sid, full))
    }
}

#[cfg(not(windows))]
pub(crate) fn lookup_account(_name: &str) -> Option<(Vec<u8>, String)> {
    None
}

/// Resolve a SID to a displayable account name (domain-qualified).
#[cfg(windows)]
pub(crate) fn lookup_sid_name(sid: &[u8]) -> Option<String> {
    unsafe {
        let mut name = vec![0u16; 256];
        let mut domain = vec![0u16; 256];
        let mut cch_name = name.len() as u32;
        let mut cch_domain = domain.len() as u32;
        let mut use_type = 0u32;
        if ffi::LookupAccountSidW(
            std::ptr::null(),
            sid.as_ptr() as *mut core::ffi::c_void,
            name.as_mut_ptr(),
            &mut cch_name,
            domain.as_mut_ptr(),
            &mut cch_domain,
            &mut use_type,
        ) == 0
        {
            return None;
        }
        let n = String::from_utf16_lossy(&name[..cch_name as usize]);
        let d = String::from_utf16_lossy(&domain[..cch_domain as usize]);
        Some(if d.is_empty() { n } else { format!("{d}\\{n}") })
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn lookup_sid_name(_sid: &[u8]) -> Option<String> {
    None
}

/// Read the current owner and group SIDs of a file.
#[cfg(windows)]
pub(crate) fn get_owner_group(path: &Path) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), u32> {
    unsafe {
        let wpath = wide(&path.to_string_lossy());
        let mut powner: *mut u8 = std::ptr::null_mut();
        let mut pgroup: *mut u8 = std::ptr::null_mut();
        let mut pdacl: *mut u8 = std::ptr::null_mut();
        let mut psacl: *mut u8 = std::ptr::null_mut();
        let mut psd: *mut core::ffi::c_void = std::ptr::null_mut();
        let rc = ffi::GetNamedSecurityInfoW(
            wpath.as_ptr(),
            ffi::SE_FILE_OBJECT,
            ffi::OWNER_SECURITY_INFORMATION | ffi::GROUP_SECURITY_INFORMATION,
            &mut powner,
            &mut pgroup,
            &mut pdacl,
            &mut psacl,
            &mut psd,
        );
        if rc != ffi::ERROR_SUCCESS {
            return Err(rc);
        }
        let copy = |p: *mut u8| -> Option<Vec<u8>> {
            if p.is_null() {
                return None;
            }
            let len = ffi::GetLengthSid(p) as usize;
            Some(std::slice::from_raw_parts(p, len).to_vec())
        };
        let owner = copy(powner);
        let group = copy(pgroup);
        if !psd.is_null() {
            ffi::LocalFree(psd);
        }
        Ok((owner, group))
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn get_owner_group(_path: &Path) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), u32> {
    Err(1)
}

/// Apply owner and/or group SIDs to a file. Returns the Win32 error code.
#[cfg(windows)]
pub(crate) fn set_owner_group(
    path: &Path,
    owner: Option<&[u8]>,
    group: Option<&[u8]>,
) -> Result<(), u32> {
    unsafe {
        let wpath = wide(&path.to_string_lossy());
        let mut info = 0u32;
        let mut powner: *const u8 = std::ptr::null();
        let mut pgroup: *const u8 = std::ptr::null();
        if let Some(o) = owner {
            info |= ffi::OWNER_SECURITY_INFORMATION;
            powner = o.as_ptr();
        }
        if let Some(g) = group {
            info |= ffi::GROUP_SECURITY_INFORMATION;
            pgroup = g.as_ptr();
        }
        let rc = ffi::SetNamedSecurityInfoW(
            wpath.as_ptr(),
            ffi::SE_FILE_OBJECT,
            info,
            powner,
            pgroup,
            std::ptr::null(),
            std::ptr::null(),
        );
        if rc == ffi::ERROR_SUCCESS {
            Ok(())
        } else {
            Err(rc)
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn set_owner_group(
    _path: &Path,
    _owner: Option<&[u8]>,
    _group: Option<&[u8]>,
) -> Result<(), u32> {
    Err(1)
}

#[cfg(windows)]
pub(crate) fn get_owner_group_link(path: &Path) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), u32> {
    unsafe {
        let wpath = wide(&path.to_string_lossy());
        let handle = ffi::CreateFileW(
            wpath.as_ptr(),
            ffi::READ_CONTROL,
            ffi::FILE_SHARE_ALL,
            std::ptr::null(),
            ffi::OPEN_EXISTING,
            ffi::FILE_FLAG_BACKUP_SEMANTICS | ffi::FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        );
        if handle == ffi::INVALID_HANDLE_VALUE {
            return Err(ffi::GetLastError());
        }
        let mut powner: *mut u8 = std::ptr::null_mut();
        let mut pgroup: *mut u8 = std::ptr::null_mut();
        let mut pdacl: *mut u8 = std::ptr::null_mut();
        let mut psacl: *mut u8 = std::ptr::null_mut();
        let mut psd: *mut core::ffi::c_void = std::ptr::null_mut();
        let rc = ffi::GetSecurityInfo(
            handle,
            ffi::SE_FILE_OBJECT,
            ffi::OWNER_SECURITY_INFORMATION | ffi::GROUP_SECURITY_INFORMATION,
            &mut powner,
            &mut pgroup,
            &mut pdacl,
            &mut psacl,
            &mut psd,
        );
        let res = if rc == ffi::ERROR_SUCCESS {
            let copy = |p: *mut u8| -> Option<Vec<u8>> {
                if p.is_null() {
                    return None;
                }
                let len = ffi::GetLengthSid(p) as usize;
                Some(std::slice::from_raw_parts(p, len).to_vec())
            };
            Ok((copy(powner), copy(pgroup)))
        } else {
            Err(rc)
        };
        if !psd.is_null() {
            ffi::LocalFree(psd);
        }
        ffi::CloseHandle(handle);
        res
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn get_owner_group_link(path: &Path) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), u32> {
    get_owner_group(path)
}

#[cfg(windows)]
pub(crate) fn set_owner_group_link(
    path: &Path,
    owner: Option<&[u8]>,
    group: Option<&[u8]>,
) -> Result<(), u32> {
    unsafe {
        let wpath = wide(&path.to_string_lossy());
        let handle = ffi::CreateFileW(
            wpath.as_ptr(),
            ffi::WRITE_OWNER,
            ffi::FILE_SHARE_ALL,
            std::ptr::null(),
            ffi::OPEN_EXISTING,
            ffi::FILE_FLAG_BACKUP_SEMANTICS | ffi::FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        );
        if handle == ffi::INVALID_HANDLE_VALUE {
            return Err(ffi::GetLastError());
        }
        let mut info = 0u32;
        let mut powner: *const u8 = std::ptr::null();
        let mut pgroup: *const u8 = std::ptr::null();
        if let Some(o) = owner {
            info |= ffi::OWNER_SECURITY_INFORMATION;
            powner = o.as_ptr();
        }
        if let Some(g) = group {
            info |= ffi::GROUP_SECURITY_INFORMATION;
            pgroup = g.as_ptr();
        }
        let rc = ffi::SetSecurityInfo(
            handle,
            ffi::SE_FILE_OBJECT,
            info,
            powner,
            pgroup,
            std::ptr::null(),
            std::ptr::null(),
        );
        ffi::CloseHandle(handle);
        if rc == ffi::ERROR_SUCCESS {
            Ok(())
        } else {
            Err(rc)
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn set_owner_group_link(
    path: &Path,
    owner: Option<&[u8]>,
    group: Option<&[u8]>,
) -> Result<(), u32> {
    set_owner_group(path, owner, group)
}

// Linux prototype shared with chgrp. Keep numeric and reference IDs
// opaque to the SID-based callers. Named accounts still need separate
// user and group lookup on Linux.
#[cfg(target_os = "linux")]
pub(crate) use linux_ownership::{
    get_owner_group, get_owner_group_link, lookup_sid_name, set_owner_group, set_owner_group_link,
};

#[cfg(target_os = "linux")]
mod linux_ownership {
    use std::fs;
    use std::os::unix::fs::{chown, lchown, MetadataExt};
    use std::path::Path;

    type Ids = (Option<Vec<u8>>, Option<Vec<u8>>);

    // chgrp consumes the existing Win32 error categories.
    fn error(e: std::io::Error) -> u32 {
        match e.kind() {
            std::io::ErrorKind::NotFound => 2,
            std::io::ErrorKind::PermissionDenied => 5,
            std::io::ErrorKind::InvalidInput => 87, // ERROR_INVALID_PARAMETER
            _ => 1,
        }
    }

    fn ids(md: fs::Metadata) -> Ids {
        let bytes = |id: u32| Some(id.to_ne_bytes().to_vec());
        (bytes(md.uid()), bytes(md.gid()))
    }

    fn id(bytes: &[u8]) -> Result<u32, u32> {
        let value = u32::from_ne_bytes(bytes.try_into().map_err(|_| 1u32)?);
        // -1 means "leave unchanged" to chown, never an explicit ID.
        if value == u32::MAX {
            return Err(1);
        }
        Ok(value)
    }

    pub(crate) fn lookup_sid_name(bytes: &[u8]) -> Option<String> {
        id(bytes).ok().map(|n| n.to_string())
    }

    pub(crate) fn get_owner_group(path: &Path) -> Result<Ids, u32> {
        fs::metadata(path).map(ids).map_err(error)
    }

    pub(crate) fn get_owner_group_link(path: &Path) -> Result<Ids, u32> {
        fs::symlink_metadata(path).map(ids).map_err(error)
    }

    pub(crate) fn set_owner_group(
        path: &Path,
        owner: Option<&[u8]>,
        group: Option<&[u8]>,
    ) -> Result<(), u32> {
        chown(path, owner.map(id).transpose()?, group.map(id).transpose()?).map_err(error)
    }

    pub(crate) fn set_owner_group_link(
        path: &Path,
        owner: Option<&[u8]>,
        group: Option<&[u8]>,
    ) -> Result<(), u32> {
        lchown(path, owner.map(id).transpose()?, group.map(id).transpose()?).map_err(error)
    }

    #[test]
    fn reference_ids_round_trip_without_following_a_dangling_link() {
        let sc = winux_core::test_support::ScratchCtx::new("linux-owner");
        let path = sc.path("link");
        std::os::unix::fs::symlink("missing", &path).unwrap();
        assert_eq!(get_owner_group(&path), Err(2));
        let (uid, gid) = get_owner_group_link(&path).unwrap();
        let md = fs::symlink_metadata(&path).unwrap();
        assert_eq!(id(uid.as_deref().unwrap()), Ok(md.uid()));
        assert_eq!(id(gid.as_deref().unwrap()), Ok(md.gid()));
        set_owner_group_link(&path, uid.as_deref(), gid.as_deref()).unwrap();
        assert!(!sc.path("missing").exists());
        assert!(id(&[]).is_err());
        assert!(id(&u32::MAX.to_ne_bytes()).is_err());
        assert_eq!(super::numeric_id(&md.uid().to_string()), uid);
        assert!(super::numeric_id(&u32::MAX.to_string()).is_none());
        assert!(super::numeric_id("4294967296").is_none());
    }
}

pub(crate) fn format_win32_err(rc: u32) -> &'static str {
    #[cfg(target_os = "linux")]
    if rc != 5 {
        return crate::fs_win::win32_reason(rc);
    }
    #[cfg(windows)]
    if rc == ffi::ERROR_ACCESS_DENIED || rc == ffi::ERROR_PRIVILEGE_NOT_HELD {
        return "Operation not permitted";
    }
    let _ = rc;
    "Operation not permitted"
}

fn sids_equal(a: Option<&Vec<u8>>, b: Option<&Vec<u8>>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

fn display_part(p: &Part) -> String {
    match p {
        Part::Absent => String::new(),
        Part::Numeric(s) => s.clone(),
        Part::Sid(_, name) => name.clone(),
    }
}

// ------------------------------------------------------------- parsing

fn is_numeric(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// Encode a Linux numeric operand exactly like a metadata ID. Reject
/// the kernel's "leave unchanged" sentinel before any filesystem work.
pub(crate) fn numeric_id(digits: &str) -> Option<Vec<u8>> {
    let id = digits.parse::<u32>().ok()?;
    (id != u32::MAX).then(|| id.to_ne_bytes().to_vec())
}

/// Numeric operands are display-only on Windows. Linux uses the same
/// comparison and setter path as an ID obtained from --reference.
fn resolve_part(name: &str) -> Option<Part> {
    if name.is_empty() {
        return Some(Part::Absent);
    }
    if is_numeric(name) {
        if cfg!(target_os = "linux") {
            return numeric_id(name).map(|id| Part::Sid(id, name.to_string()));
        }
        return Some(Part::Numeric(name.to_string()));
    }
    // Display the account spelling as input (GNU prints getpwnam's
    // pw_name, which is unqualified); the SID drives the real change.
    lookup_account(name).map(|(sid, _full)| Part::Sid(sid, name.to_string()))
}

/// Split `owner:group` per GNU parse_owner_group:
/// * `""` or `":"` -> no-change spec
/// * more than one colon -> None (reported as invalid user, whole spec)
/// * `owner:` (trailing colon): POSIX sets owner + owner's login group;
///   a numeric owner has no login group -> None (invalid spec, verified);
///   a named owner resolves owner-only on Windows (documented deviation).
fn split_spec(spec: &str) -> Option<(String, Option<String>)> {
    if spec.is_empty() {
        return Some((String::new(), None));
    }
    match spec.find(':') {
        None => Some((spec.to_string(), None)),
        Some(pos) => {
            let rest = &spec[pos + 1..];
            if rest.contains(':') {
                return None;
            }
            Some((spec[..pos].to_string(), Some(rest.to_string())))
        }
    }
}

/// Parse and validate a spec against the Windows account database.
/// `Err(msg)` carries the GNU-shaped diagnostic message.
/// Parse an OWNER[:GROUP] spec. Errors carry the bare GNU wording (no
/// "Try" line — upstream emits them via error(), not usage(); probed
/// f6/f7/f11). The deprecated BSD dot form `owner.group` is accepted with
/// the upstream warning when no colon is present (probed O15/O16/O18:
/// `chown -v 0.0 f` warns and applies 0:0); a second dot makes the whole
/// spec an invalid user (probed f11 `1.1.2`), and a colon present puts
/// the dot back into the owner name (probed O17 `1.1:0` -> invalid user).
/// `dot` reports that the deprecated form was used so the caller emits
/// `chown: warning: '.' should be ':': '<spec>'` once per dot spec.
fn parse_spec(ctx: &Ctx, spec: &str) -> Result<(Spec, bool), String> {
    // GNU userspec.c:257-275: with no colon but a dot, FIRST try the whole
    // spec as a login name; only if that fails retry with '.' as the
    // separator. If the retry also fails, the whole-spec error wins — so
    // `1001.` is `invalid user: '1001.'` (the dot retry's invalid-spec is
    // discarded), while `root.` reaches the login-group branch and warns.
    if !spec.contains(':') && spec.contains('.') {
        if let Some(owner) = resolve_part(spec) {
            return Ok((
                Spec {
                    owner,
                    group: Part::Absent,
                    colon: false,
                    noop: false,
                    dot: false,
                },
                false,
            ));
        }
        let (o, g) = spec.split_once('.').expect("dot form implies a dot");
        if !g.contains('.') {
            if let Ok(mut parsed) = parse_parts(ctx, spec, o, Some(g)) {
                parsed.dot = true;
                return Ok((parsed, true));
            }
        }
        return Err(tr!(
            ctx,
            "command.chown.error.invalid_user",
            "invalid user: {spec}",
            spec = winux_core::quoteaf(spec)
        ));
    }
    let (owner_s, group_s) = match split_spec(spec) {
        // more than one colon: upstream classifies by the GROUP side
        // (probed f6 `1:1:2` -> invalid group, whole spec)
        None => return Err(format!("invalid group: {}", winux_core::quoteaf(spec))),
        Some(pg) => pg,
    };
    Ok((parse_parts(ctx, spec, &owner_s, group_s.as_deref())?, false))
}

/// Body of the spec grammar once the separator has been chosen. `spec` is
/// the whole user-typed word, used in every diagnostic (GNU prints the
/// whole spec for invalid groups, probed f6).
fn parse_parts(
    ctx: &Ctx,
    spec: &str,
    owner_s: &str,
    group_s: Option<&str>,
) -> Result<Spec, String> {
    let colon = group_s.is_some();
    if owner_s.is_empty() && group_s.map(|g| g.is_empty()).unwrap_or(true) && colon {
        // bare ":" — no-change no-op
        return Ok(Spec {
            owner: Part::Absent,
            group: Part::Absent,
            colon,
            noop: true,
            dot: false,
        });
    }
    // GNU validates user first, then group (verified error order)
    let owner = if owner_s.is_empty() {
        Part::Absent
    } else {
        match resolve_part(owner_s) {
            Some(p) => p,
            None => return Err(format!("invalid user: {}", winux_core::quoteaf(spec))),
        }
    };
    // trailing colon: owner + login group. Numeric owners have no login
    // group even on POSIX -> invalid spec (verified `1234:`); named owners
    // resolve (verified `root:`); on Windows the group part is skipped.
    if colon && matches!(group_s, Some(g) if g.is_empty()) && !owner_s.is_empty() {
        if is_numeric(owner_s) {
            return Err(tr!(
                ctx,
                "command.chown.error.invalid_spec",
                "invalid spec: {spec}",
                spec = winux_core::quoteaf(spec)
            ));
        }
        return Ok(Spec {
            owner,
            group: Part::Absent,
            colon,
            noop: false,
            dot: false,
        });
    }
    let group = match group_s {
        None => Part::Absent,
        Some("") => Part::Absent,
        Some(g) => match resolve_part(g) {
            Some(p) => p,
            // upstream prints the WHOLE spec here (probed f6)
            None => return Err(format!("invalid group: {}", winux_core::quoteaf(spec))),
        },
    };
    Ok(Spec {
        owner,
        group,
        colon,
        noop: false,
        dot: false,
    })
}

// -------------------------------------------------------------- driver

/// `from <old> to <new>` fields in GNU's describe_change shape: a colon
/// spec names old owner:group and the requested owner:group; an owner-only
/// spec names just the owner on both sides (probed 9.4).
fn change_fields(old_owner: &str, old_group: &str, spec: &Spec) -> (String, String) {
    if spec.colon {
        (
            format!("{old_owner}:{old_group}"),
            format!(
                "{}:{}",
                display_part(&spec.owner),
                display_part(&spec.group)
            ),
        )
    } else {
        (old_owner.to_string(), display_part(&spec.owner))
    }
}

struct ChState<'i, 'o, 'c, 'e> {
    verbose: bool,
    changes_only: bool,
    quiet: bool,
    no_dereference: bool,
    from: Option<Spec>,
    /// I18N lookup host (error() wording); stdout change lines stay strict.
    ctx: &'c Ctx<'e>,
    io: &'i mut Io<'o>,
    failed: bool,
}

impl ChState<'_, '_, '_, '_> {
    /// GNU describe_change shapes (probed coreutils 9.4, src/chown-core.c:
    /// 153-207 with chown.c:342-345 forcing the "ownership" noun for a
    /// group-only spec):
    /// * owner(+group) change: `changed ownership of 'f' from A:B to C:D`
    ///   (owner-only spec: `from A to C`; group-only: `from A:B to :G`)
    /// * retained: `ownership of 'f' retained as A:B` (owner-only spec:
    ///   `as A`; a no-op spec shows bare `retained`). The old values are
    ///   printed, never the requested spec — the `--from` mismatch probe
    ///   `--from=:daemon -v daemon f` answers `retained as root`.
    /// `enabled` is `-v`, or `-c` restricted to the changed branch.
    #[allow(clippy::too_many_arguments)]
    fn describe(
        &mut self,
        name: &str,
        changed: bool,
        old_owner: &str,
        old_group: &str,
        spec: &Spec,
        enabled: bool,
    ) {
        if !enabled {
            return;
        }
        if changed {
            let (oldf, newf) = change_fields(old_owner, old_group, spec);
            let _ = writeln!(
                *self.io.stdout,
                "changed ownership of {} from {} to {}",
                winux_core::quoteaf(name),
                oldf,
                newf
            );
        } else if spec.noop {
            let _ = writeln!(
                *self.io.stdout,
                "ownership of {} retained",
                winux_core::quoteaf(name)
            );
        } else if matches!(spec.owner, Part::Absent) && matches!(spec.group, Part::Absent) {
            let _ = writeln!(
                *self.io.stdout,
                "ownership of {} retained",
                winux_core::quoteaf(name)
            );
        } else if spec.colon {
            // The retained line names what the file still has (old owner and
            // old group), not the requested spec (chown-core.c:193-196).
            let _ = writeln!(
                *self.io.stdout,
                "ownership of {} retained as {}:{}",
                winux_core::quoteaf(name),
                old_owner,
                old_group
            );
        } else {
            let _ = writeln!(
                *self.io.stdout,
                "ownership of {} retained as {}",
                winux_core::quoteaf(name),
                old_owner
            );
        }
    }

    /// `-v` failure line: GNU prints it on stdout next to the stderr
    /// diagnosis (chown-core.c:176-191, CH_FAILED). `-c` stays silent
    /// because no change happened (probed immutable-file case).
    fn describe_failed(&mut self, name: &str, old_owner: &str, old_group: &str, spec: &Spec) {
        if spec.noop || (matches!(spec.owner, Part::Absent) && matches!(spec.group, Part::Absent)) {
            let _ = writeln!(
                *self.io.stdout,
                "failed to change ownership of {}",
                winux_core::quoteaf(name)
            );
        } else {
            let (oldf, newf) = change_fields(old_owner, old_group, spec);
            let _ = writeln!(
                *self.io.stdout,
                "failed to change ownership of {} from {} to {}",
                winux_core::quoteaf(name),
                oldf,
                newf
            );
        }
    }

    fn process_file(&mut self, name: &str, path: &Path, spec: &Spec) {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(_) => {
                if !self.quiet {
                    let _ = writeln!(
                        self.io.stderr,
                        "chown: {}: {}",
                        tr!(
                            self.ctx,
                            "command.chown.error.cannot_access",
                            "cannot access {file}",
                            file = winux_core::q(name)
                        ),
                        "No such file or directory"
                    );
                }
                self.failed = true;
                return;
            }
        };
        let is_symlink = meta.file_type().is_symlink();
        if is_symlink && !self.no_dereference && !path.exists() {
            if !self.quiet {
                let _ = writeln!(
                    self.io.stderr,
                    "chown: cannot dereference {}: No such file or directory",
                    winux_core::q(name)
                );
            }
            self.failed = true;
            return;
        }
        let (old_owner, old_group) = if is_symlink && self.no_dereference {
            get_owner_group_link(path).unwrap_or((None, None))
        } else {
            get_owner_group(path).unwrap_or((None, None))
        };
        let old_owner_name = old_owner
            .as_ref()
            .and_then(|s| lookup_sid_name(s))
            .unwrap_or_else(|| "?".to_string());
        let old_group_name = old_group
            .as_ref()
            .and_then(|s| lookup_sid_name(s))
            .unwrap_or_else(|| "?".to_string());

        // --from filter: compare current owner/group SIDs. A mismatch skips
        // the change but -v still reports what the file retains (GNU
        // chown-core.c:401-405 then :493-519 with CH_NO_CHANGE_REQUESTED;
        // probe `--from=:daemon -v daemon f` -> "retained as root").
        if let Some(from) = &self.from {
            let owner_match = match &from.owner {
                Part::Absent => true,
                // numeric from-parts cannot be compared on Windows
                Part::Numeric(_) => false,
                Part::Sid(sid, _) => sids_equal(Some(sid), old_owner.as_ref()),
            };
            let group_match = match &from.group {
                Part::Absent => true,
                Part::Numeric(_) => false,
                Part::Sid(sid, _) => sids_equal(Some(sid), old_group.as_ref()),
            };
            if !(owner_match && group_match) {
                self.describe(
                    name,
                    false,
                    &old_owner_name,
                    &old_group_name,
                    spec,
                    self.verbose,
                );
                return;
            }
        }

        // what the OS can do with this spec
        let new_owner = match &spec.owner {
            Part::Absent | Part::Numeric(_) => None,
            Part::Sid(sid, _) => Some(sid.clone()),
        };
        let new_group = match &spec.group {
            Part::Absent | Part::Numeric(_) => None,
            Part::Sid(sid, _) => Some(sid.clone()),
        };
        if new_owner.is_none() && new_group.is_none() {
            // numeric/no-op spec: validated, nothing representable
            self.describe(
                name,
                false,
                &old_owner_name,
                &old_group_name,
                spec,
                self.verbose,
            );
            return;
        }
        let set_res = if is_symlink && self.no_dereference {
            set_owner_group_link(path, new_owner.as_deref(), new_group.as_deref())
        } else {
            set_owner_group(path, new_owner.as_deref(), new_group.as_deref())
        };
        match set_res {
            Ok(()) => {
                // decide "changed" from the actual SIDs, not the API call
                let owner_changed =
                    new_owner.is_some() && !sids_equal(new_owner.as_ref(), old_owner.as_ref());
                let group_changed =
                    new_group.is_some() && !sids_equal(new_group.as_ref(), old_group.as_ref());
                if owner_changed || group_changed {
                    self.describe(
                        name,
                        true,
                        &old_owner_name,
                        &old_group_name,
                        spec,
                        self.verbose || self.changes_only,
                    );
                } else {
                    self.describe(
                        name,
                        false,
                        &old_owner_name,
                        &old_group_name,
                        spec,
                        self.verbose,
                    );
                }
            }
            Err(rc) => {
                if self.verbose {
                    self.describe_failed(name, &old_owner_name, &old_group_name, spec);
                }
                if !self.quiet {
                    // Upstream chown.c error() shape: `changing
                    // ownership of 'f'` / `changing group of 'f'`, then the
                    // errno suffix. Two keys so the noun is translatable.
                    let msg = if matches!(spec.owner, Part::Absent) {
                        tr!(
                            self.ctx,
                            "command.chown.error.changing_group",
                            "changing group of {file}",
                            file = winux_core::quoteaf(name)
                        )
                    } else {
                        tr!(
                            self.ctx,
                            "command.chown.error.changing_ownership",
                            "changing ownership of {file}",
                            file = winux_core::quoteaf(name)
                        )
                    };
                    let _ = writeln!(self.io.stderr, "chown: {msg}: {}", format_win32_err(rc));
                }
                self.failed = true;
            }
        }
    }
}

pub fn chown_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("chown", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if p.has("help") || p.has("version") {
        return Ok(0);
    }
    if p.positionals.is_empty() {
        let msg = tr!(
            ctx,
            "command.chown.error.missing_operand",
            "missing operand"
        );
        let _ = usage_error(ctx, io, "chown", &msg);
        return Ok(1);
    }
    let verbose = p.has("verbose");
    let changes_only = p.has("changes") && !verbose;
    let quiet = p.has("quiet") || p.has("silent");

    // upstream dereference/traversal machine (see DerefMachine); the combo
    // error prints bare — rc 1, no Try line (probed O5).
    let deref = DerefMachine::parse(&p);
    if deref.has_combo_error() {
        let _ = writeln!(
            io.stderr,
            "chown: {}",
            tr!(
                ctx,
                "command.chown.error.dereference_requires",
                "-R --dereference requires either -H or -L"
            )
        );
        return Ok(1);
    }
    let recursive = deref.recursive;
    let no_dereference = !deref.affect_symlink_referent();
    // GNU getopt assignment order: the LAST of --preserve-root /
    // --no-preserve-root wins (probed P15/P16).
    let preserve_root =
        p.flag_last(&["preserve-root", "no-preserve-root"]) == Some("preserve-root");

    let reference = p.value_of("reference").map(|s| s.to_string());
    // --reference: every positional is a FILE operand (GNU verified).
    let ref_owner_group = match &reference {
        Some(r) => {
            let rp = resolve(ctx, Path::new(r));
            match rp.exists().then(|| get_owner_group(&rp)) {
                Some(Ok((o, g))) => match (o, g) {
                    (Some(o), Some(g)) => Some((o, g)),
                    _ => {
                        let _ = writeln!(
                            io.stderr,
                            "chown: {}: {}",
                            tr!(
                                ctx,
                                "command.chown.error.failed_get_attributes",
                                "failed to get attributes of {file}",
                                file = winux_core::quoteaf(r)
                            ),
                            "No such file or directory"
                        );
                        return Ok(1);
                    }
                },
                _ => {
                    let _ = writeln!(
                        io.stderr,
                        "chown: {}: {}",
                        tr!(
                            ctx,
                            "command.chown.error.failed_get_attributes",
                            "failed to get attributes of {file}",
                            file = winux_core::quoteaf(r)
                        ),
                        "No such file or directory"
                    );
                    return Ok(1);
                }
            }
        }
        None => None,
    };

    let spec: Spec = match &ref_owner_group {
        Some((o, g)) => Spec {
            owner: Part::Sid(o.clone(), lookup_sid_name(o).unwrap_or_else(|| "?".into())),
            group: Part::Sid(g.clone(), lookup_sid_name(g).unwrap_or_else(|| "?".into())),
            colon: true,
            noop: false,
            dot: false,
        },
        None => {
            let spec = p.positionals[0].to_string_lossy().into_owned();
            if p.positionals.len() == 1 {
                let msg = tr!(
                    ctx,
                    "command.chown.error.missing_operand_after",
                    "missing operand after {operand}",
                    operand = winux_core::quoteaf(&spec)
                );
                let _ = usage_error(ctx, io, "chown", &msg);
                return Ok(1);
            }
            match parse_spec(ctx, &spec) {
                Ok((s, dot)) => {
                    if dot {
                        // probed O15/O16 wording, emitted at parse time
                        let _ = writeln!(
                            io.stderr,
                            "chown: {}",
                            tr!(
                                ctx,
                                "command.chown.error.dot_separator_warning",
                                "warning: '.' should be ':': {spec}",
                                spec = winux_core::quoteaf(&spec)
                            )
                        );
                    }
                    s
                }
                Err(msg) => {
                    // bare error() shape — no Try line (probed f6/f7/f11)
                    let _ = writeln!(io.stderr, "chown: {msg}");
                    return Ok(1);
                }
            }
        }
    };

    let from = match p.value_of("from") {
        Some(f) => match parse_spec(ctx, f) {
            Ok((s, dot)) => {
                if dot {
                    // probed O18: --from=0.0 warns the same way
                    let _ = writeln!(
                        io.stderr,
                        "chown: {}",
                        tr!(
                            ctx,
                            "command.chown.error.dot_separator_warning",
                            "warning: '.' should be ':': {spec}",
                            spec = winux_core::quoteaf(f)
                        )
                    );
                }
                Some(s)
            }
            Err(msg) => {
                let _ = writeln!(io.stderr, "chown: {msg}");
                return Ok(1);
            }
        },
        None => None,
    };

    let files: Vec<String> = if reference.is_some() {
        p.positionals
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    } else {
        p.positionals[1..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };

    let mut st = ChState {
        verbose,
        changes_only,
        quiet,
        no_dereference,
        from,
        ctx,
        io,
        failed: false,
    };

    for name in &files {
        let path = resolve(ctx, Path::new(name));
        // Explicit GNU failsafe, per traversed operand in argv order
        // (upstream fires at FTS_D via ROOT_DEV_INO_CHECK; probed g7).
        if recursive && preserve_root && is_preserve_root_operand(ctx, name, &path) {
            for line in preserve_root_refusal_lines(ctx, "chown", name) {
                let _ = writeln!(st.io.stderr, "{line}");
            }
            st.failed = true;
            continue;
        }
        // Default-walk safety floor (A1 adjudication; see chmod). Native
        // volume roots and reparse points resolving onto roots are refused
        // even without --preserve-root; the namespace sandbox stays
        // walkable like GNU "/". Flag-independent.
        let is_link = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let link_carries_root = recursive && is_link && link_target_is_root(ctx, &path);
        if recursive && (is_native_root_operand(ctx, name, &path) || link_carries_root) {
            for line in preserve_root_refusal_lines(ctx, "chown", name) {
                let _ = writeln!(st.io.stderr, "{line}");
            }
            st.failed = true;
            continue;
        }
        if recursive && is_link {
            if deref.bit == BitMode::Physical {
                // upstream -P recursion lchowns the link itself and never
                // descends (probed O12/G16). NamedSecurityInfo follows
                // reparse points, so the link's own owner is unreachable —
                // upstream's lchown EOPNOTSUPP-ignored rule maps this to a
                // silent success.
                continue;
            }
            if recursive || deref.affect_symlink_referent() {
                // dereference the command-line link (-H/-L also traverse a
                // directory referent; probed O13/O14/G17/G18).
                let meta = match path.metadata() {
                    Ok(m) => m,
                    Err(_) => {
                        if !quiet {
                            let _ = writeln!(
                                st.io.stderr,
                                "chown: {}: No such file or directory",
                                tr!(
                                    ctx,
                                    "command.chown.error.cannot_access",
                                    "cannot access {file}",
                                    file = winux_core::quoteaf(name)
                                )
                            );
                        }
                        st.failed = true;
                        continue;
                    }
                };
                st.process_file(name, &path, &spec);
                if recursive && meta.is_dir() {
                    let mut visited = std::collections::HashSet::new();
                    walk_chown(ctx, &mut st, name, &path, &spec, &deref, &mut visited);
                }
                continue;
            }
            // non-recursive -h: upstream lchowns the link; unreachable on
            // Windows — EOPNOTSUPP mapping: silent success.
            continue;
        }
        if recursive && path.is_dir() {
            let mut visited = std::collections::HashSet::new();
            walk_chown(ctx, &mut st, name, &path, &spec, &deref, &mut visited);
        } else {
            st.process_file(name, &path, &spec);
        }
    }
    Ok(if st.failed { 1 } else { 0 })
}

/// GNU fts preorder with the upstream link policy (see the chgrp walker):
/// -P/default leaves traversal links untouched on Windows (upstream
/// lchowns them), -H/-L dereference link entries, and -L additionally
/// descends through link-to-directory entries with a cycle guard.
fn walk_chown(
    ctx: &Ctx,
    st: &mut ChState,
    display: &str,
    dir: &Path,
    spec: &Spec,
    deref: &DerefMachine,
    visited: &mut std::collections::HashSet<PathBuf>,
) {
    st.process_file(display, dir, spec);
    // shared cycle guard for -L link descents (fts FTS_DC skips silently)
    let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(key) {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => {
            if !st.quiet {
                let _ = writeln!(
                    st.io.stderr,
                    "chown: {}: Permission denied",
                    tr!(
                        ctx,
                        "command.chown.error.cannot_read_directory",
                        "cannot read directory {file}",
                        file = winux_core::quoteaf(display)
                    )
                );
            }
            st.failed = true;
            return;
        }
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        let child_display = format!(
            "{}/{}",
            display.trim_end_matches('/'),
            entry.file_name().to_string_lossy()
        );
        if ft.is_symlink() {
            if !deref.affect_symlink_referent() {
                // upstream lchowns the link itself; unreachable on Windows
                continue;
            }
            // a traversal link resolving onto a filesystem/namespace root
            // carries the root identity through the link (upstream
            // FTSENT_IS_DIRECTORY failsafe, probed P12) — refuse with the
            // encountered path and skip.
            if link_target_is_root(ctx, &p) {
                for line in preserve_root_refusal_lines(ctx, "chown", &child_display) {
                    let _ = writeln!(st.io.stderr, "{line}");
                }
                st.failed = true;
                continue;
            }
            st.process_file(&child_display, &p, spec);
            let follows_dir = deref.bit == BitMode::Logical
                && std::fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false);
            if follows_dir {
                walk_chown(ctx, st, &child_display, &p, spec, deref, visited);
            }
            continue;
        }
        if ft.is_dir() {
            walk_chown(ctx, st, &child_display, &p, spec, deref, visited);
        } else {
            st.process_file(&child_display, &p, spec);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(args: &[&str], sc: &ScratchCtx) -> (u32, String, String) {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(|s| s.into()).collect();
        let r = chown_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn numeric_and_empty_are_validated_noops() {
        let sc = ScratchCtx::new("chown");
        std::fs::write(sc.path("f"), "x").unwrap();
        assert_eq!(run(&["1234:5678", "f"], &sc).0, 0);
        assert_eq!(run(&["", "f"], &sc).0, 0);
        assert_eq!(run(&["0", "f"], &sc).0, 0);
        assert_eq!(run(&["0:0", "f"], &sc).0, 0);
        assert_eq!(run(&[":0", "f"], &sc).0, 0);
        assert_eq!(run(&[":", "f"], &sc).0, 0);
        assert_eq!(run(&["99999:99999", "f"], &sc).0, 0);
    }

    #[test]
    fn missing_file_and_operand() {
        let sc = ScratchCtx::new("chown2");
        let (r, _, e) = run(&["1234", "missing"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("cannot access 'missing'"));
        let (r, _, e) = run(&["1234"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("missing operand after '1234'"));
        let (r, _, e) = run(&[], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("missing operand"));
        // missing file continues to later operands
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, _, e) = run(&["1234", "missing", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("cannot access"));
        assert!(run(&["1234", "f"], &sc).0 == 0);
    }

    #[test]
    fn validation_order_and_wording() {
        let sc = ScratchCtx::new("chown3");
        std::fs::write(sc.path("f"), "x").unwrap();
        // user checked before group (GNU verified)
        let (r, _, e) = run(&["nosuchu:nosuchg", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("invalid user: 'nosuchu:nosuchg'"));
        let (r, _, e) = run(&[":nosuchgroup", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("invalid group: ':nosuchgroup'"));
        // two colons -> invalid GROUP with the whole spec, bare, no Try
        // line (probed f6)
        let (r, _, e) = run(&["a:b:c", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("invalid group: 'a:b:c'"), "{e}");
        assert!(!e.contains("Try 'chown --help'"));
        // alphanumeric garbage -> invalid user (GNU verified 1234x)
        let (r, _, e) = run(&["1234x", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("invalid user: '1234x'"));
        // trailing colon numeric -> invalid spec (GNU verified 1234:)
        let (r, _, e) = run(&["1234:", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("invalid spec: '1234:'"));
        // dot form: GNU tries the whole word as a login name FIRST, so a
        // failed dot retry keeps that error. `1001.` -> invalid user
        // (probed 9.4; the retry's invalid-spec is discarded).
        let (r, _, e) = run(&["1001.", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("invalid user: '1001.'"), "{e}");
        let (r, _, e) = run(&["nosuchu.nosuchg", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("invalid user: 'nosuchu.nosuchg'"), "{e}");
        // an invalid spec never touches the file
        // (validated above; the file remains unchanged)
    }

    #[test]
    fn bare_colon_and_empty_are_bare_noops() {
        let sc = ScratchCtx::new("chown4");
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, out, _) = run(&["-v", ":", "f"], &sc);
        assert_eq!(r, 0);
        assert!(out.contains("ownership of 'f' retained"));
        assert!(!out.contains("retained as"));
        let (r, out, _) = run(&["-v", "", "f"], &sc);
        assert_eq!(r, 0);
        assert!(out.contains("ownership of 'f' retained"));
        assert!(!out.contains("retained as"));
    }

    #[test]
    fn named_owner_resolves_and_self_change_succeeds() {
        let sc = ScratchCtx::new("chown5");
        std::fs::write(sc.path("f"), "x").unwrap();
        // current owner of a fresh temp file is this user; find its name
        let path = sc.path("f");
        let (owner, _) = get_owner_group(&path).expect("security info");
        let my_name = lookup_sid_name(owner.as_ref().unwrap()).expect("account name");
        let bare = my_name.rsplit('\\').next().unwrap().to_string();
        // chown to SELF must succeed like GNU chown $USER (rc 0)
        let (r, _, e) = run(&[bare.as_str(), "f"], &sc);
        assert_eq!(r, 0, "stderr: {e}");
        // -v: already owner -> retained (GNU: chown $USER on own file)
        let (r, out, _) = run(&["-v", bare.as_str(), "f"], &sc);
        assert_eq!(r, 0);
        assert!(out.contains("retained as"), "out: {out}");
        // a resolvable name validates (Administrators exists on all Windows)
        assert!(lookup_account("Administrators").is_some());
        // changing owner to ANOTHER account is attempted for real and
        // expected to fail unprivileged; either outcome must map to the
        // GNU-shaped diagnostic without touching anything outside temp.
        let (r, _, e) = run(&["Administrators", "f"], &sc);
        if r == 1 {
            assert!(e.contains("changing ownership of 'f'"));
            assert!(!e.is_empty());
        }
        // (r == 0 would mean a privileged test host took ownership of the
        // temp file; that is a valid OS decision, not a rubash gap.)
    }

    #[test]
    fn group_change_on_owned_file() {
        let sc = ScratchCtx::new("chown6");
        std::fs::write(sc.path("f"), "x").unwrap();
        let path = sc.path("f");
        let before = get_owner_group(&path).expect("security info").1;
        // :group named form — real SetNamedSecurityInfoW path. As the file
        // owner we hold implicit WRITE_OWNER, so this succeeds unprivileged;
        // if the host denies it the GNU error mapping must be exact.
        let (r, _, e) = run(&[":Users", "f"], &sc);
        if r == 0 {
            let after = get_owner_group(&path).expect("security info").1;
            assert_ne!(before, after, "group must actually change on success");
        } else {
            assert!(e.contains("changing group of 'f'"));
            assert!(e.contains("Operation not permitted"));
        }
        // group-only -v wording keeps the ownership noun (chown.c:342-345)
        let (r, out, _) = run(&["-v", ":Users", "f"], &sc);
        assert_eq!(r, 0);
        assert!(
            out.contains("changed ownership of 'f'") || out.contains("ownership of 'f' retained"),
            "out: {out}"
        );
    }

    #[test]
    fn from_filter() {
        let sc = ScratchCtx::new("chown7");
        std::fs::write(sc.path("f"), "x").unwrap();
        let path = sc.path("f");
        let (owner, _) = get_owner_group(&path).expect("security info");
        let my_name = lookup_sid_name(owner.as_ref().unwrap()).expect("name");
        let bare = my_name.rsplit('\\').next().unwrap().to_string();
        // from=self -> match -> change to self -> retained rc 0
        let (r, _, _) = run(&["--from", bare.as_str(), "1234", "f"], &sc);
        assert_eq!(r, 0);
        // from=other named account -> no match -> silent skip, rc 0. The
        // "other" name is picked against the actual owner (#1608): elevated
        // hosts (e.g. the CI runner) create files owned by the Administrators
        // group, so a hardcoded 'Administrators' would MATCH and -v would
        // print instead of skipping.
        let other = if bare.eq_ignore_ascii_case("Administrators") {
            "Users"
        } else {
            "Administrators"
        };
        let (r, out, _) = run(&["-v", "--from", other, "1234", "f"], &sc);
        assert_eq!(r, 0);
        // GNU prints the retained line even when --from skips the change
        // (probe `--from=:daemon -v root f` -> "retained as root").
        assert!(out.contains("ownership of 'f' retained"), "out: {out}");
        // numeric from-parts cannot match on Windows (documented)
        let (r, out, _) = run(&["-v", "--from", "0", "1234", "f"], &sc);
        assert_eq!(r, 0);
        assert!(out.contains("ownership of 'f' retained"), "out: {out}");
    }

    #[test]
    fn reference_forms() {
        let sc = ScratchCtx::new("chown8");
        std::fs::write(sc.path("f"), "x").unwrap();
        std::fs::write(sc.path("rf"), "x").unwrap();
        // reference applies owner+group of rf to f
        let (r, _, e) = run(&["--reference=rf", "f"], &sc);
        assert_eq!(r, 0, "stderr: {e}");
        // missing reference file
        let (r, _, e) = run(&["--reference=nonexist", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("failed to get attributes of 'nonexist'"));
        // with --reference, positional specs are FILE operands (GNU verified)
        let (r, _, e) = run(&["root", "--reference=rf", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("cannot access 'root'"));
    }

    #[test]
    fn recursive_and_quiet() {
        let sc = ScratchCtx::new("chown9");
        std::fs::create_dir_all(sc.path("sub/deep")).unwrap();
        std::fs::write(sc.path("sub/aa"), "x").unwrap();
        // numeric spec is a no-op success through the whole tree
        assert_eq!(run(&["-R", "1234", "sub"], &sc).0, 0);
        // -f suppresses the missing-file diagnostic but keeps rc
        let (r, _, e) = run(&["-f", "1234", "missing"], &sc);
        assert_eq!(r, 1);
        assert!(e.is_empty());
    }

    #[test]
    fn preserve_root() {
        // GNU 9.4: refusal is opt-in (bool preserve_root = false in
        // chown.c/chgrp.c main), last flag wins, and non-"/" spellings get
        // the "(same as '/')" suffix (M1/M2/P-cells). The sandbox shell
        // root is the namespace "/" and walks by default like GNU.
        let mut sc = ScratchCtx::new("chown-root");
        sc.env.set("__RUBASH_SHELL_ROOT", &sc.dir.to_string_lossy());
        std::fs::write(sc.path("f"), "x").unwrap();
        // default: GNU walks "/" (M1 B3)
        assert_eq!(run(&["-R", "1234", "."], &sc).0, 0);
        // read-only sentinel: the refused pass must not touch attributes
        std::fs::write(sc.path("sentinel"), "s").unwrap();
        let mut perms = std::fs::metadata(sc.path("sentinel"))
            .unwrap()
            .permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(sc.path("sentinel"), perms).unwrap();
        // explicit --preserve-root refuses (suffix form, probed P4)
        let (r, _, e) = run(&["-R", "--preserve-root", "1234", "."], &sc);
        assert_eq!(r, 1);
        assert!(
            std::fs::metadata(sc.path("sentinel"))
                .unwrap()
                .permissions()
                .readonly(),
            "refused pass cleared the read-only sentinel"
        );
        assert!(
            e.contains("chown: it is dangerous to operate recursively on '.' (same as '/')"),
            "{e}"
        );
        assert!(e.contains("chown: use --no-preserve-root to override this failsafe"));
        // last flag wins (P15/P16)
        assert_eq!(
            run(
                &["-R", "--preserve-root", "--no-preserve-root", "1234", "."],
                &sc
            )
            .0,
            0
        );
        // recursion-scoped: non-recursive is GNU E2 (no refusal)
        assert_eq!(run(&["1234", "."], &sc).0, 0);
        // native-root safety floor: flag-independent (A1 adjudication).
        // "/" with the namespace configured maps onto the sandbox and is
        // floor-exempt (it walked above); native volume roots refuse.
        for op in ["C:\\", "/e/.."] {
            let (r, _, e) = run(&["-R", "1234", op], &sc);
            assert_eq!(r, 1, "floor {op}");
            assert!(e.contains("it is dangerous to operate recursively on"));
        }
        // the -R --dereference combo error: bare wording, no Try line
        // (probed O5), and -h resets it (probed e10/f9)
        let (r, _, e) = run(&["-R", "--dereference", "1234", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("chown: -R --dereference requires either -H or -L"));
        assert!(!e.contains("Try 'chown --help'"));
        assert_eq!(run(&["--dereference", "-h", "-R", "1234", "f"], &sc).0, 0);
        // --no-d is an unambiguous --no-dereference abbreviation (probed f4;
        // the old invented long table made it ambiguous)
        assert_eq!(run(&["--no-d", "-v", "1234", "f"], &sc).0, 0);
        // -H/-L imply dereference: -RH --dereference is accepted (probed G6)
        assert_eq!(run(&["-RH", "--dereference", "1234", "f"], &sc).0, 0);
    }

    #[test]
    fn dot_spec_alias_and_warning() {
        // probed O15/O16/O17/O18/f11: `owner.group` applies as owner:group
        // with `chown: warning: '.' should be ':': '<spec>'` on stderr;
        // a second dot is an invalid user; a colon keeps the dot literal.
        let sc = ScratchCtx::new("chown-dot");
        std::fs::write(sc.path("f"), "x").unwrap();
        let (r, out, e) = run(&["-v", "0.0", "f"], &sc);
        assert_eq!(r, 0, "{e}");
        assert!(
            e.contains("chown: warning: '.' should be ':': '0.0'"),
            "{e}"
        );
        assert!(!out.is_empty()); // retained/change line still printed
                                  // numeric spec is a no-op here, so -v prints the retained line in
                                  // the ownership shape (dot form shows owner:group wording)
        assert!(out.contains("ownership of 'f' retained as"), "{out}");
        // invalid user keeps the whole spec, no Try line (probed f11)
        let (r, _, e) = run(&["1.1.2", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("chown: invalid user: '1.1.2'"), "{e}");
        assert!(!e.contains("Try 'chown --help'"));
        // colon present: the dot stays in the owner name (probed O17)
        let (r, _, e) = run(&["1.1:0", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("chown: invalid user: '1.1:0'"), "{e}");
        // multi-colon spec is an invalid GROUP with the whole spec
        // (probed f6), bare, no Try line
        let (r, _, e) = run(&["1:1:2", "f"], &sc);
        assert_eq!(r, 1);
        assert!(e.contains("chown: invalid group: '1:1:2'"), "{e}");
        assert!(!e.contains("Try 'chown --help'"));
        // group-only retained wording uses the ownership noun in 9.4
        // (probe `chown -v :root f` -> "ownership of 'f' retained as
        // root:root"); chown.c:342-345 forces the ownership noun for a
        // group-only spec.
        let (r, out, _) = run(&["-v", ":5678", "f"], &sc);
        assert_eq!(r, 0);
        assert!(out.contains("ownership of 'f' retained as"), "{out}");
        assert!(!out.contains("group of 'f' retained"), "{out}");
    }

    #[test]
    fn split_spec_cases() {
        assert_eq!(split_spec("").unwrap(), (String::new(), None));
        assert_eq!(split_spec("root").unwrap(), ("root".into(), None));
        assert_eq!(
            split_spec("root:adm").unwrap(),
            ("root".into(), Some("adm".into()))
        );
        assert_eq!(
            split_spec(":adm").unwrap(),
            (String::new(), Some("adm".into()))
        );
        assert_eq!(
            split_spec("root:").unwrap(),
            ("root".into(), Some(String::new()))
        );
        assert!(split_spec("a:b:c").is_none());
    }
}
