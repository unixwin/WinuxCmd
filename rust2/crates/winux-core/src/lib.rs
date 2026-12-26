//! winux-core: the "library-form command" shape contract for WinuxCmd 2.0
//! (issue unixwin/WinuxCmd#1488, wave1 pilot; the canonical host API since
//! #1998).
//!
//! Shape rules (see rust2/README.md for the full contract):
//! * A command is a plain function `fn run(args, io, ctx) -> CmdResult`
//!   ([`CmdFn`]).
//! * All IO is explicit: the caller injects `Read`/`Write` trait objects via
//!   [`Io`]. Nothing in a command touches process-global stdio.
//! * Environment and cwd are explicit: [`Ctx`] carries an [`EnvSource`] and a
//!   cwd the command must treat as its working directory, plus the host's
//!   services ([`host::HostServices`]): message lookup and the facts only the
//!   host knows about the streams it injected (terminal classes, the stdin
//!   class, the stdout retiming face).
//! * No process-global mutable state. Commands own no statics; everything
//!   they need arrives through arguments.
//! * There is no `exit()`. The command returns a status code
//!   (`0` success, `1` GNU-style failure, `2` GNU-style usage/syntax error
//!   for `test`/`[`).
//! * Every host runs a command through [`run_contained`] (usually via
//!   `winux_cmds::run`): a broken downstream pipe (`EPIPE` /
//!   `ERROR_BROKEN_PIPE` / `ERROR_NO_DATA`) becomes status 141
//!   ([`SIGPIPE_STATUS`], GNU's `128 + SIGPIPE`), while any other broken
//!   injected handle or a panic becomes status 125 ([`ABI_FAILURE_STATUS`]),
//!   as a plain Rust call. The CLI driver, a Rust host linking the
//!   crates, and the thin C shell serving winuxcmd.exe's C++ host
//!   (winuxcmd-ffi) share that one contract (#1998).
//!
//! GNU C coreutils is the semantic specification; wording of stderr may
//! deviate (recorded by the differential gate), but stdout bytes and exit
//! status must match GNU byte-for-byte on platform-neutral cases.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

pub use quote::{quoteaf, quotef};

pub mod host;
pub mod i18n;
pub mod locale;
pub mod page;
pub mod path;
pub mod quote;
pub mod stream;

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

/// The host's standard-stream classification, answered by
/// [`host::HostServices::stdio`].
///
/// A `dyn Read`/`dyn Write` carries no handle identity, and the shape
/// contract forbids a command from asking the process for its stdio
/// handles (the #1487 red line), so the `isatty` facts GNU reads from
/// fd 0/1/2 arrive as metadata — the same injection tier as [`StdinMeta`].
/// The default is "no console": an ABI-injected stdin is a finite byte
/// buffer and the captured stdout/stderr are buffers, neither of which can
/// be a terminal.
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

/// Console geometry supplied by a host for its injected terminal.
/// A zero dimension falls back to LINES/COLUMNS and then 24x80.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConsoleSize {
    pub width: usize,
    pub height: usize,
}

impl ConsoleSize {
    pub const fn unknown() -> Self {
        Self {
            width: 0,
            height: 0,
        }
    }

    pub const fn new(width: usize, height: usize) -> Self {
        Self { width, height }
    }

    /// GNU less's fallback chain: measured size, environment, 24x80.
    pub fn resolve(self, env: &dyn EnvSource) -> (usize, usize) {
        let height = if self.height > 0 {
            self.height
        } else {
            env.get("LINES")
                .and_then(|v| v.to_string_lossy().trim().parse::<usize>().ok())
                .filter(|&n| n > 0)
                .unwrap_or(24)
        };
        let width = if self.width > 0 {
            self.width
        } else {
            env.get("COLUMNS")
                .and_then(|v| v.to_string_lossy().trim().parse::<usize>().ok())
                .filter(|&n| n > 0)
                .unwrap_or(80)
        };
        (width, height)
    }
}

/// GNU's `fstat(STDIN_FILENO)` classes, as far as Windows can tell them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StdinKind {
    /// redirected regular file (S_ISREG): followed by descriptor
    Disk,
    /// pipe / FIFO: `-f` is ignored for it (POSIX, tail.c
    /// ignore_fifo_and_pipe)
    #[default]
    Pipe,
    /// an interactive console (isatty)
    Console,
    /// other character device (NUL): tailable, never yields data
    CharDev,
    /// no usable handle (unit tests inject this): treated like a pipe
    Unknown,
}

