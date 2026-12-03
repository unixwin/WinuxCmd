//! winux-core: the "library-form command" shape contract for WinuxCmd 2.0
//! (issue unixwin/WinuxCmd#1488, wave1 pilot).
//!
//! Shape rules (see rust2/README.md for the full contract):
//! * A command is a plain function `fn run(args, io, ctx) -> CmdResult`.
//! * All IO is explicit: the caller injects `Read`/`Write` trait objects via
//!   [`Io`]. Nothing in a command touches process-global stdio.
//! * Environment and cwd are explicit: [`Ctx`] carries an [`EnvSource`] and a
//!   cwd the command must treat as its working directory.
//! * The filesystem is explicit too: [`Ctx::vfs`] is the [`vfs::Vfs`] every
//!   migrated filesystem operation goes through — the host by default,
//!   an in-memory [`vfs::MemVfs`] for diskless runs (#1900).
//! * No process-global mutable state. Commands own no statics; everything
//!   they need arrives through arguments.
//! * There is no `exit()`. The command returns a status code
//!   (`0` success, `1` GNU-style failure, `2` GNU-style usage/syntax error
//!   for `test`/`[`), and the ABI boundary turns panics into status 125
//!   (see winuxcmd-ffi).
//!
//! GNU C coreutils is the semantic specification; wording of stderr may
//! deviate (recorded by the differential gate), but stdout bytes and exit
//! status must match GNU byte-for-byte on platform-neutral cases.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;

pub mod host;
pub mod i18n;
pub mod path;
pub mod stream;
pub mod vfs;

/// Explicit IO bundle injected by the caller.
///
/// A command may only write through these handles. Writers are not flushed
/// by the command itself; the *caller* (driver / ABI boundary) flushes, which
/// mirrors GNU's "stdout is the caller's stream" reality and keeps stderr
/// (unbuffered by convention here) independent of stdout buffering.
pub struct Io<'a> {
    pub stdin: &'a mut dyn Read,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

impl<'a> Io<'a> {
    pub fn new(
        stdin: &'a mut dyn Read,
        stdout: &'a mut dyn Write,
        stderr: &'a mut dyn Write,
    ) -> Self {
        Io {
            stdin,
            stdout,
            stderr,
        }
    }
}

/// The host's standard-stream classification, injected alongside [`Io`].
///
/// A `dyn Read`/`dyn Write` carries no handle identity, and the shape
/// contract forbids a command from asking the process for its stdio
/// handles (the #1487 red line), so the `isatty` facts GNU reads from
/// fd 0/1/2 arrive as metadata — the same injection tier as
/// `tail::StdinMeta`. The default is "no console": an ABI-injected stdin
/// is a finite byte buffer and the captured stdout/stderr are buffers,
/// neither of which can be a terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StdioMeta {
    /// `isatty(fd)` for fds 0, 1, 2 in that order.
    pub tty: [bool; 3],
}

impl StdioMeta {
    /// The ABI/library default: no fd is a terminal.
    pub const fn pipe() -> Self {
        StdioMeta { tty: [false; 3] }
    }

    /// Explicit per-fd terminal facts (host composition).
    pub const fn with_tty(tty: [bool; 3]) -> Self {
        StdioMeta { tty }
    }

    /// `isatty(fd)` for the only descriptors POSIX can ask about; any
    /// other number (including negatives) is not a terminal.
    pub fn is_tty(&self, fd: i128) -> bool {
        (0..=2).contains(&fd) && self.tty[fd as usize]
    }
}

/// Explicit environment access. `entries()` returns the environ in the
/// order the caller provides (GNU iterates `environ[]` order, not sorted).
pub trait EnvSource {
    fn get(&self, key: &str) -> Option<OsString>;
    fn entries(&self) -> Vec<(OsString, OsString)>;
}

