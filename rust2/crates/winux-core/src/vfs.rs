//! Virtual filesystem seam carried by [`Ctx`](crate::Ctx)
//! (unixwin/WinuxCmd#1900).
//!
//! A migrated command performs every filesystem operation through
//! `ctx.vfs`, a [`Vfs`] trait object, the same way its streams go through
//! [`Io`](crate::Io) and its environment through
//! [`EnvSource`](crate::EnvSource). Two implementations ship here:
//!
//! * [`HostVfs`] ([`HOST_VFS`]) — the default every `Ctx` constructor
//!   installs. A zero-sized forwarder: each method is the one `std::fs`
//!   call the command made before the seam existed, so the host pays one
//!   indirect call per operation and nothing else — no allocation, no
//!   lock, no path rewriting, no extra syscall. Opened files come back as
//!   the boxed `std::fs::File` the operand helpers already boxed.
//! * [`MemVfs`] — an in-memory tree of files, directories and symlinks for
//!   diskless execution: unit tests that never touch the disk, and hosts
//!   that run commands in-process against a sandboxed namespace on any
//!   platform.
//!
//! **Layering.** The VFS sits *below* operand resolution. A command still
//! resolves its operand through the shell-namespace dialect
//! ([`crate::path`], `winux-cmds::fsutil::resolve`) and hands the native
//! path it produced to the VFS. The dialect's own attribute probes (the
//! #1052 trailing-separator rule and the `.exe` leaf retry) go through
//! [`Vfs::probe_dir`], so resolving an operand against a [`MemVfs`] never
//! stats the host disk either.
//!
//! **Host-only objects.** Part of what a Windows host offers has no place
//! in the portable model: the #1038 named-pipe FIFO bridge, the DOS device
//! names (`NUL`, `CON`, ...) and the full Windows value model of
//! `winux-cmds::fs_win` (reparse tags, FILETIMEs, account SIDs). Code that
//! reaches for them asks [`Vfs::is_host`] first; only [`HostVfs`] answers
//! `true`, so inside a sandbox those objects simply do not exist. The
//! synthesized `/dev/{zero,random,urandom,full}` devices live in process
//! and keep working under any VFS.
//!
//! **Threading** follows the rest of the shape contract: the trait has no
//! `Send`/`Sync` bound and every call runs on the caller's thread.
//! [`MemVfs`] is nevertheless `Send + Sync`, so one tree can back several
//! runs.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

// ---------------------------------------------------------------------------
// Value types
// ---------------------------------------------------------------------------

/// What a path names. The variants are mutually exclusive, exactly like
/// the `std::fs::FileType` predicates (a link is a link even when it
/// points at a directory).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileType {
    File,
    Dir,
    Symlink,
    /// Exists, but is none of the above (a Unix device, fifo or socket).
    Other,
}

impl FileType {
    pub fn is_file(self) -> bool {
        self == FileType::File
    }

    pub fn is_dir(self) -> bool {
        self == FileType::Dir
    }

    pub fn is_symlink(self) -> bool {
        self == FileType::Symlink
    }
}

impl From<std::fs::FileType> for FileType {
    fn from(t: std::fs::FileType) -> Self {
        if t.is_symlink() {
            FileType::Symlink
        } else if t.is_dir() {
            FileType::Dir
        } else if t.is_file() {
            FileType::File
        } else {
            FileType::Other
        }
    }
}

/// Metadata snapshot of one path: the portable subset the commands read.
/// `std::fs::Metadata` has no public constructor, so a VFS needs its own
/// value type; the accessors mirror std's, which keeps migrating a
/// `std::fs::metadata(p)` call site mechanical.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    file_type: FileType,
    len: u64,
    readonly: bool,
    modified: Option<SystemTime>,
    accessed: Option<SystemTime>,
    created: Option<SystemTime>,
}

#[allow(clippy::len_without_is_empty)] // mirrors std::fs::Metadata
impl Metadata {
    /// A writable record of `len` bytes without timestamps.
    pub fn new(file_type: FileType, len: u64) -> Self {
        Metadata {
            file_type,
            len,
            readonly: false,
            modified: None,
            accessed: None,
            created: None,
        }
    }

    pub fn with_readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub fn with_times(
        mut self,
        modified: Option<SystemTime>,
        accessed: Option<SystemTime>,
        created: Option<SystemTime>,
    ) -> Self {
        self.modified = modified;
        self.accessed = accessed;
        self.created = created;
        self
    }

    pub fn file_type(&self) -> FileType {
        self.file_type
    }

    pub fn is_file(&self) -> bool {
        self.file_type.is_file()
    }

    pub fn is_dir(&self) -> bool {
        self.file_type.is_dir()
    }

    pub fn is_symlink(&self) -> bool {
        self.file_type.is_symlink()
    }

    /// Size in bytes (a link reports the length of its stored target).
    pub fn len(&self) -> u64 {
        self.len
    }

    /// The read-only flag — the Windows image of a missing owner-write bit.
    pub fn readonly(&self) -> bool {
        self.readonly
    }

    pub fn modified(&self) -> io::Result<SystemTime> {
        self.modified.ok_or_else(|| kind(ErrorKind::Unsupported))
    }

    pub fn accessed(&self) -> io::Result<SystemTime> {
        self.accessed.ok_or_else(|| kind(ErrorKind::Unsupported))
    }

    pub fn created(&self) -> io::Result<SystemTime> {
        self.created.ok_or_else(|| kind(ErrorKind::Unsupported))
    }
}

impl From<std::fs::Metadata> for Metadata {
    /// Field copies only: std already fetched every value in the one
    /// metadata syscall, so the conversion adds no IO.
    fn from(m: std::fs::Metadata) -> Self {
        Metadata {
            file_type: m.file_type().into(),
            len: m.len(),
            readonly: m.permissions().readonly(),
            modified: m.modified().ok(),
            accessed: m.accessed().ok(),
            created: m.created().ok(),
        }
    }
}

/// One directory entry: its name (never `.`/`..`) and what it names,
/// without following a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    name: OsString,
    file_type: FileType,
}

impl DirEntry {
    pub fn new(name: impl Into<OsString>, file_type: FileType) -> Self {
        DirEntry {
            name: name.into(),
            file_type,
        }
    }

    pub fn file_name(&self) -> &OsStr {
        &self.name
    }

    pub fn file_type(&self) -> FileType {
        self.file_type
    }
}

/// The streaming entry iterator [`Vfs::read_dir`] returns.
pub type ReadDir<'a> = Box<dyn Iterator<Item = io::Result<DirEntry>> + 'a>;

/// Flags for [`Vfs::open`] with `std::fs::OpenOptions` semantics,
/// including its validation (see [`OpenOptions::validate`]). A by-value
/// builder: `OpenOptions::new().write(true).create(true).truncate(true)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenOptions {
    pub read: bool,
    pub write: bool,
    /// Implies write access; every write lands at the end.
    pub append: bool,
    pub truncate: bool,
    pub create: bool,
    pub create_new: bool,
}

impl OpenOptions {
    pub const fn new() -> Self {
        OpenOptions {
            read: false,
            write: false,
            append: false,
            truncate: false,
            create: false,
            create_new: false,
        }
    }