/// What GNU learns from `fstat(0)` and the stdin fd itself, answered by
/// [`host::HostServices::stdin_meta`] (`tail -f -` is the consumer).
///
/// The library never touches the process stdin handle (the shape
/// contract's red line: no `GetStdHandle`, no fd 0 in the library): the
/// HOST classifies the source and, for a redirected regular file, hands
/// the follow target's path. The consumed offset is NOT part of the
/// metadata — it is what the command's own injected reads consumed
/// (`read_to_end` of `io.stdin`), mirroring GNU's fd position after the
/// initial dump.
///
/// [`StdinMeta::pipe_stream`] (the `Default`) is the honest description of
/// an ABI-injected stdin: a finite byte stream (v1 hands one whole buffer;
/// the v2 callback reaches the end of the host's feed), which is GNU's
/// pipe/FIFO class — POSIX `ignore_fifo_and_pipe` drops it from a follow
/// set, so `tail -f` on it dumps and exits exactly like `printf x | tail
/// -f`. A host that knows more answers the real class: the CLI driver
/// composes it from its process handles; the C ABI has no metadata channel
/// yet (the host_v4 `stdin_meta` item, DOCS/2.0-abi-stdin-meta-design.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StdinMeta {
    pub kind: StdinKind,
    /// Regular-file stdin: the file the host's stdin reads from, so `-f -`
    /// can follow it by descriptor (tail.c follows fd 0 when fstat says
    /// S_ISREG). None = the source is not followable under injection; the
    /// run then treats it as consumed input that cannot grow.
    pub follow_path: Option<PathBuf>,
}

impl StdinMeta {
    /// The hostless default: an injected finite stream (pipe class).
    pub fn pipe_stream() -> StdinMeta {
        StdinMeta {
            kind: StdinKind::Pipe,
            follow_path: None,
        }
    }
}

/// Explicit environment access. `entries()` returns the environ in the
/// order the caller provides (GNU iterates `environ[]` order, not sorted).
pub trait EnvSource {
    fn get(&self, key: &str) -> Option<OsString>;
    fn entries(&self) -> Vec<(OsString, OsString)>;
}

/// Explicit execution context: the cwd the command must assume, the
/// environment it may read, and the host that answers for the injected
/// streams. Nothing else is inherited.
pub struct Ctx<'e> {
    pub cwd: PathBuf,
    pub env: &'e dyn EnvSource,
    /// Per-invocation host services: message catalog lookup plus the facts
    /// about the injected streams (terminal classes, stdin class, stdout
    /// retiming). Defaults to [`host::DEFAULT_HOST`] — no catalog (English
    /// fallbacks everywhere) and the captured-stream defaults.
    pub host: &'e dyn host::HostServices,
}

impl<'e> Ctx<'e> {
    /// Context with the default (empty) host: every message lookup misses
    /// and callers use their compiled-in English fallback; the streams are
    /// described as captured buffers (no terminal, pipe-class stdin,
    /// untimable stdout).
    pub fn new(cwd: PathBuf, env: &'e dyn EnvSource) -> Self {
        Self::with_host(cwd, env, &host::DEFAULT_HOST)
    }

    /// Context with an explicit host (injected catalog, a host's stream
    /// facts, a test map).
    pub fn with_host(
        cwd: PathBuf,
        env: &'e dyn EnvSource,
        host: &'e dyn host::HostServices,
    ) -> Self {
        Ctx { cwd, env, host }
    }
}

/// Command return type. `Ok(status)` is the GNU exit status.
/// `Err` is reserved for ABI-level IO failure on an injected handle: the
/// boundary maps a broken pipe (`EPIPE` / `ERROR_BROKEN_PIPE` /
/// `ERROR_NO_DATA`) to [`SIGPIPE_STATUS`] (141, GNU's `SIGPIPE` death) and
/// any other handle IO error to [`ABI_FAILURE_STATUS`] (125).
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

/// Status every host reports when a command panics or hits a non-pipe IO
/// error on its handles ([`run_contained`]). 125 is GNU's "internal/abnormal"
/// convention.
pub const ABI_FAILURE_STATUS: u32 = 125;

/// Status every host reports when a command terminates due to a broken
/// downstream pipe (`EPIPE` / `ERROR_BROKEN_PIPE` / `ERROR_NO_DATA`).
/// Matches GNU's default `SIGPIPE` termination (`128 + 13`).
pub const SIGPIPE_STATUS: u32 = 128 + 13;

