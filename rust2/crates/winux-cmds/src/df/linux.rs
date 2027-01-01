//! Linux mount table and space accounting for df.
use super::Volume;
use std::ffi::CString;
use std::path::Path;

struct Mount {
    root: String,
    source: String,
    fstype: String,
}

fn unescape(field: &str) -> String {
    field
        .replace(r"\040", " ")
        .replace(r"\011", "\t")
        .replace(r"\012", "\n")
        .replace(r"\134", "\\")
}

fn mounts() -> Vec<Mount> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (fields, fs) = line.split_once(" - ")?;
            let mut fs = fs.split_ascii_whitespace();
            Some(Mount {
                root: unescape(fields.split_ascii_whitespace().nth(4)?),
                fstype: fs.next()?.to_owned(),
                source: unescape(fs.next()?),
            })
        })
        .collect()
}

fn containing(path: &Path) -> Option<Mount> {
    mounts()
        .into_iter()
        .filter(|m| path.starts_with(&m.root))
        .max_by_key(|m| m.root.len())
}

pub(crate) fn fs_type(path: &Path) -> Option<String> {
    containing(path).map(|m| m.fstype)
}

fn volume(m: Mount) -> Option<Volume> {
    // Linux statvfs with 64-bit block counters. The remaining inode counts,
    // flags and reserved fields are not used by the volume renderer.
    #[repr(C)]
    #[derive(Default)]
    struct StatVfs {
        bsize: usize,
        frsize: usize,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        rest: [u64; 12],
    }
    unsafe extern "C" {
        #[cfg_attr(
            all(target_pointer_width = "32", target_env = "gnu"),
            link_name = "statvfs64"
        )]
        fn statvfs(path: *const std::ffi::c_char, buf: *mut StatVfs) -> i32;
    }
    let path = CString::new(m.root.as_bytes()).ok()?;
    let mut stat = StatVfs::default();
    // SAFETY: path is NUL-terminated, stat is aligned and has space for
    // the complete Linux statvfs result.
    if unsafe { statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let unit = stat.frsize as u64;
    Some(Volume {
        root: m.root,
        source: m.source,
        remote: matches!(
            m.fstype.as_str(),
            "nfs" | "nfs4" | "cifs" | "smb3" | "fuse.sshfs"
        ),
        fstype: m.fstype,
        total: stat.blocks.saturating_mul(unit),
        free: stat.bfree.saturating_mul(unit),
        available: stat.bavail.saturating_mul(unit),
    })
}

pub(super) fn volume_stats(path: &str) -> Option<Volume> {
    volume(containing(Path::new(path))?)
}

pub(super) fn local_volumes() -> Vec<Volume> {
    mounts().into_iter().filter_map(volume).collect()
}
