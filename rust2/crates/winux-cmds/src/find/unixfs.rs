//! Unix filesystem adapter for the find walker's wide paths and FILETIME records.
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

pub const FILE_ATTRIBUTE_READONLY: u32 = 1;
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 4;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const FILE_ATTRIBUTE_DEVICE: u32 = 0x40;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
pub const FIFO: u32 = 0x800;

#[derive(Debug, Clone)]
pub struct HandleInfo {
    pub attrs: u32,
    pub tag: u32,
    pub size: u64,
    pub nlink: u64,
    pub ino: u64,
    pub dev: u32,
    pub btime: i64,
    pub atime: i64,
    pub mtime: i64,
    pub ctime: i64,
    pub alloc: u64,
    pub wname: Vec<u16>,
}

pub type FindData = HandleInfo;

fn path(wide: &[u16]) -> PathBuf {
    PathBuf::from(String::from_utf16_lossy(wide))
}

fn error(e: io::Error) -> u32 {
    e.raw_os_error().unwrap_or(5) as u32
}

pub fn reason(code: u32) -> String {
    let message = io::Error::from_raw_os_error(code as i32).to_string();
    message
        .split(" (os error ")
        .next()
        .unwrap_or(&message)
        .to_owned()
}

fn ticks(sec: i64, nsec: i64) -> i64 {
    (sec + 11_644_473_600) * 10_000_000 + nsec / 100
}

fn record(p: &Path, follow: bool) -> Result<HandleInfo, u32> {
    let m = if follow {
        p.metadata()
    } else {
        p.symlink_metadata()
    }
    .map_err(error)?;
    let ty = m.file_type();
    let mut attrs = if ty.is_dir() {
        FILE_ATTRIBUTE_DIRECTORY
    } else if ty.is_symlink() {
        FILE_ATTRIBUTE_REPARSE_POINT
    } else if ty.is_char_device() {
        FILE_ATTRIBUTE_DEVICE
    } else if ty.is_fifo() {
        FIFO
    } else {
        0
    };
    if m.permissions().readonly() {
        attrs |= FILE_ATTRIBUTE_READONLY;
    }
    let ctime = ticks(m.ctime(), m.ctime_nsec());
    let btime = m
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|t| ticks(t.as_secs() as i64, t.subsec_nanos().into()))
        .unwrap_or(ctime);
    // Reject unrepresentable names. A lossy conversion could direct -delete
    // at a different file containing a literal replacement character.
    let name = p.file_name().unwrap_or_default().to_str().ok_or(84u32)?;
    Ok(HandleInfo {
        attrs,
        tag: u32::from(ty.is_symlink()),
        size: m.len(),
        nlink: m.nlink(),
        ino: m.ino(),
        dev: m.dev() as u32,
        btime,
        atime: ticks(m.atime(), m.atime_nsec()),
        mtime: ticks(m.mtime(), m.mtime_nsec()),
        ctime,
        alloc: m.blocks() * 512,
        wname: name.encode_utf16().collect(),
    })
}

pub struct DirIter(fs::ReadDir);

impl DirIter {
    pub fn open(dir: &[u16]) -> Result<Self, u32> {
        fs::read_dir(path(dir)).map(Self).map_err(error)
    }
}

impl Iterator for DirIter {
    type Item = Result<FindData, u32>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0
            .next()
            .map(|entry| record(&entry.map_err(error)?.path(), false))
    }
}

pub fn find_one(native: &[u16]) -> Result<FindData, u32> {
    record(&path(native), false)
}

pub fn handle_info(native: &[u16], follow: bool) -> Result<HandleInfo, u32> {
    record(&path(native), follow)
}

pub fn attributes(native: &[u16]) -> Option<u32> {
    find_one(native).ok().map(|d| d.attrs)
}

pub fn is_link_tag(tag: u32) -> bool {
    tag == 1
}

fn accessible(native: &[u16], mode: i32) -> bool {
    unsafe extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    let Ok(name) = CString::new(String::from_utf16_lossy(native)) else {
        return false;
    };
    // SAFETY: a live, NUL-terminated path and R_OK or W_OK.
    unsafe { access(name.as_ptr(), mode) == 0 }
}

pub fn readable(native: &[u16], _dir: bool) -> bool {
    accessible(native, 4)
}

pub fn writable(native: &[u16], _dir: bool, _attrs: u32) -> bool {
    accessible(native, 2)
}

pub fn fs_type(native: &[u16]) -> String {
    crate::df::linux::fs_type(&path(native)).unwrap_or_default()
}

pub fn io_block_size(native: &[u16]) -> u64 {
    path(native).metadata().map(|m| m.blksize()).unwrap_or(512)
}

pub fn owner_group(native: &[u16]) -> Option<(Vec<u8>, Vec<u8>)> {
    let m = path(native).symlink_metadata().ok()?;
    // Prefix the cache keys so equal user and group IDs stay distinct.
    Some((
        format!("u{}", m.uid()).into_bytes(),
        format!("g{}", m.gid()).into_bytes(),
    ))
}

pub fn sid_account(key: &[u8]) -> (u64, Option<String>) {
    let Some((kind, id)) = key.split_first() else {
        return (0, None);
    };
    let id = String::from_utf8_lossy(id);
    let db = if *kind == b'u' {
        "/etc/passwd"
    } else {
        "/etc/group"
    };
    let name = fs::read_to_string(db).ok().and_then(|text| {
        text.lines().find_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            (fields.nth(1)? == id).then(|| name.to_owned())
        })
    });
    (id.parse().unwrap_or_default(), name)
}

pub fn delete(native: &[u16], is_dir: bool) -> Result<(), u32> {
    let p = path(native);
    if is_dir {
        fs::remove_dir(p)
    } else {
        fs::remove_file(p)
    }
    .map_err(error)
}