/// Whether `e` represents a broken downstream pipe (`ErrorKind::BrokenPipe`,
/// plus Win32 `ERROR_BROKEN_PIPE` (109) and `ERROR_NO_DATA` (232) on Windows).
pub fn is_broken_pipe(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::BrokenPipe {
        return true;
    }
    #[cfg(windows)]
    if matches!(e.raw_os_error(), Some(109) | Some(232)) {
        return true;
    }
    false
}

/// The WinuxCmd product version ("x.y.z"), derived from the repository's
/// PROJECT_VERSION file by this crate's build script — never a hardcoded
/// copy. Commands that own their own version output (util-linux style
/// -V one-liners) format with this constant so a release bump cannot
/// leave a stale number behind (fix/version-banner-232: whereis printed
/// "1.0" while the product was 1.2.4).
pub const PRODUCT_VERSION: &str = env!("WINUXCMD_PRODUCT_VERSION");

/// A library command: explicit arguments, injected IO, explicit context.
/// Every row of the command registry (`winux_cmds::registry()`) has this
/// shape.
pub type CmdFn = fn(&[OsString], &mut Io, &Ctx) -> CmdResult;

/// How one contained run ended ([`run_contained`]).
#[derive(Debug)]
pub enum Outcome {
    /// `Ok(status)`: the command's own exit status.
    Status(u32),
    /// `Err(CmdError::Io)`: an injected handle failed under the command.
    Io(std::io::Error),
    /// The command panicked; the unwind stopped at [`run_contained`].
    Panic,
}

impl Outcome {
    /// The exit status every host reports: the command's own status,
    /// [`SIGPIPE_STATUS`] (141) for a broken downstream pipe, or
    /// [`ABI_FAILURE_STATUS`] (125) for any other broken handle or a panic.
    pub fn status(&self) -> u32 {
        match self {
            Outcome::Status(status) => *status,
            Outcome::Io(e) if is_broken_pipe(e) => SIGPIPE_STATUS,
            Outcome::Io(_) | Outcome::Panic => ABI_FAILURE_STATUS,
        }
    }
}

/// Run one command under the boundary contract every host shares (#1998):
/// `Ok(status)` is the status, a broken-pipe `Err(CmdError::Io)` ends as
/// [`SIGPIPE_STATUS`] (141), and any other `Err(CmdError::Io)` or a panic
/// ends as [`ABI_FAILURE_STATUS`] (125) — the panic is caught HERE, so it
/// never unwinds
/// into the caller. A Rust host linking the crates gets the same contract
/// the C shell (winuxcmd-ffi) returns, as a plain trait call instead of C
/// serialization.
///
/// `AssertUnwindSafe` is sound for this shape: after a panic the caller
/// only sees the [`Outcome`]; whatever the command wrote through the
/// injected handles before it panicked stays there, exactly like output a
/// crashing process already flushed. Flushing the writers stays with the
/// caller (they are the caller's handles).
pub fn run_contained(cmd: CmdFn, args: &[OsString], io: &mut Io, ctx: &Ctx) -> Outcome {
    match catch_unwind(AssertUnwindSafe(|| cmd(args, io, ctx))) {
        Ok(Ok(status)) => Outcome::Status(status),
        Ok(Err(CmdError::Io(e))) => Outcome::Io(e),
        Err(_) => Outcome::Panic,
    }
}

/// How a program's family prefixes the `Try '<prog> --help' …` hint that GNU
/// prints after a usage diagnostic. The wording is family-specific and was
/// probed command-by-command against the Ubuntu 24.04 oracles (2026-12-06):
///
/// * [`TryHelpFamily::Bare`] — coreutils (`ls`, `cat`, `mv`, …), findutils
///   (`xargs`), grep and util-linux (`rev`, `col`, `hexdump`) print
///   `Try '<prog> --help' for more information.` with no program-name prefix.
/// * [`TryHelpFamily::Prefixed`] — **diffutils** (`cmp`, and the upcoming
///   `diff`/`diff3`/`sdiff` ports) print `<prog>: Try '<prog> --help' …`,
///   because their `try_help` is `error (0, 0, …)`-wrapped and carries the
///   program name like every other diffutils diagnostic.
///
/// A rust2 command picks its family once (in its entry point) and passes it
/// to [`usage_error_in`] / `argopt::rejected_short_h_in`; the rule lives only
/// here, so `diff` inherits it instead of growing a copy.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TryHelpFamily {
    /// `<prog>: <msg>\nTry '<prog> --help' for more information.`
    #[default]
    Bare,
    /// `<prog>: <msg>\n<prog>: Try '<prog> --help' for more information.`
    Prefixed,
}

