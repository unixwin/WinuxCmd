//! Unix adapters for consumers of the existing FileMeta and DWORD interfaces.

use super::{FileMeta, FileTime};
use std::fs::{self, FileTimes, Metadata};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use winux_core::Ctx;

// Callers match these codes as well as passing them to win32_reason.
// A raw errno is not a DWORD (e.g. Linux EACCES is 13, not 5).
pub(crate) fn error_code(err: io::Error) -> u32 {
    match err.kind() {
        ErrorKind::NotFound => 2,
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => 5,
        ErrorKind::AlreadyExists => 80,
        ErrorKind::NotADirectory => 267,
        ErrorKind::DirectoryNotEmpty => 145,
        ErrorKind::InvalidFilename => 206,
        ErrorKind::CrossesDevices => 17,
        ErrorKind::StorageFull => 112,
        ErrorKind::Unsupported => 50,
        // ErrorKind::FilesystemLoop is unstable. ELOOP on Linux.
        #[cfg(target_os = "linux")]
        _ if err.raw_os_error() == Some(40) => 1921,
        _ => 87, // ERROR_INVALID_PARAMETER
    }
}

pub(crate) fn metadata(path: &Path, follow: bool) -> Result<Metadata, u32> {
    if follow {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    }
    .map_err(error_code)
}

pub(crate) fn snapshot(m: &Metadata) -> FileMeta {
    let btime = m
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| FileTime::from_epoch(d.as_secs() as i64, d.subsec_nanos()))
        .unwrap_or_default();
    FileMeta {
        is_symlink: m.is_symlink(),
        is_dir: m.is_dir(),
        size: m.len(),
        links: m.nlink(),
        volume_serial: m.dev() as u32,
        index: m.ino(),
        atime: FileTime::from_epoch(m.atime(), m.atime_nsec() as u32),
        mtime: FileTime::from_epoch(m.mtime(), m.mtime_nsec() as u32),
        ctime: FileTime::from_epoch(m.ctime(), m.ctime_nsec() as u32),
        btime,
        read_only: m.permissions().readonly(),
        character_device: m.file_type().is_char_device(),
        unix_mode: m.mode(),
    }
}

pub fn file_meta(ctx: &Ctx, operand: &str, lstat: bool) -> Result<FileMeta, u32> {
    // Resolve the same operand that cpio opens, including an empty path.
    let path = match operand {
        "/dev/null" | "/dev/tty" => Path::new(operand).to_owned(),
        _ if operand.eq_ignore_ascii_case("NUL") => "/dev/null".into(),
        _ => crate::fsutil::resolve(ctx, operand),
    };
    metadata(&path, !lstat).map(|m| snapshot(&m))
}

pub fn hard_link(ctx: &Ctx, existing: &str, link: &str) -> Result<(), u32> {
    use crate::fsutil::resolve;
    fs::hard_link(resolve(ctx, existing), resolve(ctx, link)).map_err(error_code)
}

fn system_time(ft: FileTime) -> SystemTime {
    let (sec, ticks) = ft.to_epoch();
    let base = if sec < 0 {
        UNIX_EPOCH - Duration::from_secs(sec.unsigned_abs())
    } else {
        UNIX_EPOCH + Duration::from_secs(sec as u64)
    };
    base + Duration::from_nanos(ticks as u64 * 100)
}

pub(crate) fn set_times(
    path: &Path,
    atime: Option<FileTime>,
    mtime: Option<FileTime>,
) -> Result<(), u32> {
    let mut times = FileTimes::new();
    if let Some(t) = atime {
        times = times.set_accessed(system_time(t));
    }
    if let Some(t) = mtime {
        times = times.set_modified(system_time(t));
    }
    fs::set_times(path, times).map_err(error_code)
}

pub fn set_file_times(
    ctx: &Ctx,
    operand: &str,
    ctime: Option<FileTime>,
    atime: Option<FileTime>,
    mtime: Option<FileTime>,
    _is_dir_hint: bool,
    no_dereference: bool,
) -> Result<(), u32> {
    // Never follow a link when the caller requested a link-only update.
    if no_dereference || ctime.is_some() {
        return Err(50);
    }
    set_times(&crate::fsutil::resolve(ctx, operand), atime, mtime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::ScratchCtx;

    #[test]
    fn metadata_follows_only_when_requested() {
        let sc = ScratchCtx::new("unix-meta");
        let ctx = sc.ctx();
        fs::write(sc.path("file"), b"data").unwrap();
        hard_link(&ctx, "file", "alias").unwrap();
        std::os::unix::fs::symlink("alias", sc.path("link")).unwrap();

        let link = file_meta(&ctx, "link", true).unwrap();
        assert!(link.is_symlink);
        assert_eq!(link.size, 5);
        let target = file_meta(&ctx, "link", false).unwrap();
        assert!(!target.is_symlink);
        assert_eq!(target.size, 4);
        assert_eq!(target.links, 2);
        assert_eq!(target.index, file_meta(&ctx, "file", true).unwrap().index);
        assert_ne!(target.index, link.index);

        fs::remove_file(sc.path("alias")).unwrap();
        assert!(file_meta(&ctx, "link", true).unwrap().is_symlink);
        assert_eq!(file_meta(&ctx, "link", false).err(), Some(2));
        assert_eq!(file_meta(&ctx, "", true).err(), Some(2));
        assert_eq!(file_meta(&ctx, "file/child", false).err(), Some(267));
        assert_eq!(error_code(ErrorKind::PermissionDenied.into()), 5);
    }
}
