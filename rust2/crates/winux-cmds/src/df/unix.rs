//! Use mountinfo for mount points (including bind mounts) and statvfs for usage.
use super::Volume;
use std::{ffi::CString, path::Path};

struct Mount {
    root: String,
    source: String,
    fstype: String,
}

fn mounts() -> Vec<Mount> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (mount, fs) = line.split_once(" - ")?;
            let root = mount.split_ascii_whitespace().nth(4)?;
            let root = root
                .replace(r"\040", " ")
                .replace(r"\011", "\t")
                .replace(r"\012", "\n")
                .replace(r"\134", r"\");
            let mut fs = fs.split_ascii_whitespace();
            let fstype = fs.next()?.to_owned();
            let source = fs.next()?.to_owned();
            Some(Mount {
                root,
                fstype,
                source,
            })
        })
        .collect()
}

fn stats(m: Mount) -> Option<Volume> {
    let p = CString::new(m.root.as_bytes()).ok()?;
    let mut buf = std::mem::MaybeUninit::uninit();
    // SAFETY: NUL-terminated path and a writable statvfs object initialized on success.
    let stat = unsafe {
        if libc::statvfs(p.as_ptr(), buf.as_mut_ptr()) != 0 {
            return None;
        }
        buf.assume_init()
    };
    let bytes = |n: libc::fsblkcnt_t| (n as u64).saturating_mul(stat.f_frsize as u64);
    let remote = matches!(
        m.fstype.as_str(),
        "nfs" | "nfs4" | "cifs" | "smb3" | "9p" | "fuse.sshfs"
    );
    Some(Volume {
        root: m.root,
        fstype: m.fstype,
        source: m.source,
        remote,
        total: bytes(stat.f_blocks),
        free: bytes(stat.f_bfree),
        available: bytes(stat.f_bavail),
    })
}

pub(super) fn local_volumes() -> Vec<Volume> {
    mounts().into_iter().filter_map(stats).collect()
}

pub(super) fn mount_of(abs: &str) -> Option<String> {
    let path = std::fs::canonicalize(abs).ok()?;
    mounts()
        .into_iter()
        .filter(|m| path.starts_with(Path::new(&m.root)))
        .max_by_key(|m| m.root.len())
        .map(|m| m.root)
}

pub(crate) fn filesystem_type(path: &Path) -> Option<String> {
    let path = std::fs::canonicalize(path).ok()?;
    mounts().into_iter().filter(|m| path.starts_with(&m.root))
        .max_by_key(|m| m.root.len()).map(|m| m.fstype)
}

pub(super) fn volume_stats(root: &str) -> Option<Volume> {
    mounts()
        .into_iter()
        .rev()
        .find(|m| m.root == root)
        .and_then(stats)
}
