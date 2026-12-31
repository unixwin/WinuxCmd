//! Non-Windows volume probes for df. Keep the Linux ABI local to the
//! targets where we know it. Other targets have no queryable volumes yet.

use super::Volume;
use std::path::Path;

pub(super) struct Mount {
    root: String,
    fstype: String,
    remote: bool,
}

fn parse_mount(line: &str) -> Option<Mount> {
    let mut fields = line.split_ascii_whitespace();
    let source = fields.next()?;
    // procfs escapes whitespace and backslashes in mount names. Decode
    // backslashes last so a literal backslash followed by digits survives.
    let root = fields
        .next()?
        .replace(r"\040", " ")
        .replace(r"\011", "\t")
        .replace(r"\012", "\n")
        .replace(r"\134", "\\");
    Some(Mount {
        root,
        fstype: fields.next()?.to_owned(),
        remote: source.contains(':') || source.starts_with("//"),
    })
}

fn mounts() -> Vec<Mount> {
    let table = std::fs::read("/proc/self/mounts").unwrap_or_default();
    table
        .split(|&b| b == b'\n')
        .filter_map(|line| parse_mount(std::str::from_utf8(line).ok()?))
        .collect()
}

pub(super) fn local_volumes() -> Vec<Volume> {
    mounts().iter().filter_map(volume_stats).collect()
}

pub(super) fn mount_of(abs: &str) -> Option<Mount> {
    containing_mount(Path::new(abs), mounts())
}

fn containing_mount(path: &Path, mounts: Vec<Mount>) -> Option<Mount> {
    // Compare path components so /var does not match /various.
    mounts
        .into_iter()
        .filter(|m| path.starts_with(&m.root))
        .max_by_key(|m| m.root.len())
}

#[cfg(all(target_os = "linux", target_env = "gnu", target_pointer_width = "64"))]
pub(super) fn volume_stats(mount: &Mount) -> Option<Volume> {
    use std::ffi::{c_char, CString};

    // Linux glibc LP64 <sys/statvfs.h>. Counts are in f_frsize units.
    #[repr(C)]
    #[derive(Default)]
    struct Statvfs {
        bsize: u64,
        frsize: u64,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        files: u64,
        ffree: u64,
        favail: u64,
        fsid: u64,
        flag: u64,
        namemax: u64,
        reserved: [u32; 6],
    }
    extern "C" {
        fn statvfs(path: *const c_char, buf: *mut Statvfs) -> i32;
    }

    let root = CString::new(mount.root.as_str()).ok()?;
    let mut stats = Statvfs::default();
    // SAFETY: the NUL-terminated path and writable statvfs buffer are
    // live for the call. No fields are read if the query fails.
    if unsafe { statvfs(root.as_ptr(), &mut stats) } != 0 {
        return None;
    }
    Some(Volume {
        root: mount.root.clone(),
        fstype: mount.fstype.clone(),
        total: stats.blocks.saturating_mul(stats.frsize),
        free: stats.bfree.saturating_mul(stats.frsize),
        available: stats.bavail.saturating_mul(stats.frsize),
        remote: mount.remote,
    })
}

#[cfg(not(all(target_os = "linux", target_env = "gnu", target_pointer_width = "64")))]
pub(super) fn volume_stats(_mount: &Mount) -> Option<Volume> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_names_decode_proc_escapes_once() {
        let m = parse_mount(r"host:/data /my\040dir/\134040 nfs rw 0 0").unwrap();
        assert_eq!(m.root, r"/my dir/\040");
        assert_eq!(m.fstype, "nfs");
        assert!(m.remote);
    }

    #[test]
    fn longest_mount_must_end_at_a_component_boundary() {
        let mounts = ["/srv/data", "/srv", "/"]
            .map(|root| parse_mount(&format!("dev {root} ext4 rw 0 0")).unwrap());
        let m = containing_mount(Path::new("/srv/database/db"), mounts.into()).unwrap();
        assert_eq!(m.root, "/srv");
    }
}