/// Write a GNU-style usage diagnostic to stderr:
/// `<prog>: <msg>\nTry '<prog> --help' for more information.\n`
///
/// `msg` is the caller's already-rendered diagnostic; shared messages go
/// through [`i18n::tr!`] at the call site. The trailing try-help line is
/// itself a catalog string (`common.try_help`, the key the C++ side has
/// always used), so every caller gets the translation for free: the host
/// lookup wins, otherwise the English line is rendered from `prog`.
///
/// This is [`usage_error_in`] with [`TryHelpFamily::Bare`] — correct for
/// coreutils/findutils/grep/util-linux. A diffutils command calls
/// [`usage_error_in`] with [`TryHelpFamily::Prefixed`] instead.
///
/// Wording is recorded by the gate, not gated byte-for-byte (GNU quotes with
/// Unicode quotation marks; we use ASCII quotes on stderr).
pub fn usage_error(ctx: &Ctx, io: &mut Io, prog: &str, msg: &str) -> std::io::Result<()> {
    usage_error_in(ctx, io, prog, msg, TryHelpFamily::Bare)
}

/// [`usage_error`] with an explicit program-family hint prefix. This is the
/// single place the family rule lives; see [`TryHelpFamily`].
pub fn usage_error_in(
    ctx: &Ctx,
    io: &mut Io,
    prog: &str,
    msg: &str,
    family: TryHelpFamily,
) -> std::io::Result<()> {
    writeln!(io.stderr, "{prog}: {msg}")?;
    let hint = try_help(ctx, prog);
    match family {
        TryHelpFamily::Bare => writeln!(io.stderr, "{hint}"),
        TryHelpFamily::Prefixed => writeln!(io.stderr, "{prog}: {hint}"),
    }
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

    /// Context bound to a fresh scratch directory (caller removes it).
    pub struct ScratchCtx {
        pub dir: PathBuf,
        pub env: MapEnv,
    }

    impl ScratchCtx {
        pub fn new(tag: &str) -> Self {
            // Uniqueness = process id + a per-process counter. The clock
            // alone is NOT unique: Windows SystemTime advances in coarse
            // ticks (up to ~15.6 ms granularity), so parallel test threads
            // that build scratch dirs back-to-back can observe the SAME
            // timestamp — two ScratchCtx instances then share one
            // directory, and whichever test finishes first deletes the
            // other's files mid-run (remove_dir_all in Drop). The CI
            // `csplit::tests::prefix_digits_suffix_format` rc-1 flake was
            // exactly that shape: the successor run's ENOENT surfaced as a
            // nonzero command status. pid separates concurrent cargo test
            // processes; the counter separates threads within one.
            use std::sync::atomic::{AtomicU64, Ordering};
            static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "winux-cmds-test-{}-{}-{}",
                tag,
                std::process::id(),
                SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed),
            ));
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

        /// Unix scratch directories already use POSIX absolute paths.
        #[cfg(unix)]
        pub fn posix(&self) -> String {
            self.dir.to_str().expect("UTF-8 glob fixture path").to_owned()
        }

        /// The MSYS/Git-Bash drive spelling of this scratch directory
        /// (`C:\Users\...` -> `/c/Users/...`). That is the dialect rubash
        /// hands its applets, and the one the operand boundary folds
        /// (`winux_core::path::normalize_operand`); tests that pin a
        /// POSIX-style ABSOLUTE glob build their pattern from it. The bare
        /// `/x/...` form is chosen over `/tmp/...` on purpose: the tmp
        /// namespace maps through TMPDIR and would exercise that mapper
        /// instead of the drive dialect.
        #[cfg(not(unix))]
        pub fn posix(&self) -> String {
            let native = self.dir.to_string_lossy().replace('\\', "/");
            let b = native.as_bytes();
            assert!(
                b.len() >= 3 && b[1] == b':' && b[0].is_ascii_alphabetic(),
                "scratch dir is not an absolute drive path: {native}"
            );
            format!("/{}{}", (b[0] as char).to_ascii_lowercase(), &native[2..])
        }
    }

    impl Drop for ScratchCtx {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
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
    fn usage_error_family_hint_prefix() {
        // #2030/Item204: the Try line is family-specific. Bare = coreutils/
        // findutils/grep/util-linux (the default), Prefixed = diffutils
        // (cmp, later diff/diff3/sdiff). Probed against the Ubuntu 24.04
        // oracles on 2026-12-06.
        let env = MapEnv::new();
        let ctx = Ctx::new(PathBuf::from("wd"), &env);

        // The default helper is Bare: every existing coreutils caller keeps
        // its bytes.
        let mut io = MemIo::new("");
        usage_error(&ctx, &mut io.split(), "ls", "bad option").unwrap();
        assert_eq!(
            io.err(),
            "ls: bad option\nTry 'ls --help' for more information.\n"
        );

        // Prefixed repeats the program name on the hint line (diffutils).
        let mut io = MemIo::new("");
        usage_error_in(
            &ctx,
            &mut io.split(),
            "cmp",
            "missing operand",
            TryHelpFamily::Prefixed,
        )
        .unwrap();
        assert_eq!(
            io.err(),
            "cmp: missing operand\ncmp: Try 'cmp --help' for more information.\n"
        );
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

#[cfg(test)]
mod tests {
    use super::test_support::{os, MemIo};
    use super::*;

    fn says_hi(_args: &[OsString], io: &mut Io, _ctx: &Ctx) -> CmdResult {
        writeln!(io.stdout, "hi")?;
        Ok(3)
    }

    fn broken_handle(_args: &[OsString], io: &mut Io, _ctx: &Ctx) -> CmdResult {
        writeln!(io.stderr, "before")?;
        Err(CmdError::Io(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "injected handle closed",
        )))
    }

    fn panics_midway(_args: &[OsString], io: &mut Io, _ctx: &Ctx) -> CmdResult {
        writeln!(io.stdout, "partial")?;
        panic!("library bug");
    }

    fn contained(cmd: CmdFn) -> (Outcome, String, String) {
        let env = MapEnv::new();
        let ctx = Ctx::new(PathBuf::from("wd"), &env);
        let mut io = MemIo::new("");
        let outcome = run_contained(cmd, &os(&["x"]), &mut io.split(), &ctx);
        (outcome, io.out(), io.err())
    }

    #[test]
    fn contained_run_reports_the_command_status() {
        let (outcome, out, err) = contained(says_hi);
        assert!(matches!(outcome, Outcome::Status(3)), "{outcome:?}");
        assert_eq!(outcome.status(), 3);
        assert_eq!((out.as_str(), err.as_str()), ("hi\n", ""));
    }

    fn other_io_handle(_args: &[OsString], io: &mut Io, _ctx: &Ctx) -> CmdResult {
        writeln!(io.stderr, "before")?;
        Err(CmdError::Io(std::io::Error::other(
            "injected handle failed",
        )))
    }

    #[test]
    fn contained_run_maps_broken_pipe_to_141() {
        let (outcome, _, err) = contained(broken_handle);
        match &outcome {
            Outcome::Io(e) => assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe),
            other => panic!("expected Outcome::Io, got {other:?}"),
        }
        assert_eq!(outcome.status(), SIGPIPE_STATUS);
        assert_eq!(err, "before\n");
    }

    #[test]
    fn contained_run_maps_non_pipe_io_error_to_125() {
        let (outcome, _, err) = contained(other_io_handle);
        match &outcome {
            Outcome::Io(e) => assert_eq!(e.kind(), std::io::ErrorKind::Other),
            other => panic!("expected Outcome::Io, got {other:?}"),
        }
        assert_eq!(outcome.status(), ABI_FAILURE_STATUS);
        assert_eq!(err, "before\n");
    }

    #[test]
    fn contained_run_stops_a_panic_at_the_boundary() {
        // The unwind ends inside run_contained: the caller gets 125 and the
        // bytes the command wrote before the panic, never the unwind.
        let (outcome, out, _) = contained(panics_midway);
        assert!(matches!(outcome, Outcome::Panic), "{outcome:?}");
        assert_eq!(outcome.status(), 125);
        assert_eq!(out, "partial\n");
    }

    #[test]
    fn stdin_meta_default_is_the_pipe_stream() {
        assert_eq!(StdinMeta::default(), StdinMeta::pipe_stream());
        assert_eq!(StdinKind::default(), StdinKind::Pipe);
        assert_eq!(StdioMeta::default(), StdioMeta::pipe());
    }
}
