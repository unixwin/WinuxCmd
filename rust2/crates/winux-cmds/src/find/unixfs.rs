//! Native Linux filesystem operations for the shared find expression evaluator.
//! Keep a directory descriptor live for the entire walk of that directory.
//! Child lookups (including deletion) are relative to this stable directory,
//! not a pathname that could have been replaced during traversal.
pub use super::fsdata::{FindData, HandleInfo};
use std::ffi::{CString, OsStr};
use std::fs::{self, File, Metadata};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub const FILE_ATTRIBUTE_DIRECTORY: u32 = libc::S_IFDIR;
pub const FILE_ATTRIBUTE_DEVICE: u32 = libc::S_IFCHR;

pub fn path(w: &[u16]) -> PathBuf {
    // Inputs are valid UTF-16 encoded from valid UTF-8 argv / readdir names.
    PathBuf::from(String::from_utf16(w).expect("native path encoding"))
}

fn err(e: io::Error) -> u32 {
    e.raw_os_error().unwrap_or(libc::EIO) as u32
}

fn from_meta(m: Metadata) -> HandleInfo {
    let ticks = |s: i64, ns: i64| {
        (i128::from(s) * 10_000_000 + i128::from(ns) / 100 + 116_444_736_000_000_000).clamp(
            i128::from(i64::MIN) + 116_444_736_000_000_000,
            i128::from(i64::MAX),
        ) as i64
    };
    let btime = m
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| ticks(d.as_secs() as i64, d.subsec_nanos() as i64));
    HandleInfo {
        attrs: m.mode(),
        tag: 0,
        size: m.len(),
        nlink: m.nlink(),
        ino: m.ino(),
        dev: m.dev() as u32,
        btime,
        atime: ticks(m.atime(), m.atime_nsec()),
        mtime: ticks(m.mtime(), m.mtime_nsec()),
        ctime: ticks(m.ctime(), m.ctime_nsec()),
        alloc: m.blocks().saturating_mul(512),
    }
}

pub fn handle_info(w: &[u16], follow: bool) -> Result<HandleInfo, u32> {
    let p = path(w);
    if follow {
        fs::metadata(p)
    } else {
        fs::symlink_metadata(p)
    }
    .map(from_meta)
    .map_err(err)
}

fn row(p: &Path, name: &OsStr) -> Result<FindData, u32> {
    // Lossy re-encoding could target a different file in -delete / -exec.
    let wname = name
        .to_str()
        .ok_or(libc::EILSEQ as u32)?
        .encode_utf16()
        .collect();
    let m = from_meta(fs::symlink_metadata(p).map_err(err)?);
    Ok(FindData {
        attrs: m.attrs,
        btime: m.btime,
        atime: m.atime,
        mtime: m.mtime,
        size: m.size,
        tag: 0,
        wname,
    })
}

pub fn find_one(w: &[u16]) -> Result<FindData, u32> {
    let p = path(w);
    row(&p, p.file_name().unwrap_or_default())
}

pub fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

pub struct DirIter {
    anchor: File,
    entries: fs::ReadDir,
}
impl DirIter {
    pub fn open(w: &[u16]) -> Result<Self, u32> {
        Self::open_follow(w, true)
    }
    pub fn open_follow(w: &[u16], follow: bool) -> Result<Self, u32> {
        let flags = libc::O_DIRECTORY | if follow { 0 } else { libc::O_NOFOLLOW };
        let anchor = File::options()
            .read(true)
            .custom_flags(flags)
            .open(path(w))
            .map_err(err)?;
        let entries = fs::read_dir(fd_path(&anchor)).map_err(err)?;
        Ok(Self { anchor, entries })
    }
    pub fn child_path(&self, name: &str) -> Vec<u16> {
        fd_path(&self.anchor)
            .join(name)
            .to_str()
            .expect("validated name")
            .encode_utf16()
            .collect()
    }
}
pub enum WalkError {
    Directory(u32),
    Child(std::ffi::OsString, u32),
}
impl Iterator for DirIter {
    type Item = Result<FindData, WalkError>;
    fn next(&mut self) -> Option<Self::Item> {
        Some(
            self.entries
                .next()?
                .map_err(|e| WalkError::Directory(err(e)))
                .and_then(|entry| {
                    let name = entry.file_name();
                    row(&entry.path(), &name).map_err(|e| WalkError::Child(name, e))
                }),
        )
    }
}

