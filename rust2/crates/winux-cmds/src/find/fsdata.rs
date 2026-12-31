//! Snapshot fields shared by the directory walker and both host backends.

/// One directory record (or the record of a single path).
#[derive(Clone, Debug, Default)]
pub struct FindData {
    pub attrs: u32,
    pub btime: i64,
    pub atime: i64,
    pub mtime: i64,
    pub size: u64,
    pub tag: u32,
    pub wname: Vec<u16>,
}

/// Everything one handle open reports.
#[derive(Clone, Debug, Default)]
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
}
