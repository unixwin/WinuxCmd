//! Native Unix implementation of the cp filesystem interface. Keep the
//! command's existing attribute masks, link tags and diagnostic codes.
use super::*;
use crate::fs_win::{self, unix::error_code, FileTime};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use winux_core::Ctx;

// Unix opens traverse symlinks in the kernel. Do not normalize away "..",
// rewrite separators, or turn a long path into a Windows verbatim path.
pub fn expand_lx(_ctx: &Ctx, path: &str) -> String {
    path.to_owned()
}

pub use expand_lx as expand_for_follow;
pub use expand_lx as expand_lx_parent;

pub fn lx_target(_path: &str) -> Option<String> {
    None
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// The caller translates /dev/null and discard destinations to NUL.
fn native(path: &str) -> &str {
    if path == "NUL" {
        "/dev/null"
    } else {
        path
    }
}

fn record(m: &fs::Metadata) -> (DWORD, DWORD, u64) {
    let mut attrs = 0;
    let mut tag = 0;
    if m.is_symlink() {
        attrs |= FILE_ATTRIBUTE_REPARSE_POINT;
        tag = IO_REPARSE_TAG_SYMLINK;
    } else if m.is_dir() {
        attrs |= FILE_ATTRIBUTE_DIRECTORY;
    } else if m.file_type().is_char_device() || m.file_type().is_block_device() {
        attrs |= FILE_ATTRIBUTE_DEVICE;
    }
    if m.permissions().readonly() {
        attrs |= FILE_ATTRIBUTE_READONLY;
    }
    if attrs == 0 {
        attrs = FILE_ATTRIBUTE_NORMAL;
    }
    (attrs, tag, m.len())
}

pub fn attributes(path: &str) -> Option<DWORD> {
    find_record(path).ok().map(|r| r.0)
}

pub fn find_record(path: &str) -> Result<(DWORD, DWORD, u64), DWORD> {
    fs::symlink_metadata(native(path))
        .map(|m| record(&m))
        .map_err(error_code)
}

pub fn meta(path: &str, follow: bool) -> Result<Meta, DWORD> {
    let m = fs_win::unix::metadata(native(path).as_ref(), follow)?;
    let (attrs, tag, size) = record(&m);
    let info = fs_win::unix::snapshot(&m);
    Ok(Meta {
        attrs,
        tag,
        size,
        links: info.links as u32,
        dev: info.volume_serial,
        ino: info.index,
        btime: info.btime.as_u64() as i64,
        atime: info.atime.as_u64() as i64,
        mtime: info.mtime.as_u64() as i64,
        ctime: info.ctime.as_u64() as i64,
    })
}

pub fn read_dir(dir: &str) -> Result<Vec<(String, DWORD, DWORD, u64)>, DWORD> {
    fs::read_dir(dir)
        .map_err(error_code)?
        .map(|entry| {
            let entry = entry.map_err(error_code)?;
            let m = entry.metadata().map_err(error_code)?;
            let (attrs, tag, size) = record(&m);
            // A lossy replacement might select a different file when reopened.
            let name = entry.file_name().into_string().map_err(|_| 87u32)?;
            Ok((name, attrs, tag, size))
        })
        .collect()
}

pub fn link_target(path: &str) -> Result<(String, bool), DWORD> {
    let target = fs::read_link(path).map_err(error_code)?;
    let text = target.into_os_string().into_string().map_err(|_| 87u32)?;
    Ok((text, std::path::Path::new(path).is_dir()))
}

pub fn create_symlink(link: &str, target: &str, _dir: bool) -> Result<(), DWORD> {
    std::os::unix::fs::symlink(target, link).map_err(error_code)
}

pub fn create_junction(link: &str, target: &str) -> Result<(), DWORD> {
    create_symlink(link, target, true)
}

pub fn delete(path: &str, is_dir: bool) -> Result<(), DWORD> {
    if is_dir {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
    .map_err(error_code)
}

pub fn ensure_dir(path: &str) -> Result<(), DWORD> {
    match fs::create_dir(path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists && std::path::Path::new(path).is_dir() => {
            Ok(())
        }
        result => result.map_err(error_code),
    }
}

pub fn rename(from: &str, to: &str) -> Result<(), DWORD> {
    fs::rename(from, to).map_err(error_code)
}

// mv's atomic no-replace probe cannot be implemented with std::fs::rename.
pub fn rename_noreplace(_from: &str, _to: &str) -> Result<(), DWORD> {
    Err(50)
}

pub fn set_read_only(path: &str, read_only: bool) -> Result<(), DWORD> {
    let mut perms = fs::metadata(path).map_err(error_code)?.permissions();
    let mode = perms.mode();
    // set_readonly(false) would grant group and world write access.
    perms.set_mode(if read_only {
        mode & !0o222
    } else {
        mode | 0o200
    });
    fs::set_permissions(path, perms).map_err(error_code)
}

pub fn set_times(path: &str, _b: i64, a: i64, m: i64) -> Result<(), DWORD> {
    fs_win::unix::set_times(
        path.as_ref(),
        Some(FileTime::from_u64(a as u64)),
        Some(FileTime::from_u64(m as u64)),
    )
}

pub fn hard_link(existing: &str, link: &str) -> Result<(), DWORD> {
    fs::hard_link(existing, link).map_err(error_code)
}

pub fn open_read(path: &str) -> Result<File, DWORD> {
    File::open(native(path)).map_err(error_code)
}

pub fn open_write(path: &str) -> Result<File, DWORD> {
    File::create(native(path)).map_err(error_code)
}

pub fn read_chunk(f: &mut File, buf: &mut [u8]) -> Result<usize, DWORD> {
    f.read(buf).map_err(error_code)
}

pub fn write_all(f: &mut File, buf: &[u8]) -> Result<(), DWORD> {
    f.write_all(buf).map_err(error_code)
}

pub fn reason(err: DWORD) -> &'static str {
    match err {
        112 => crate::fsutil::reason(&ErrorKind::StorageFull.into()),
        145 => crate::fsutil::reason(&ErrorKind::DirectoryNotEmpty.into()),
        _ => fs_win::win32_reason(err),
    }
}