pub fn attributes(w: &[u16]) -> Option<u32> {
    fs::symlink_metadata(path(w)).ok().map(|m| m.mode())
}
fn access(w: &[u16], mode: i32) -> bool {
    let Ok(p) = CString::new(path(w).as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a live NUL-terminated pathname; ask for effective credentials.
    unsafe { libc::faccessat(libc::AT_FDCWD, p.as_ptr(), mode, libc::AT_EACCESS) == 0 }
}
pub fn readable(w: &[u16], _: bool) -> bool {
    access(w, libc::R_OK)
}
pub fn writable(w: &[u16], _: bool, _: u32) -> bool {
    access(w, libc::W_OK)
}
pub fn executable(w: &[u16]) -> bool {
    access(w, libc::X_OK)
}
pub fn fs_type(w: &[u16]) -> String {
    crate::df::unix::filesystem_type(&path(w)).unwrap_or_default()
}
pub fn io_block_size(w: &[u16]) -> u64 {
    fs::symlink_metadata(path(w))
        .map(|m| m.blksize())
        .unwrap_or(4096)
}
pub fn delete(w: &[u16], dir: bool) -> Result<(), u32> {
    if dir {
        fs::remove_dir(path(w))
    } else {
        fs::remove_file(path(w))
    }
    .map_err(err)
}
pub fn reason(code: u32) -> String {
    let msg = io::Error::from_raw_os_error(code as i32).to_string();
    msg.split_once(" (os error ")
        .map(|(s, _)| s.to_owned())
        .unwrap_or(msg)
}

// The walk's account cache accepts opaque byte keys. Tag uid and gid so
// identical numeric IDs do not collide. Resolve names via thread-safe NSS.
pub fn owner_group(w: &[u16], follow: bool) -> Option<(Vec<u8>, Vec<u8>)> {
    let p = path(w);
    let m = if follow {
        fs::metadata(p)
    } else {
        fs::symlink_metadata(p)
    }
    .ok()?;
    let key = |tag, id: u32| {
        let mut out = vec![tag];
        out.extend_from_slice(&id.to_ne_bytes());
        out
    };
    Some((key(b'u', m.uid()), key(b'g', m.gid())))
}
pub fn sid_account(key: &[u8]) -> (u64, Option<String>) {
    let id = u32::from_ne_bytes(key[1..].try_into().expect("account id"));
    let mut buf = vec![0u8; 1024];
    loop {
        // SAFETY: *_r initialize record/result on success; the copied
        // account name lives in buf until it has been converted.
        let (rc, name) = unsafe {
            if key[0] == b'u' {
                let mut rec = std::mem::MaybeUninit::<libc::passwd>::uninit();
                let mut result = std::ptr::null_mut();
                let rc = libc::getpwuid_r(
                    id,
                    rec.as_mut_ptr(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    &mut result,
                );
                (
                    rc,
                    if rc == 0 && !result.is_null() {
                        (*result).pw_name
                    } else {
                        std::ptr::null_mut()
                    },
                )
            } else {
                let mut rec = std::mem::MaybeUninit::<libc::group>::uninit();
                let mut result = std::ptr::null_mut();
                let rc = libc::getgrgid_r(
                    id,
                    rec.as_mut_ptr(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    &mut result,
                );
                (
                    rc,
                    if rc == 0 && !result.is_null() {
                        (*result).gr_name
                    } else {
                        std::ptr::null_mut()
                    },
                )
            }
        };
        if rc == libc::ERANGE && buf.len() < 1024 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        let name = if name.is_null() {
            None
        } else {
            // SAFETY: successful result checked above and buf is still live.
            Some(
                unsafe { std::ffi::CStr::from_ptr(name) }
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        return (u64::from(id), name);
    }
}