    pub const fn read(mut self, on: bool) -> Self {
        self.read = on;
        self
    }

    pub const fn write(mut self, on: bool) -> Self {
        self.write = on;
        self
    }

    pub const fn append(mut self, on: bool) -> Self {
        self.append = on;
        self
    }

    pub const fn truncate(mut self, on: bool) -> Self {
        self.truncate = on;
        self
    }

    pub const fn create(mut self, on: bool) -> Self {
        self.create = on;
        self
    }

    pub const fn create_new(mut self, on: bool) -> Self {
        self.create_new = on;
        self
    }

    /// Whether the handle may write (`write` or `append`).
    pub const fn writes(self) -> bool {
        self.write || self.append
    }

    /// The `std::fs::OpenOptions` carrying the same flags (what
    /// [`HostVfs`] opens with, so std performs the validation there).
    pub fn to_std(self) -> std::fs::OpenOptions {
        let mut o = std::fs::OpenOptions::new();
        o.read(self.read)
            .write(self.write)
            .append(self.append)
            .truncate(self.truncate)
            .create(self.create)
            .create_new(self.create_new);
        o
    }

    /// std's flag validation, for implementations that do not open
    /// through std: no access mode at all, `create`/`truncate` without
    /// write access, and `truncate` with `append` are `InvalidInput`.
    pub fn validate(self) -> io::Result<()> {
        let writes = self.writes();
        if !self.read && !writes {
            return Err(kind(ErrorKind::InvalidInput));
        }
        if !writes && (self.truncate || self.create || self.create_new) {
            return Err(kind(ErrorKind::InvalidInput));
        }
        if self.append && self.truncate && !self.create_new {
            return Err(kind(ErrorKind::InvalidInput));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The traits
// ---------------------------------------------------------------------------

/// An open file: a byte stream plus the two descriptor-level queries
/// (`fstat`, `ftruncate`). `std::fs::File` is the host implementation.
pub trait VfsFile: Read + Write + Seek {
    fn metadata(&self) -> io::Result<Metadata>;
    fn set_len(&self, size: u64) -> io::Result<()>;
}

impl VfsFile for std::fs::File {
    fn metadata(&self) -> io::Result<Metadata> {
        std::fs::File::metadata(self).map(Metadata::from)
    }

    fn set_len(&self, size: u64) -> io::Result<()> {
        std::fs::File::set_len(self, size)
    }
}

/// The filesystem a command operates on (see the module docs).
///
/// Paths are native paths *after* operand resolution: absolute in
/// practice (anchored at `ctx.cwd`), possibly in the `\\?\` literal
/// spelling the operand boundary emits. Errors carry the
/// `std::io::ErrorKind` whose POSIX meaning the commands translate into
/// GNU's strerror text (`NotFound`, `AlreadyExists`, `NotADirectory`,
/// `IsADirectory`, `DirectoryNotEmpty`, `PermissionDenied`,
/// `InvalidInput`).
///
/// The surface grows with the commands that migrate onto it; the
/// required methods carry no host defaults on purpose — an implementation
/// that forgot one must fail to compile, never fall through to the disk.
pub trait Vfs {
    /// Open `path` (`open(2)`); a final link is followed.
    fn open(&self, path: &Path, opts: OpenOptions) -> io::Result<Box<dyn VfsFile>>;

    /// `stat(2)`: what `path` resolves to, links followed.
    fn metadata(&self, path: &Path) -> io::Result<Metadata>;

    /// `lstat(2)`: `path` itself, a final link not followed.
    fn symlink_metadata(&self, path: &Path) -> io::Result<Metadata>;

    /// The entries of the directory `path` resolves to.
    fn read_dir(&self, path: &Path) -> io::Result<ReadDir<'_>>;

    /// The target stored in the link `path` (`readlink(2)`).
    fn read_link(&self, path: &Path) -> io::Result<PathBuf>;

    /// The absolute spelling of `path` with every link resolved
    /// (`realpath(3)`); `path` must exist.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;

    /// `mkdir(2)`: the parent must exist; any existing entry (a dangling
    /// link included) is `AlreadyExists`.
    fn create_dir(&self, path: &Path) -> io::Result<()>;

    /// `unlink(2)`: remove a file or a link; a directory is an error.
    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// `rmdir(2)`: remove an empty directory.
    fn remove_dir(&self, path: &Path) -> io::Result<()>;

    /// `rename(2)`: an existing destination is replaced (a file by a
    /// file, an empty directory by a directory).
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Persist the read-only flag — how the Windows pilot stores a
    /// missing owner-write bit (`winux-cmds::modemap`).
    fn set_readonly(&self, path: &Path, readonly: bool) -> io::Result<()>;

    /// The attribute probe the operand dialect runs while it resolves a
    /// spelling (the #1052 trailing-separator rule, the `.exe` leaf
    /// retry): `None` when nothing exists at `path`, otherwise whether it
    /// is a directory — a link counts when it resolves to one, as a
    /// Windows directory link carries the directory attribute and a POSIX
    /// trailing slash resolves through the link.
    fn probe_dir(&self, path: &Path) -> Option<bool> {
        let own = self.symlink_metadata(path).ok()?;
        Some(own.is_dir() || (own.is_symlink() && self.metadata(path).is_ok_and(|m| m.is_dir())))
    }

    /// Whether paths given to this filesystem are real host paths, so
    /// host objects outside the portable model (the #1038 FIFO bridge,
    /// DOS devices, the `fs_win` Windows value model) may be addressed
    /// directly. Only [`HostVfs`] answers `true`; for every other
    /// filesystem those objects do not exist.
    fn is_host(&self) -> bool {
        false
    }

    /// Open `path` for reading.
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn VfsFile>> {
        self.open(path, OpenOptions::new().read(true))
    }

    /// The whole content of `path` (`std::fs::read`).
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut file = self.open_read(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Create or truncate `path` and write `contents` (`std::fs::write`).
    fn write(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        self.open(
            path,
            OpenOptions::new().write(true).create(true).truncate(true),
        )?
        .write_all(contents)
    }

    /// Whether `path` resolves to anything (`Path::exists`).
    fn exists(&self, path: &Path) -> bool {
        self.metadata(path).is_ok()
    }

    /// `mkdir -p` (`std::fs::create_dir_all`): create every missing
    /// ancestor; an existing directory is success.
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        match self.create_dir(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) if self.metadata(path).is_ok_and(|m| m.is_dir()) => return Ok(()),
            Err(e) => return Err(e),
        }
        match path.parent() {
            Some(parent) => self.create_dir_all(parent)?,
            None => return Err(kind(ErrorKind::NotFound)),
        }
        match self.create_dir(path) {
            Ok(()) => Ok(()),
            Err(_) if self.metadata(path).is_ok_and(|m| m.is_dir()) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

// ---------------------------------------------------------------------------
// HostVfs
// ---------------------------------------------------------------------------

/// The host filesystem, forwarded call-for-call to `std::fs` (see the
/// module docs for the zero-overhead contract).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostVfs;

/// The VFS every [`Ctx`](crate::Ctx) constructor installs.
pub static HOST_VFS: HostVfs = HostVfs;

impl Vfs for HostVfs {
    fn open(&self, path: &Path, opts: OpenOptions) -> io::Result<Box<dyn VfsFile>> {
        Ok(Box::new(opts.to_std().open(path)?))
    }

    fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        std::fs::metadata(path).map(Metadata::from)
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<Metadata> {
        std::fs::symlink_metadata(path).map(Metadata::from)
    }

    fn read_dir(&self, path: &Path) -> io::Result<ReadDir<'_>> {
        let entries = std::fs::read_dir(path)?;
        // The entry type comes from the directory scan itself (Windows
        // find data, Unix d_type): no per-entry stat.
        Ok(Box::new(entries.map(|entry| {
            let entry = entry?;
            Ok(DirEntry::new(entry.file_name(), entry.file_type()?.into()))
        })))
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::read_link(path)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    /// Compare first: an unchanged flag costs no attribute write.
    fn set_readonly(&self, path: &Path, readonly: bool) -> io::Result<()> {
        let mut perms = std::fs::symlink_metadata(path)?.permissions();
        if perms.readonly() != readonly {
            perms.set_readonly(readonly);
            std::fs::set_permissions(path, perms)?;
        }
        Ok(())
    }

    /// The dialect's Win32 attribute probe (`GetFileAttributesW`, device
    /// names answered verbatim), exactly as the dialect ran it before the
    /// seam; builds without the probe report nothing, as they always did.
    fn probe_dir(&self, path: &Path) -> Option<bool> {
        let attrs = crate::path::imp::attributes(&path.to_string_lossy())?;
        Some(crate::path::imp::attributes_are_directory(Some(attrs)))
    }

    fn is_host(&self) -> bool {
        true
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn write(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        std::fs::write(path, contents)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }
}

// ---------------------------------------------------------------------------
// MemVfs
// ---------------------------------------------------------------------------

/// Link-resolution budget (POSIX MAXSYMLINKS, the `fs_win` figure).
const MAX_SYMLINK_HOPS: u32 = 40;

/// An in-memory filesystem for diskless execution.
///
/// Semantics are POSIX unless noted:
/// * **Roots.** The POSIX root `/`, every drive (`C:`, letter
///   case-folded) and every UNC share (`\\server\share`) is its own tree.
///   A root always exists (an untouched one is an empty directory), so a
///   context may pick any absolute cwd. A relative path hangs off `/` — a
///   sandbox has no process cwd to anchor it — and the empty path is
///   `NotFound` (GNU: `open("")` is ENOENT).
/// * **Spellings.** `/` and `\` both separate; the `\\?\` and `\\?\UNC\`
///   literal prefixes the operand boundary emits are understood. `.` and
///   `..` in a given path fold lexically before lookup, the way Win32
///   normalizes a path; `..` inside a link target resolves against the
///   link's own directory.
/// * **Names** are case-sensitive Unicode strings (a non-UTF-8 name is
///   converted lossily).
/// * **Trailing separator.** A spelling ending in a separator demands a
///   directory: `file/` is `NotADirectory`, creating `missing/` as a file
///   is `IsADirectory`, and a link before the separator is followed.
/// * **Directories** do not open as files: `IsADirectory`, the shape
///   Windows reports (the commands recover GNU's wording either way).
/// * **Files are shared inodes**: an open handle keeps its bytes across a
///   rename or unlink of the name.
/// * **Read-only** refuses write opens and truncation; it does not refuse
///   unlink (POSIX: that is the directory's permission).
/// * **No devices**: DOS device names and the FIFO bridge are host
///   objects (see [`Vfs::is_host`]).
#[derive(Default)]
pub struct MemVfs {
    tree: Mutex<Tree>,
}

impl MemVfs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a link at `link` storing `target` verbatim (`symlink(2)`);
    /// the target need not exist. A setup helper: no migrated command
    /// creates links yet, so the trait does not carry the operation.
    pub fn symlink(&self, target: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
        let p = parse(link.as_ref())?;
        let mut tree = self.tree();
        match tree.locate(&p.root, &p.comps, false)? {
            Found::Node(..) => Err(kind(ErrorKind::AlreadyExists)),
            Found::Missing(root, parent, name) => {
                let dir = tree.dir_mut(&root, &parent)?;
                dir.entries.insert(
                    name,
                    Node::Symlink {
                        target: target.as_ref().to_path_buf(),
                        modified: SystemTime::now(),
                    },
                );
                dir.modified = SystemTime::now();
                Ok(())
            }
        }
    }

    fn tree(&self) -> MutexGuard<'_, Tree> {
        lock(&self.tree)
    }
}

impl Vfs for MemVfs {
    fn open(&self, path: &Path, opts: OpenOptions) -> io::Result<Box<dyn VfsFile>> {
        opts.validate()?;
        let p = parse(path)?;
        let mut tree = self.tree();
        let data = match tree.locate(&p.root, &p.comps, true)? {
            Found::Node(root, comps) => {
                if opts.create_new {
                    return Err(kind(ErrorKind::AlreadyExists));
                }
                let file = match tree.node(&root, &comps)? {
                    NodeRef::File(file) if !p.dir_only => Arc::clone(file),
                    NodeRef::File(_) => return Err(kind(ErrorKind::NotADirectory)),
                    NodeRef::Dir(_) => return Err(kind(ErrorKind::IsADirectory)),
                    // locate() followed every link it could; a link left
                    // standing here would be a resolution bug.
                    NodeRef::Symlink(..) => return Err(kind(ErrorKind::InvalidInput)),
                };
                {
                    let mut data = lock(&file);
                    if opts.writes() && data.readonly {
                        return Err(kind(ErrorKind::PermissionDenied));
                    }
                    if opts.truncate {
                        data.bytes.clear();
                        data.modified = SystemTime::now();
                    }
                }
                file
            }
            Found::Missing(root, parent, name) => {
                if !(opts.create || opts.create_new) {
                    return Err(not_found());
                }
                if p.dir_only {
                    return Err(kind(ErrorKind::IsADirectory));
                }
                let file = Arc::new(Mutex::new(FileData::new()));
                let dir = tree.dir_mut(&root, &parent)?;
                dir.entries.insert(name, Node::File(Arc::clone(&file)));
                dir.modified = SystemTime::now();
                file
            }
        };
        Ok(Box::new(MemFile {
            data,
            pos: 0,
            read: opts.read,
            write: opts.writes(),
            append: opts.append,
        }))
    }

    fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        let p = parse(path)?;
        let tree = self.tree();
        let (root, comps) = tree.existing(&p, true)?;
        tree.metadata_of(&root, &comps)
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<Metadata> {
        let p = parse(path)?;
        let tree = self.tree();
        let (root, comps) = tree.existing(&p, false)?;
        tree.metadata_of(&root, &comps)
    }

    fn read_dir(&self, path: &Path) -> io::Result<ReadDir<'_>> {
        let p = parse(path)?;
        let tree = self.tree();
        let (root, comps) = tree.existing(&p, true)?;
        let NodeRef::Dir(dir) = tree.node(&root, &comps)? else {
            return Err(kind(ErrorKind::NotADirectory));
        };
        // A snapshot: the tree lock is not held across the iteration.
        let entries: Vec<io::Result<DirEntry>> = dir
            .entries
            .iter()
            .map(|(name, node)| Ok(DirEntry::new(name, node.file_type())))
            .collect();
        Ok(Box::new(entries.into_iter()))
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        let p = parse(path)?;
        let tree = self.tree();
        let (root, comps) = tree.existing(&p, false)?;
        match tree.node(&root, &comps)? {
            NodeRef::Symlink(target, _) => Ok(target.to_path_buf()),
            _ => Err(kind(ErrorKind::InvalidInput)),
        }
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        let p = parse(path)?;
        let tree = self.tree();
        let (root, comps) = tree.existing(&p, true)?;
        Ok(render(&root, &comps))
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        let p = parse(path)?;
        let mut tree = self.tree();
        match tree.locate(&p.root, &p.comps, false)? {
            Found::Node(..) => Err(kind(ErrorKind::AlreadyExists)),
            Found::Missing(root, parent, name) => {
                let dir = tree.dir_mut(&root, &parent)?;
                dir.entries.insert(name, Node::Dir(Dir::new()));
                dir.modified = SystemTime::now();
                Ok(())
            }
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let p = parse(path)?;
        let mut tree = self.tree();
        let (root, comps) = tree.found(&p, false)?;
        let Some((name, parent)) = comps.split_last() else {
            return Err(kind(ErrorKind::IsADirectory));
        };
        let dir = tree.dir_mut(&root, parent)?;
        match dir.entries.get(name) {
            Some(Node::Dir(_)) => Err(kind(ErrorKind::IsADirectory)),
            Some(_) if p.dir_only => Err(kind(ErrorKind::NotADirectory)),
            Some(_) => {
                dir.entries.remove(name);
                dir.modified = SystemTime::now();
                Ok(())
            }
            None => Err(not_found()),
        }
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        let p = parse(path)?;
        let mut tree = self.tree();
        let (root, comps) = tree.found(&p, false)?;
        let Some((name, parent)) = comps.split_last() else {
            // a root is never removable (GNU: EBUSY)
            return Err(kind(ErrorKind::PermissionDenied));
        };
        let dir = tree.dir_mut(&root, parent)?;
        match dir.entries.get(name) {
            Some(Node::Dir(d)) if !d.entries.is_empty() => Err(kind(ErrorKind::DirectoryNotEmpty)),
            Some(Node::Dir(_)) => {
                dir.entries.remove(name);
                dir.modified = SystemTime::now();
                Ok(())
            }
            Some(_) => Err(kind(ErrorKind::NotADirectory)),
            None => Err(not_found()),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let pf = parse(from)?;
        let pt = parse(to)?;
        let mut tree = self.tree();
        let (froot, fcomps) = tree.found(&pf, false)?;
        let Some((fname, fparent)) = fcomps.split_last() else {
            return Err(kind(ErrorKind::PermissionDenied));
        };
        let (troot, tparent, tname) = match tree.locate(&pt.root, &pt.comps, false)? {
            Found::Node(root, comps) => match comps.split_last() {
                Some((name, parent)) => (root, parent.to_vec(), name.clone()),
                None => return Err(kind(ErrorKind::PermissionDenied)),
            },
            Found::Missing(root, parent, name) => (root, parent, name),
        };
        if froot == troot && fparent == tparent.as_slice() && *fname == tname {
            return Ok(()); // same entry: rename(2) is a no-op
        }
        let from_is_dir = matches!(
            tree.dir(&froot, fparent)?.entries.get(fname),
            Some(Node::Dir(_))
        );
        if (pf.dir_only || pt.dir_only) && !from_is_dir {
            return Err(kind(ErrorKind::NotADirectory));
        }
        // a directory cannot move below itself
        if from_is_dir && froot == troot && tparent.starts_with(&fcomps) {
            return Err(kind(ErrorKind::InvalidInput));
        }
        match tree.dir(&troot, &tparent)?.entries.get(&tname) {
            None => {}
            Some(Node::Dir(existing)) => {
                if !from_is_dir {
                    return Err(kind(ErrorKind::IsADirectory));
                }
                if !existing.entries.is_empty() {
                    return Err(kind(ErrorKind::DirectoryNotEmpty));
                }
            }
            Some(_) if from_is_dir => return Err(kind(ErrorKind::NotADirectory)),
            Some(_) => {}
        }
        let node = tree
            .dir_mut(&froot, fparent)?
            .entries
            .remove(fname)
            .ok_or_else(not_found)?;
        let dest = tree.dir_mut(&troot, &tparent)?;
        dest.entries.insert(tname, node);
        dest.modified = SystemTime::now();
        Ok(())
    }

    fn set_readonly(&self, path: &Path, readonly: bool) -> io::Result<()> {
        let p = parse(path)?;
        let mut tree = self.tree();
        let (root, comps) = tree.existing(&p, true)?;
        match comps.split_last() {
            None => tree.root_mut(&root).readonly = readonly,
            Some((name, parent)) => match tree.dir_mut(&root, parent)?.entries.get_mut(name) {
                Some(Node::Dir(dir)) => dir.readonly = readonly,
                Some(Node::File(file)) => lock(file).readonly = readonly,
                Some(Node::Symlink { .. }) | None => return Err(not_found()),
            },
        }
        Ok(())
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        let p = parse(path)?;
        let mut tree = self.tree();
        let mut root = p.root.clone();
        let mut done: Vec<String> = Vec::new();
        for (i, comp) in p.comps.iter().enumerate() {
            let mut next = done.clone();
            next.push(comp.clone());
            match tree.locate(&root, &next, true)? {
                Found::Node(r, comps) => {
                    if !matches!(tree.node(&r, &comps)?, NodeRef::Dir(_)) {
                        // std: the leaf exists as a non-directory is
                        // EEXIST, an ancestor that is one is ENOTDIR
                        return Err(kind(if i + 1 == p.comps.len() {
                            ErrorKind::AlreadyExists
                        } else {
                            ErrorKind::NotADirectory
                        }));
                    }
                    root = r;
                    done = comps;
                }
                Found::Missing(r, parent, name) => {
                    let dir = tree.dir_mut(&r, &parent)?;
                    dir.entries.insert(name.clone(), Node::Dir(Dir::new()));
                    dir.modified = SystemTime::now();
                    root = r;
                    done = parent;
                    done.push(name);
                }
            }
        }
        Ok(())
    }
}

/// The tree behind [`MemVfs`]: one directory per root key.
#[derive(Default)]
struct Tree {
    roots: BTreeMap<String, Dir>,
}

struct Dir {
    entries: BTreeMap<String, Node>,
    readonly: bool,
    modified: SystemTime,
}

impl Dir {
    fn new() -> Self {
        Dir {
            entries: BTreeMap::new(),
            readonly: false,
            modified: SystemTime::now(),
        }
    }
}

/// What an untouched root reads as.
static EMPTY_ROOT: Dir = Dir {
    entries: BTreeMap::new(),
    readonly: false,
    modified: SystemTime::UNIX_EPOCH,
};

enum Node {
    /// Shared with every open handle (the inode).
    File(Arc<Mutex<FileData>>),
    Dir(Dir),
    Symlink {
        target: PathBuf,
        modified: SystemTime,
    },
}

impl Node {
    fn file_type(&self) -> FileType {
        match self {
            Node::File(_) => FileType::File,
            Node::Dir(_) => FileType::Dir,
            Node::Symlink { .. } => FileType::Symlink,
        }
    }
}

/// A borrowed view of one node (a root is a directory without a `Node`).
enum NodeRef<'a> {
    File(&'a Arc<Mutex<FileData>>),
    Dir(&'a Dir),
    Symlink(&'a Path, SystemTime),
}

struct FileData {
    bytes: Vec<u8>,
    readonly: bool,
    modified: SystemTime,
}

impl FileData {
    fn new() -> Self {
        FileData {
            bytes: Vec::new(),
            readonly: false,
            modified: SystemTime::now(),
        }
    }

    fn metadata(&self) -> Metadata {
        let t = Some(self.modified);
        Metadata::new(FileType::File, self.bytes.len() as u64)
            .with_readonly(self.readonly)
            .with_times(t, t, t)
    }
}

/// Outcome of a path walk.
enum Found {
    /// The path names an existing node: (root, canonical components).
    Node(String, Vec<String>),
    /// Everything but the last component resolved to a directory; the
    /// last one does not exist there: (root, parent components, name).
    Missing(String, Vec<String>, String),
}

impl Tree {
    fn root(&self, root: &str) -> &Dir {
        self.roots.get(root).unwrap_or(&EMPTY_ROOT)
    }

    fn root_mut(&mut self, root: &str) -> &mut Dir {
        self.roots.entry(root.to_string()).or_insert_with(Dir::new)
    }

    /// The directory at canonical `comps` (no links among them).
    fn dir(&self, root: &str, comps: &[String]) -> io::Result<&Dir> {
        let mut dir = self.root(root);
        for comp in comps {
            dir = match dir.entries.get(comp) {
                Some(Node::Dir(d)) => d,
                Some(_) => return Err(kind(ErrorKind::NotADirectory)),
                None => return Err(not_found()),
            };
        }
        Ok(dir)
    }

    fn dir_mut(&mut self, root: &str, comps: &[String]) -> io::Result<&mut Dir> {
        let mut dir = self.root_mut(root);
        for comp in comps {
            dir = match dir.entries.get_mut(comp) {
                Some(Node::Dir(d)) => d,
                Some(_) => return Err(kind(ErrorKind::NotADirectory)),
                None => return Err(not_found()),
            };
        }
        Ok(dir)
    }

    /// The node at canonical `comps`.
    fn node(&self, root: &str, comps: &[String]) -> io::Result<NodeRef<'_>> {
        let Some((name, parent)) = comps.split_last() else {
            return Ok(NodeRef::Dir(self.root(root)));
        };
        match self.dir(root, parent)?.entries.get(name) {
            Some(Node::File(f)) => Ok(NodeRef::File(f)),
            Some(Node::Dir(d)) => Ok(NodeRef::Dir(d)),
            Some(Node::Symlink { target, modified }) => Ok(NodeRef::Symlink(target, *modified)),
            None => Err(not_found()),
        }
    }

    fn metadata_of(&self, root: &str, comps: &[String]) -> io::Result<Metadata> {
        Ok(match self.node(root, comps)? {
            NodeRef::File(file) => lock(file).metadata(),
            NodeRef::Dir(dir) => {
                let t = Some(dir.modified);
                Metadata::new(FileType::Dir, 0)
                    .with_readonly(dir.readonly)
                    .with_times(t, t, t)
            }
            // GNU lstat: a link's size is its target's byte length
            NodeRef::Symlink(target, modified) => {
                let t = Some(modified);
                Metadata::new(FileType::Symlink, target.to_string_lossy().len() as u64)
                    .with_times(t, t, t)
            }
        })
    }

    /// Walk `comps` from `root`, following every link before the last
    /// component and the last one too when `follow_last`.
    fn locate(&self, root: &str, comps: &[String], follow_last: bool) -> io::Result<Found> {
        let mut root = root.to_string();
        let mut pending: VecDeque<String> = comps.iter().cloned().collect();
        let mut done: Vec<String> = Vec::new();
        let mut hops = 0u32;
        while let Some(comp) = pending.pop_front() {
            if comp == ".." {
                // only link targets carry `..` here (parse() folds the
                // given path), and it climbs from the link's directory
                done.pop();
                continue;
            }
            let last = pending.is_empty();
            match self.dir(&root, &done)?.entries.get(&comp) {
                None if last => return Ok(Found::Missing(root, done, comp)),
                None => return Err(not_found()),
                Some(Node::Symlink { target, .. }) if follow_last || !last => {
                    hops += 1;
                    if hops > MAX_SYMLINK_HOPS {
                        // ELOOP has no stable ErrorKind
                        return Err(kind(ErrorKind::Other));
                    }
                    let (target_root, target_comps) = link_parts(target);
                    if let Some(target_root) = target_root {
                        root = target_root;
                        done.clear();
                    }
                    for c in target_comps.into_iter().rev() {
                        pending.push_front(c);
                    }
                }
                Some(_) => done.push(comp),
            }
        }
        Ok(Found::Node(root, done))
    }

    /// `locate` for an operation on an existing path, applying the
    /// trailing-separator rule (it forces a final link to resolve and
    /// demands a directory).
    fn existing(&self, p: &Parsed, follow_last: bool) -> io::Result<(String, Vec<String>)> {
        let (root, comps) = match self.locate(&p.root, &p.comps, follow_last || p.dir_only)? {
            Found::Node(root, comps) => (root, comps),
            Found::Missing(..) => return Err(not_found()),
        };
        if p.dir_only && !matches!(self.node(&root, &comps)?, NodeRef::Dir(_)) {
            return Err(kind(ErrorKind::NotADirectory));
        }
        Ok((root, comps))
    }

    /// `locate` without following the last component, for the
    /// operations that act on a name (unlink, rmdir, rename).
    fn found(&self, p: &Parsed, follow_last: bool) -> io::Result<(String, Vec<String>)> {
        match self.locate(&p.root, &p.comps, follow_last)? {
            Found::Node(root, comps) => Ok((root, comps)),
            Found::Missing(..) => Err(not_found()),
        }
    }
}

/// An open [`MemVfs`] file: the shared inode plus this handle's position.
struct MemFile {
    data: Arc<Mutex<FileData>>,
    pos: u64,
    read: bool,
    write: bool,
    append: bool,
}

impl Read for MemFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.read {
            return Err(kind(ErrorKind::PermissionDenied));
        }
        let data = lock(&self.data);
        let start = usize::try_from(self.pos)
            .unwrap_or(usize::MAX)
            .min(data.bytes.len());
        let n = buf.len().min(data.bytes.len() - start);
        buf[..n].copy_from_slice(&data.bytes[start..start + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Write for MemFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !self.write {
            return Err(kind(ErrorKind::PermissionDenied));
        }
        let mut data = lock(&self.data);
        if self.append {
            self.pos = data.bytes.len() as u64;
        }
        let start = usize::try_from(self.pos).map_err(|_| kind(ErrorKind::InvalidInput))?;
        let end = start
            .checked_add(buf.len())
            .ok_or_else(|| kind(ErrorKind::InvalidInput))?;
        if data.bytes.len() < end {
            // a write past the end leaves a zero-filled hole
            data.bytes.resize(end, 0);
        }
        data.bytes[start..end].copy_from_slice(buf);
        data.modified = SystemTime::now();
        self.pos = end as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for MemFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let len = lock(&self.data).bytes.len() as u64;
        let next = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(delta) => len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
        }
        .ok_or_else(|| kind(ErrorKind::InvalidInput))?;
        self.pos = next;
        Ok(next)
    }
}

impl VfsFile for MemFile {
    fn metadata(&self) -> io::Result<Metadata> {
        Ok(lock(&self.data).metadata())
    }

    fn set_len(&self, size: u64) -> io::Result<()> {
        if !self.write {
            return Err(kind(ErrorKind::PermissionDenied));
        }
        let size = usize::try_from(size).map_err(|_| kind(ErrorKind::InvalidInput))?;
        let mut data = lock(&self.data);
        data.bytes.resize(size, 0);
        data.modified = SystemTime::now();
        Ok(())
    }
}

/// A path spelling split into its root key and lexically folded
/// components.
struct Parsed {
    root: String,
    comps: Vec<String>,
    /// The spelling ended in a separator after a component.
    dir_only: bool,
}

fn parse(path: &Path) -> io::Result<Parsed> {
    let text = path.to_string_lossy();
    if text.is_empty() {
        return Err(not_found());
    }
    let (root, rest) = split_root(&text);
    let mut comps: Vec<String> = Vec::new();
    for comp in rest.split(['/', '\\']) {
        match comp {
            "" | "." => {}
            ".." => {
                comps.pop();
            }
            name => comps.push(name.to_string()),
        }
    }
    let dir_only = !comps.is_empty() && rest.ends_with(['/', '\\']);
    Ok(Parsed {
        root,
        comps,
        dir_only,
    })
}

/// Split the root off a spelling: (root key, remainder). Drive letters
/// fold to upper case; anything without a drive or UNC root hangs off `/`.
fn split_root(s: &str) -> (String, &str) {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return unc_root(rest);
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return split_root(rest);
    }
    let b = s.as_bytes();
    let sep = |c: u8| c == b'/' || c == b'\\';
    if b.len() >= 2 && sep(b[0]) && sep(b[1]) {
        return unc_root(&s[2..]);
    }
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return (format!("{}:", b[0].to_ascii_uppercase() as char), &s[2..]);
    }
    ("/".to_string(), s)
}

/// `server\share\rest` -> (`\\server\share`, `rest`).
fn unc_root(s: &str) -> (String, &str) {
    let mut parts = s.splitn(3, ['/', '\\']);
    let server = parts.next().unwrap_or_default();
    let share = parts.next().unwrap_or_default();
    (
        format!(r"\\{server}\{share}"),
        parts.next().unwrap_or_default(),
    )
}

/// A link target: its root when absolute, plus its raw components (`..`
/// kept — it resolves against the link's directory during the walk).
fn link_parts(target: &Path) -> (Option<String>, Vec<String>) {
    let text = target.to_string_lossy();
    let b = text.as_bytes();
    let absolute = b.first().is_some_and(|&c| c == b'/' || c == b'\\')
        || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':');
    let (root, rest) = if absolute {
        let (root, rest) = split_root(&text);
        (Some(root), rest)
    } else {
        (None, &text[..])
    };
    let comps = rest
        .split(['/', '\\'])
        .filter(|c| !c.is_empty() && *c != ".")
        .map(String::from)
        .collect();
    (root, comps)
}

/// The spelling of a canonical location: `/a/b`, `C:\a\b`,
/// `\\server\share\a`.
fn render(root: &str, comps: &[String]) -> PathBuf {
    if root == "/" {
        PathBuf::from(format!("/{}", comps.join("/")))
    } else {
        PathBuf::from(format!(r"{root}\{}", comps.join("\\")))
    }
}

fn kind(k: ErrorKind) -> io::Error {
    io::Error::from(k)
}

fn not_found() -> io::Error {
    kind(ErrorKind::NotFound)
}

/// A poisoned lock only means another thread panicked mid-operation;
/// the tree stays usable (the ABI boundary already reported the panic).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> &Path {
        Path::new(s)
    }