/// Explicit execution context: the cwd the command must assume, the
/// environment it may read and the filesystem it operates on. Nothing
/// else is inherited.
pub struct Ctx<'e> {
    pub cwd: PathBuf,
    pub env: &'e dyn EnvSource,
    /// Per-invocation host services (message catalog lookup). Defaults to
    /// [`host::DEFAULT_HOST`] — no catalog, English fallbacks everywhere.
    pub host: &'e dyn host::HostServices,
    /// The filesystem the command operates on. Defaults to
    /// [`vfs::HOST_VFS`], a zero-sized `std::fs` forwarder; an in-memory
    /// [`vfs::MemVfs`] runs the same command diskless ([`Ctx::with_vfs`]).
    pub vfs: &'e dyn vfs::Vfs,
}

impl<'e> Ctx<'e> {
    /// Context with the default (empty) host: every message lookup misses
    /// and callers use their compiled-in English fallback. The filesystem
    /// is the host's.
    pub fn new(cwd: PathBuf, env: &'e dyn EnvSource) -> Self {
        Self::with_host(cwd, env, &host::DEFAULT_HOST)
    }

    /// Context with an explicit host (injected catalog / test map) on the
    /// host filesystem.
    pub fn with_host(
        cwd: PathBuf,
        env: &'e dyn EnvSource,
        host: &'e dyn host::HostServices,
    ) -> Self {
        Ctx {
            cwd,
            env,
            host,
            vfs: &vfs::HOST_VFS,
        }
    }

    /// The same context on another filesystem:
    /// `Ctx::new(cwd, &env).with_vfs(&mem)`.
    pub fn with_vfs(self, vfs: &'e dyn vfs::Vfs) -> Self {
        Ctx { vfs, ..self }
    }

    /// A context for another working directory that keeps this one's
    /// environment, host services and filesystem — how a command derives
    /// the context of a child invocation (`find -execdir`) without
    /// silently falling back to the host filesystem.
    pub fn with_cwd(&self, cwd: PathBuf) -> Ctx<'e> {
        Ctx {
            cwd,
            env: self.env,
            host: self.host,
            vfs: self.vfs,
        }
    }
}

/// Command return type. `Ok(status)` is the GNU exit status.
/// `Err` is reserved for ABI-level IO failure (broken handle); the boundary
/// maps it to status 125, mirroring a write failure to stdout in GNU.
pub type CmdResult = Result<u32, CmdError>;

#[derive(Debug)]
pub enum CmdError {
    Io(std::io::Error),
}

impl From<std::io::Error> for CmdError {
    fn from(e: std::io::Error) -> Self {
        CmdError::Io(e)
    }
}

/// Status returned at the ABI boundary when a command panics or hits an IO
/// error on its handles. 125 is GNU's "internal/abnormal" convention.
pub const ABI_FAILURE_STATUS: u32 = 125;

/// Write a GNU-style usage diagnostic to stderr:
/// `<prog>: <msg>\nTry '<prog> --help' for more information.\n`
///
/// `msg` is the caller's already-rendered diagnostic; shared messages go
/// through [`i18n::tr!`] at the call site. The trailing try-help line is
/// itself a catalog string (`common.try_help`, the key the C++ side has
/// always used), so every caller gets the translation for free: the host
/// lookup wins, otherwise the English line is rendered from `prog`.
///
/// Wording is recorded by the gate, not gated byte-for-byte (GNU quotes with
/// Unicode quotation marks; we use ASCII quotes on stderr).
pub fn usage_error(ctx: &Ctx, io: &mut Io, prog: &str, msg: &str) -> std::io::Result<()> {
    writeln!(io.stderr, "{prog}: {msg}")?;
    writeln!(io.stderr, "{}", try_help(ctx, prog))
}

/// The `Try '<prog> --help' for more information.` line as the catalog
/// (`common.try_help`) renders it, or the English line with `prog`
/// substituted. Shared by [`usage_error`] and the few commands whose
/// diagnostics print extra lines before the hint (sort's argmatch).
pub fn try_help(ctx: &Ctx, prog: &str) -> String {
    i18n::format_with_fallback(
        ctx.host.message("common.try_help"),
        format!("Try '{prog} --help' for more information."),
        &[("prog", prog)],
    )
}

/// Quote a word for GNU-style verbose stdout messages (straight quotes,
/// e.g. `mkdir: created directory 'x'`). These go to *stdout* in GNU and are
/// gate-strict, so the quoting must match byte-for-byte.
pub fn q(s: &str) -> String {
    format!("'{s}'")
}

/// Resolve `path` against the explicit `ctx.cwd` (not the process cwd).
pub fn abs_path(ctx: &Ctx, path: &std::path::Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        let mut p = ctx.cwd.clone();
        p.push(path);
        p
    }
}

/// Strip the Windows verbatim prefix (`\\?\C:\...`) that
/// `std::fs::canonicalize` produces, so output matches what a user types.
pub fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.as_os_str().to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    p
}

/// In-memory [`EnvSource`] for unit tests and the ABI boundary.
pub struct MapEnv {
    pub vars: Vec<(OsString, OsString)>,
}

impl MapEnv {
    pub fn new() -> Self {
        MapEnv { vars: Vec::new() }
    }

    pub fn set(&mut self, key: &str, value: &str) {
        self.vars.push((OsString::from(key), OsString::from(value)));
    }
}

impl Default for MapEnv {
    fn default() -> Self {
        Self::new()
    }
}

impl EnvSource for MapEnv {
    fn get(&self, key: &str) -> Option<OsString> {
        self.vars
            .iter()
            .rev()
            .find(|(k, _)| k.to_string_lossy() == key)
            .map(|(_, v)| v.clone())
    }

    fn entries(&self) -> Vec<(OsString, OsString)> {
        self.vars.clone()
    }
}