    fn err_kind<T>(r: io::Result<T>) -> ErrorKind {
        match r {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.kind(),
        }
    }

    fn names(fs: &dyn Vfs, dir: &str) -> Vec<(String, FileType)> {
        fs.read_dir(p(dir))
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (e.file_name().to_string_lossy().into_owned(), e.file_type())
            })
            .collect()
    }

    #[test]
    fn memvfs_file_lifecycle() {
        let fs = MemVfs::new();
        fs.create_dir_all(p("/w")).unwrap();
        fs.write(p("/w/a.txt"), b"hello\n").unwrap();
        assert_eq!(fs.read(p("/w/a.txt")).unwrap(), b"hello\n");
        let m = fs.metadata(p("/w/a.txt")).unwrap();
        assert!(m.is_file() && !m.is_dir() && !m.is_symlink());
        assert_eq!(m.len(), 6);
        assert!(m.modified().is_ok());

        // append lands at the end regardless of the handle position
        let mut f = fs
            .open(p("/w/a.txt"), OpenOptions::new().append(true))
            .unwrap();
        f.write_all(b"more\n").unwrap();
        drop(f);
        assert_eq!(fs.read(p("/w/a.txt")).unwrap(), b"hello\nmore\n");

        // truncate-on-open, create_new on an existing name
        fs.write(p("/w/a.txt"), b"x").unwrap();
        assert_eq!(fs.read(p("/w/a.txt")).unwrap(), b"x");
        assert_eq!(
            err_kind(fs.open(
                p("/w/a.txt"),
                OpenOptions::new().write(true).create_new(true)
            )),
            ErrorKind::AlreadyExists
        );

        // missing file, missing parent, file used as a directory
        assert_eq!(err_kind(fs.open_read(p("/w/none"))), ErrorKind::NotFound);
        assert_eq!(
            err_kind(fs.write(p("/w/no/such"), b"")),
            ErrorKind::NotFound
        );
        assert_eq!(
            err_kind(fs.write(p("/w/a.txt/x"), b"")),
            ErrorKind::NotADirectory
        );
        // a directory never opens as a file
        assert_eq!(err_kind(fs.open_read(p("/w"))), ErrorKind::IsADirectory);
        // std's flag validation
        assert_eq!(
            err_kind(fs.open(p("/w/a.txt"), OpenOptions::new())),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            err_kind(fs.open(p("/w/n"), OpenOptions::new().read(true).create(true))),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            err_kind(fs.open(
                p("/w/a.txt"),
                OpenOptions::new().append(true).truncate(true)
            )),
            ErrorKind::InvalidInput
        );
        // the empty path is ENOENT, never the root
        assert_eq!(err_kind(fs.metadata(p(""))), ErrorKind::NotFound);
    }

    #[test]
    fn memvfs_trailing_separator_demands_a_directory() {
        let fs = MemVfs::new();
        fs.create_dir(p("/d")).unwrap();
        fs.write(p("/f"), b"1").unwrap();
        assert!(fs.metadata(p("/d/")).unwrap().is_dir());
        assert_eq!(err_kind(fs.metadata(p("/f/"))), ErrorKind::NotADirectory);
        assert_eq!(err_kind(fs.open_read(p("/f/"))), ErrorKind::NotADirectory);
        assert_eq!(err_kind(fs.write(p("/new/"), b"")), ErrorKind::IsADirectory);
        assert_eq!(err_kind(fs.remove_file(p("/f/"))), ErrorKind::NotADirectory);
        fs.create_dir(p("/made/")).unwrap();
        assert!(fs.metadata(p("/made")).unwrap().is_dir());
    }

    #[test]
    fn memvfs_directories() {
        let fs = MemVfs::new();
        fs.create_dir(p("/top")).unwrap();
        assert_eq!(err_kind(fs.create_dir(p("/top"))), ErrorKind::AlreadyExists);
        assert_eq!(err_kind(fs.create_dir(p("/x/y"))), ErrorKind::NotFound);
        fs.write(p("/top/b"), b"").unwrap();
        fs.create_dir(p("/top/a")).unwrap();
        assert_eq!(
            err_kind(fs.create_dir(p("/top/b/c"))),
            ErrorKind::NotADirectory
        );
        // sorted, typed, no . / ..
        assert_eq!(
            names(&fs, "/top"),
            vec![
                ("a".to_string(), FileType::Dir),
                ("b".to_string(), FileType::File)
            ]
        );
        assert_eq!(err_kind(fs.read_dir(p("/top/b"))), ErrorKind::NotADirectory);
        assert_eq!(
            err_kind(fs.remove_dir(p("/top"))),
            ErrorKind::DirectoryNotEmpty
        );
        assert_eq!(
            err_kind(fs.remove_file(p("/top/a"))),
            ErrorKind::IsADirectory
        );
        assert_eq!(
            err_kind(fs.remove_dir(p("/top/b"))),
            ErrorKind::NotADirectory
        );
        fs.remove_file(p("/top/b")).unwrap();
        fs.remove_dir(p("/top/a")).unwrap();
        fs.remove_dir(p("/top")).unwrap();
        assert!(!fs.exists(p("/top")));
        assert_eq!(err_kind(fs.remove_dir(p("/"))), ErrorKind::PermissionDenied);

        fs.create_dir_all(p("/deep/er/est")).unwrap();
        fs.create_dir_all(p("/deep/er/est")).unwrap(); // idempotent
        assert!(fs.metadata(p("/deep/er/est")).unwrap().is_dir());
        fs.write(p("/deep/file"), b"").unwrap();
        assert_eq!(
            err_kind(fs.create_dir_all(p("/deep/file"))),
            ErrorKind::AlreadyExists
        );
        assert_eq!(
            err_kind(fs.create_dir_all(p("/deep/file/sub"))),
            ErrorKind::NotADirectory
        );
    }

    #[test]
    fn memvfs_spellings_and_roots() {
        let fs = MemVfs::new();
        // every root exists as an empty directory until something lands
        assert!(fs.metadata(p(r"Q:\")).unwrap().is_dir());
        assert!(names(&fs, r"Q:\").is_empty());
        fs.create_dir_all(p(r"c:\Users\u")).unwrap();
        fs.write(p(r"C:\Users\u\f.txt"), b"data").unwrap();
        // drive letter case, separators, the \\?\ literal prefix and
        // lexical dot folding all name the same file
        for spelling in [
            r"C:\Users\u\f.txt",
            "c:/Users/u/f.txt",
            r"\\?\C:\Users\u\f.txt",
            r"C:\Users\.\x\..\u\f.txt",
        ] {
            assert_eq!(fs.read(p(spelling)).unwrap(), b"data", "{spelling}");
        }
        // names are case-sensitive
        assert_eq!(
            err_kind(fs.read(p(r"C:\users\u\f.txt"))),
            ErrorKind::NotFound
        );
        // UNC shares, through both spellings
        fs.create_dir_all(p(r"\\srv\share\d")).unwrap();
        assert!(fs.metadata(p(r"\\?\UNC\srv\share\d")).unwrap().is_dir());
        assert!(fs.metadata(p("//srv/share/d")).unwrap().is_dir());
        // `..` clamps at the root; relative paths hang off `/`
        fs.write(p("/top.txt"), b"t").unwrap();
        assert_eq!(fs.read(p("/../../top.txt")).unwrap(), b"t");
        assert_eq!(fs.read(p("top.txt")).unwrap(), b"t");
        assert_eq!(
            fs.canonicalize(p(r"c:/Users//u/./f.txt")).unwrap(),
            PathBuf::from(r"C:\Users\u\f.txt")
        );
        assert_eq!(
            fs.canonicalize(p("/top.txt")).unwrap(),
            PathBuf::from("/top.txt")
        );
    }

    #[test]
    fn memvfs_symlinks() {
        let fs = MemVfs::new();
        fs.create_dir_all(p("/a/b")).unwrap();
        fs.write(p("/a/b/t.txt"), b"target").unwrap();
        fs.symlink("b/t.txt", "/a/rel").unwrap();
        fs.symlink("/a/b", "/dirlink").unwrap();
        fs.symlink("../../a/b/../b/t.txt", "/a/b/up").unwrap();
        fs.symlink("missing", "/a/dangling").unwrap();
        fs.symlink("/loop2", "/loop1").unwrap();
        fs.symlink("/loop1", "/loop2").unwrap();

        // metadata follows, symlink_metadata does not
        assert!(fs.metadata(p("/a/rel")).unwrap().is_file());
        let own = fs.symlink_metadata(p("/a/rel")).unwrap();
        assert!(own.is_symlink());
        assert_eq!(own.len(), "b/t.txt".len() as u64);
        assert_eq!(fs.read_link(p("/a/rel")).unwrap(), PathBuf::from("b/t.txt"));
        assert_eq!(err_kind(fs.read_link(p("/a/b"))), ErrorKind::InvalidInput);
        assert_eq!(fs.read(p("/a/rel")).unwrap(), b"target");
        // links in the middle of a path and `..` inside a target
        assert_eq!(fs.read(p("/dirlink/t.txt")).unwrap(), b"target");
        assert_eq!(fs.read(p("/a/b/up")).unwrap(), b"target");
        assert_eq!(
            fs.canonicalize(p("/dirlink/up")).unwrap(),
            PathBuf::from("/a/b/t.txt")
        );
        assert_eq!(
            names(&fs, "/dirlink"),
            vec![
                ("t.txt".to_string(), FileType::File),
                ("up".to_string(), FileType::Symlink)
            ]
        );
        // a trailing separator resolves through the link
        assert!(fs.symlink_metadata(p("/dirlink/")).unwrap().is_dir());
        // the dialect probe: directory links count as directories
        assert_eq!(fs.probe_dir(p("/dirlink")), Some(true));
        assert_eq!(fs.probe_dir(p("/a/rel")), Some(false));
        assert_eq!(fs.probe_dir(p("/a/dangling")), Some(false));
        assert_eq!(fs.probe_dir(p("/nothing")), None);

        // dangling: exists as a link only; O_CREAT creates the target
        assert_eq!(err_kind(fs.metadata(p("/a/dangling"))), ErrorKind::NotFound);
        assert!(fs.symlink_metadata(p("/a/dangling")).unwrap().is_symlink());
        assert_eq!(
            err_kind(fs.create_dir(p("/a/dangling"))),
            ErrorKind::AlreadyExists
        );
        fs.write(p("/a/dangling"), b"born").unwrap();
        assert_eq!(fs.read(p("/a/missing")).unwrap(), b"born");

        // loops end in an error instead of spinning
        assert!(fs.metadata(p("/loop1")).is_err());
        assert!(fs.symlink_metadata(p("/loop1")).unwrap().is_symlink());

        // unlink removes the link, never the target
        fs.remove_file(p("/a/rel")).unwrap();
        assert!(fs.exists(p("/a/b/t.txt")));
        assert_eq!(
            err_kind(fs.symlink("x", "/dirlink")),
            ErrorKind::AlreadyExists
        );
    }

    #[test]
    fn memvfs_rename() {
        let fs = MemVfs::new();
        fs.create_dir_all(p("/d/sub")).unwrap();
        fs.write(p("/d/f"), b"1").unwrap();
        fs.write(p("/g"), b"2").unwrap();

        // an open handle follows the inode through rename and unlink
        let mut h = fs.open_read(p("/d/f")).unwrap();
        fs.rename(p("/d/f"), p("/moved")).unwrap();
        assert!(!fs.exists(p("/d/f")));
        fs.remove_file(p("/moved")).unwrap();
        let mut s = String::new();
        h.read_to_string(&mut s).unwrap();
        assert_eq!(s, "1");

        // file over file replaces; file over a directory refuses
        fs.write(p("/h"), b"3").unwrap();
        fs.rename(p("/h"), p("/g")).unwrap();
        assert_eq!(fs.read(p("/g")).unwrap(), b"3");
        assert_eq!(
            err_kind(fs.rename(p("/g"), p("/d"))),
            ErrorKind::IsADirectory
        );
        // a directory over a file, over a non-empty dir, into itself
        assert_eq!(
            err_kind(fs.rename(p("/d"), p("/g"))),
            ErrorKind::NotADirectory
        );
        fs.create_dir_all(p("/full/x")).unwrap();
        assert_eq!(
            err_kind(fs.rename(p("/d"), p("/full"))),
            ErrorKind::DirectoryNotEmpty
        );
        assert_eq!(
            err_kind(fs.rename(p("/d"), p("/d/sub/inner"))),
            ErrorKind::InvalidInput
        );
        // a directory over an empty directory, then a same-name no-op
        fs.create_dir(p("/empty")).unwrap();
        fs.rename(p("/d"), p("/empty")).unwrap();
        assert!(fs.metadata(p("/empty/sub")).unwrap().is_dir());
        fs.rename(p("/empty"), p("/empty")).unwrap();
        assert_eq!(
            err_kind(fs.rename(p("/nope"), p("/x"))),
            ErrorKind::NotFound
        );
    }

    #[test]
    fn memvfs_readonly_seek_and_set_len() {
        let fs = MemVfs::new();
        fs.write(p("/f"), b"0123456789").unwrap();
        fs.set_readonly(p("/f"), true).unwrap();
        assert!(fs.metadata(p("/f")).unwrap().readonly());
        assert_eq!(
            err_kind(fs.write(p("/f"), b"x")),
            ErrorKind::PermissionDenied
        );
        assert_eq!(fs.read(p("/f")).unwrap(), b"0123456789");
        fs.set_readonly(p("/f"), false).unwrap();

        let mut h = fs
            .open(p("/f"), OpenOptions::new().read(true).write(true))
            .unwrap();
        assert_eq!(h.seek(SeekFrom::End(-3)).unwrap(), 7);
        let mut tail = String::new();
        h.read_to_string(&mut tail).unwrap();
        assert_eq!(tail, "789");
        h.seek(SeekFrom::Start(12)).unwrap();
        h.write_all(b"!").unwrap(); // leaves a zero-filled hole
        assert_eq!(h.metadata().unwrap().len(), 13);
        h.set_len(4).unwrap();
        assert_eq!(fs.read(p("/f")).unwrap(), b"0123");
        assert_eq!(
            err_kind(h.seek(SeekFrom::Current(-100))),
            ErrorKind::InvalidInput
        );
        // a read-only handle neither writes nor truncates
        let mut ro = fs.open_read(p("/f")).unwrap();
        assert_eq!(err_kind(ro.write(b"z")), ErrorKind::PermissionDenied);
        assert_eq!(err_kind(ro.set_len(0)), ErrorKind::PermissionDenied);
        // and a write-only one does not read
        let mut wo = fs.open(p("/f"), OpenOptions::new().write(true)).unwrap();
        assert_eq!(
            err_kind(wo.read(&mut [0u8; 4])),
            ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn memvfs_is_shareable_and_not_host() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<MemVfs>();
        assert!(!MemVfs::new().is_host());
        assert!(HOST_VFS.is_host());
        assert_eq!(std::mem::size_of::<HostVfs>(), 0);
    }

    #[test]
    fn host_vfs_forwards_to_std() {
        let sc = crate::test_support::ScratchCtx::new("vfs-host");
        let fs: &dyn Vfs = &HOST_VFS;
        let dir = sc.path("d");
        fs.create_dir(&dir).unwrap();
        assert_eq!(
            err_kind(fs.create_dir(&dir)),
            std::fs::create_dir(&dir).unwrap_err().kind()
        );
        let file = dir.join("f.txt");
        fs.write(&file, b"abc").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"abc");
        assert_eq!(fs.read(&file).unwrap(), b"abc");
        let mut h = fs.open(&file, OpenOptions::new().append(true)).unwrap();
        h.write_all(b"def").unwrap();
        assert_eq!(h.metadata().unwrap().len(), 6);
        drop(h);
        let ours = fs.metadata(&file).unwrap();
        let std_meta = std::fs::metadata(&file).unwrap();
        assert!(ours.is_file());
        assert_eq!(ours.len(), std_meta.len());
        assert_eq!(ours.readonly(), std_meta.permissions().readonly());
        assert_eq!(ours.modified().ok(), std_meta.modified().ok());
        assert!(fs.symlink_metadata(&dir).unwrap().is_dir());
        assert_eq!(
            names(fs, &dir.to_string_lossy()),
            vec![("f.txt".to_string(), FileType::File)]
        );
        assert_eq!(fs.probe_dir(&dir), cfg!(windows).then_some(true));
        assert_eq!(fs.probe_dir(&dir.join("none")), None);
        assert_eq!(
            fs.canonicalize(&file).unwrap(),
            std::fs::canonicalize(&file).unwrap()
        );
        fs.set_readonly(&file, true).unwrap();
        assert!(std::fs::metadata(&file).unwrap().permissions().readonly());
        fs.set_readonly(&file, false).unwrap();
        let moved = dir.join("g.txt");
        fs.rename(&file, &moved).unwrap();
        assert!(!fs.exists(&file) && fs.exists(&moved));
        assert_eq!(
            err_kind(fs.remove_dir(&dir)),
            std::fs::remove_dir(&dir).unwrap_err().kind()
        );
        fs.remove_file(&moved).unwrap();
        fs.remove_dir(&dir).unwrap();
        fs.create_dir_all(&sc.path("x/y/z")).unwrap();
        assert!(sc.path("x/y/z").is_dir());
    }
}