/// Win32-block lookup for the process-resolution tier: PATH, PATHEXT,
/// COMSPEC and friends as the loader/search layer sees them. The ABI
/// snapshot mirrors a Win32 environment block (GetEnvironmentStringsW),
/// where the canonical writer casing is the parent's — "Path" from a
/// PowerShell/cmd parent, "PATH" from an MSYS one — and
/// GetEnvironmentVariableW matches case-insensitively, first occurrence
/// wins. An exact-name match there misses the block's only entry and
/// spawns the System32-default invention of the #1567 wiring regression.
/// This is deliberately NOT `EnvSource::get`: environ-semantics commands
/// (printenv `gfoo` vs `GFoo`, gate row pe10-lowercase) must keep GNU's
/// exact POSIX match, so the case-insensitive tier is an explicit,
/// resolution-only escape hatch.
pub fn win32_env_get(env: &dyn EnvSource, key: &str) -> Option<OsString> {
    env.entries()
        .into_iter()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// Process-environment adapter used by the thin CLI driver (the only place
/// process state is allowed to be read; library functions never touch it).
pub struct ProcessEnv;

impl EnvSource for ProcessEnv {
    /// Exact-name lookup. std::env::var_os is case-insensitive on Windows
    /// (the Win32 environment block is), but GNU `printenv gfoo` must NOT
    /// find `GFoo`, so we scan the block and compare names exactly.
    fn get(&self, key: &str) -> Option<OsString> {
        std::env::vars_os()
            .into_iter()
            .find(|(k, _)| k.to_string_lossy() == key)
            .map(|(_, v)| v)
    }

    fn entries(&self) -> Vec<(OsString, OsString)> {
        std::env::vars_os().collect()
    }
}

/// Test support: available unconditionally because downstream crates'
/// `cfg(test)` builds do not enable `cfg(test)` in their dependencies.
/// Runtime code never links these helpers.
pub mod test_support {
    use super::*;
    use std::io::Cursor;

    /// Build a `Vec<OsString>` from string literals for call sites.
    pub fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(Into::into).collect()
    }

    /// Disjoint in-memory IO bundle: input via `Cursor`, output/error as
    /// plain `Vec<u8>` buffers. Lets unit tests run commands with zero
    /// filesystem and zero process state.
    pub struct MemIo {
        pub input: Cursor<Vec<u8>>,
        pub output: Vec<u8>,
        pub errout: Vec<u8>,
    }

    impl MemIo {
        pub fn new(input: &str) -> Self {
            MemIo {
                input: Cursor::new(input.as_bytes().to_vec()),
                output: Vec::new(),
                errout: Vec::new(),
            }
        }

        pub fn split(&mut self) -> Io<'_> {
            Io {
                stdin: &mut self.input,
                stdout: &mut self.output,
                stderr: &mut self.errout,
            }
        }

        pub fn out(&self) -> String {
            String::from_utf8_lossy(&self.output).into_owned()
        }

        pub fn err(&self) -> String {
            String::from_utf8_lossy(&self.errout).into_owned()
        }
    }

    /// A per-test directory path under the system temp dir.
    ///
    /// Uniqueness = process id + a per-process counter. The clock alone is
    /// NOT unique: Windows SystemTime advances in coarse ticks (up to
    /// ~15.6 ms granularity), so parallel test threads that build scratch
    /// dirs back-to-back can observe the SAME timestamp — two ScratchCtx
    /// instances then share one directory, and whichever test finishes
    /// first deletes the other's files mid-run (remove_dir_all in Drop).
    /// The CI `csplit::tests::prefix_digits_suffix_format` rc-1 flake was
    /// exactly that shape: the successor run's ENOENT surfaced as a nonzero
    /// command status. pid separates concurrent cargo test processes; the
    /// counter separates threads within one.
    fn unique_temp_path(prefix: &str, tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "{prefix}-{tag}-{}-{}",
            std::process::id(),
            SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed),
        ))
    }

    /// Context bound to a fresh scratch directory (caller removes it).
    pub struct ScratchCtx {
        pub dir: PathBuf,
        pub env: MapEnv,
    }

    impl ScratchCtx {
        pub fn new(tag: &str) -> Self {
            let dir = unique_temp_path("winux-cmds-test", tag);
            std::fs::create_dir_all(&dir).unwrap();
            ScratchCtx {
                dir,
                env: MapEnv::new(),
            }
        }

        pub fn ctx(&self) -> Ctx<'_> {
            Ctx::new(self.dir.clone(), &self.env)
        }

        pub fn path(&self, rel: &str) -> PathBuf {
            self.dir.join(rel)
        }
    }

    impl Drop for ScratchCtx {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Diskless context (#1900): a [`vfs::MemVfs`] whose cwd is a unique
    /// path under the system temp dir that is never created on the host.
    ///
    /// That choice makes leaks loud: the in-memory tree holds the cwd, so
    /// a command that reaches past `ctx.vfs` to the disk finds nothing
    /// there (its reads fail), cannot create anything below it (its
    /// writes fail), and [`MemCtx::host_untouched`] catches anything that
    /// managed to create the directory itself.
    pub struct MemCtx {
        pub fs: vfs::MemVfs,
        pub env: MapEnv,
        pub cwd: PathBuf,
    }

    impl MemCtx {
        pub fn new(tag: &str) -> Self {
            let cwd = unique_temp_path("winux-memvfs", tag);
            let fs = vfs::MemVfs::new();
            vfs::Vfs::create_dir_all(&fs, &cwd).unwrap();
            MemCtx {
                fs,
                env: MapEnv::new(),
                cwd,
            }
        }

        pub fn ctx(&self) -> Ctx<'_> {
            Ctx::new(self.cwd.clone(), &self.env).with_vfs(&self.fs)
        }

        pub fn path(&self, rel: &str) -> PathBuf {
            self.cwd.join(rel)
        }

        /// Create (or replace) `rel` with `contents`, parents included.
        pub fn write(&self, rel: &str, contents: impl AsRef<[u8]>) {
            use vfs::Vfs;
            let path = self.path(rel);
            if let Some(parent) = path.parent() {
                self.fs.create_dir_all(parent).unwrap();
            }
            self.fs.write(&path, contents.as_ref()).unwrap();
        }

        pub fn mkdir(&self, rel: &str) {
            vfs::Vfs::create_dir_all(&self.fs, &self.path(rel)).unwrap();
        }

        /// The content of `rel`, `None` when it does not exist.
        pub fn read(&self, rel: &str) -> Option<String> {
            vfs::Vfs::read(&self.fs, &self.path(rel))
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
        }

        pub fn exists(&self, rel: &str) -> bool {
            vfs::Vfs::symlink_metadata(&self.fs, &self.path(rel)).is_ok()
        }

        /// Nothing of the sandbox reached the host disk.
        pub fn host_untouched(&self) -> bool {
            std::fs::symlink_metadata(&self.cwd).is_err()
        }
    }

    #[test]
    fn usage_error_translates_the_try_help_line() {
        let env = MapEnv::new();
        let mut host = host::MapHost::default();
        host.messages.insert(
            "common.try_help".to_string(),
            "尝试运行“{} --help”以获取更多信息。".to_string(),
        );
        let ctx = Ctx::with_host(PathBuf::from("wd"), &env, &host);
        let mut io = MemIo::new("");
        usage_error(&ctx, &mut io.split(), "sort", "bad option").unwrap();
        assert_eq!(
            io.err(),
            "sort: bad option\n尝试运行“sort --help”以获取更多信息。\n"
        );

        // The default host keeps today's English bytes.
        let ctx = Ctx::new(PathBuf::from("wd"), &env);
        let mut io = MemIo::new("");
        usage_error(&ctx, &mut io.split(), "sort", "bad option").unwrap();
        assert_eq!(
            io.err(),
            "sort: bad option\nTry 'sort --help' for more information.\n"
        );
    }

    #[test]
    fn ctx_vfs_defaults_and_derivation() {
        let env = MapEnv::new();
        let ctx = Ctx::new(PathBuf::from("wd"), &env);
        assert!(ctx.vfs.is_host(), "the default filesystem is the host's");
        let mem = vfs::MemVfs::new();
        let ctx = ctx.with_vfs(&mem);
        assert!(!ctx.vfs.is_host());
        // a derived context keeps env, host services and filesystem
        let child = ctx.with_cwd(PathBuf::from("sub"));
        assert_eq!(child.cwd, PathBuf::from("sub"));
        assert!(std::ptr::addr_eq(child.vfs, ctx.vfs));
        assert!(std::ptr::addr_eq(child.env, ctx.env));
        assert!(std::ptr::addr_eq(child.host, ctx.host));
    }

    #[test]
    fn mem_ctx_is_diskless() {
        let mc = MemCtx::new("core");
        mc.write("d/f.txt", "x");
        assert_eq!(mc.read("d/f.txt").as_deref(), Some("x"));
        assert!(mc.exists("d") && !mc.exists("nope"));
        assert!(mc.ctx().vfs.metadata(&mc.path("d")).unwrap().is_dir());
        assert!(!mc.path("d/f.txt").exists());
        assert!(mc.host_untouched());
    }

    #[test]
    fn win32_env_get_is_case_insensitive_first_match() {
        // The resolution tier mirrors GetEnvironmentVariableW over the
        // snapshot block: case-insensitive, first occurrence wins (#1567
        // wiring regression: a "Path"-keyed block from a PowerShell parent
        // made the rust2 timeout invent the System32 default for PATH).
        let mut env = MapEnv::new();
        env.set("Path", r"C:\one");
        assert_eq!(
            win32_env_get(&env, "PATH").map(|v| v.to_string_lossy().into_owned()),
            Some(r"C:\one".to_string())
        );
        // first occurrence in block order wins over later variants
        env.set("PATH", r"C:\two");
        assert_eq!(
            win32_env_get(&env, "PaTh").map(|v| v.to_string_lossy().into_owned()),
            Some(r"C:\one".to_string())
        );
        assert_eq!(win32_env_get(&env, "PATHEXT"), None);
        // MapEnv::get stays exact for the environ-semantics commands
        // (printenv `gfoo` vs `GFoo`, gate row pe10-lowercase)
        assert_eq!(env.get("path"), None);
        assert_eq!(
            env.get("PATH").map(|v| v.to_string_lossy().into_owned()),
            Some(r"C:\two".to_string())
        );
    }
}
