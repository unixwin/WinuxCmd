//! winuxcmd-ffi: the thin C shell over the canonical Rust API (#1998).
//!
//! The command library's API is Rust: [`winux_cmds::run`]`(name, args,
//! &mut Io, &Ctx)` with injected IO and an explicit context. A Rust host
//! (niu) links `winux-cmds` and calls that directly; it never needs this
//! crate. This crate exists only because winuxcmd.exe's host is C++, so an
//! `extern "C"` boundary is still needed inside the one statically linked
//! image (a staticlib; the cdylib experiment is gone — #1487/niubash#727
//! traced the FFI breakage to exactly that DLL/load-time boundary).
//!
//! Every export has the same thin shape and owns no command logic:
//! 1. decode the C inputs into owned Rust values — argv/envp/cwd as UTF-8
//!    strings, stdin as a `Read` (the v1 whole buffer, copied once; the
//!    v2 pull callback through [`StreamReader`]);
//! 2. call the canonical API with a `Ctx`/`Io` built from them: dispatch,
//!    the 125 contract (panic, broken handle) and the host facts all live
//!    there, shared with every other host;
//! 3. hand the captured stdout/stderr back as Rust-owned [`CBuf`]s.
//!
//! The whole body of every export runs under [`contain`], so not even the
//! decoding can unwind into the C++ host.
//!
//! ABI rules per #1488 ("ABI 面只传显式句柄/缓冲，不传环境状态"): everything
//! the command sees arrives as arguments; no CRT fd binding, no process
//! stdio access, no thread-locals — the #1487 lesson. The streaming entry
//! (v2) keeps the same red line: the host reads its own console/pipe and
//! hands over plain byte buffers through the callback.
//!
//! The v1/v2 entries carry no host stream facts (terminal classes,
//! stdin class, console size), so runs through them get the default
//! host — the honest description of captured buffers. The v4 entry
//! ([`winuxcmd_run_v4`], #2127) adds the [`HostV4`] table: the host
//! answers for the streams it injected (tty class of fd 0/1/2, console
//! geometry, the `fstat(0)` class and follow path of stdin) and may
//! register live write callbacks so an interactive command's output
//! reaches its terminal during the run instead of after it. The design
//! record is DOCS/2.0-abi-stdin-meta-design.md; stdout retiming
//! (`touch -`) is not part of the table and keeps the default answer.
//!
//! Status contract: the command's status; 141
//! ([`winux_core::SIGPIPE_STATUS`]) on broken downstream pipe; 125
//! ([`winux_core::ABI_FAILURE_STATUS`]) on panic, non-pipe handle IO error,
//! unknown command or invalid host input (NULL name/cwd/argv slot/output slot); v2
//! host-stops-feeding -> 124 ([`StreamReader::status_for`]).
//!
//! Versioning: ABI 3 preserves main's twelve-argument streaming entry,
//! including its optional manual-page callbacks. The C++ header and bridge
//! use the same version; the canonical Rust API does not alter that ABI.

use std::ffi::{c_char, c_int, c_void, CStr, OsString};
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(not(test))]
use std::sync::Once;

use winux_core::host::HostServices;
use winux_core::page::{NameListFn, PageFn, PageSource};
use winux_core::stream::{StreamReadFn, StreamReader, StreamWriteFn, StreamWriter};
use winux_core::{
    ConsoleSize, Ctx, Io, MapEnv, Outcome, StdinKind, StdinMeta, StdioMeta, ABI_FAILURE_STATUS,
};

/// The `HostServices` one ABI run hands its command: the stream facts
/// the host declared plus its page source for this invocation. Standalone ABI users have no
/// catalog. Only the experimental static product shares its host's messages.
struct RunHost {
    stdio: StdioMeta,
    console_size: ConsoleSize,
    stdin_meta: StdinMeta,
    page_source: PageSource,
}

impl RunHost {
    /// The v1/v2/v3 host: captured buffers everywhere (no terminal,
    /// pipe-class stdin), only the page source is the caller's.
    fn captured(page_source: PageSource) -> Self {
        RunHost {
            stdio: StdioMeta::pipe(),
            console_size: ConsoleSize::unknown(),
            stdin_meta: StdinMeta::pipe_stream(),
            page_source,
        }
    }
}

impl HostServices for RunHost {
    #[cfg(winuxcmd_embedded_catalog)]
    fn message(&self, key: &str) -> Option<&str> {
        // Private static link only. No change to HostV4 or the exported ABI.
        unsafe extern "C" {
            fn winuxcmd_internal_catalog_message(
                key: *const u8,
                len: usize,
                size: *mut usize,
            ) -> *const u8;
        }
        let mut size = 0;
        // SAFETY: the host reads the key only during the call and writes one
        // usize. It returns null or a view into the immutable C++ catalog,
        // initialized once and alive throughout every synchronous command.
        let ptr = unsafe { winuxcmd_internal_catalog_message(key.as_ptr(), key.len(), &mut size) };
        if ptr.is_null() || size == 0 || size > isize::MAX as usize {
            return None;
        }
        // SAFETY: the returned string is contiguous and stable as above.
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, size) }).ok()
    }

    fn page_source(&self) -> PageSource {
        self.page_source
    }

    fn stdio(&self) -> StdioMeta {
        self.stdio
    }

    fn console_size(&self) -> ConsoleSize {
        self.console_size
    }

    fn stdin_meta(&self) -> StdinMeta {
        self.stdin_meta.clone()
    }
}

#[cfg(test)]
mod boundary_tests;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod panic_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod tests;

/// The status for "the boundary could not run the command".
const FAILURE: c_int = ABI_FAILURE_STATUS as c_int;

/// Opaque byte buffer handed back to the host. Freed with
/// `winuxcmd_free_buf`.
#[repr(C)]
pub struct CBuf {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl CBuf {
    fn empty() -> CBuf {
        CBuf {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        }
    }

    fn from_vec(mut v: Vec<u8>) -> CBuf {
        if v.is_empty() {
            return CBuf::empty();
        }
        let cap = v.capacity();
        let ptr = v.as_mut_ptr();
        let len = v.len();
        std::mem::forget(v);
        CBuf { ptr, len, cap }
    }
}

// S5: `contain` and `winux_core::run_contained` rely on catch_unwind. Under
// panic = "abort" a panic kills the host and skips console-mode restoration.
#[cfg(panic = "abort")]
compile_error!("winuxcmd-ffi requires panic = \"unwind\"");

/// Message of the most recent contained panic, for `winuxcmd_take_panic_note`.
/// A process-global slot (not a thread-local: module rule), valid under the
/// single-threaded host model.
static PANIC_NOTE: Mutex<Option<String>> = Mutex::new(None);

#[cfg_attr(test, allow(dead_code))]
fn note_panic(text: String) {
    if let Ok(mut slot) = PANIC_NOTE.lock() {
        *slot = Some(text);
    }
}

fn clear_panic_note() {
    if let Ok(mut slot) = PANIC_NOTE.lock() {
        *slot = None;
    }
}

#[cfg(not(test))]
static PANIC_HOOK: Once = Once::new();

/// Replace the default hook (it writes to the process's real fd 2, bypassing
/// capture and corrupting a raw-mode screen) with one that records the
/// message. Not installed under `cargo test`, where the default hook is what
/// reports test failures.
#[cfg(not(test))]
fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let payload = info.payload();
            let msg = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_string());
            note_panic(match info.location() {
                Some(l) => format!("{msg} at {}:{}", l.file(), l.line()),
                None => msg,
            });
        }));
    });
}

#[cfg(test)]
fn install_panic_hook() {}

/// Run an export's body with every panic stopped here: the export returns
/// `fallback` instead of unwinding into the C++ host.
fn contain<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    install_panic_hook();
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

/// One decoded run request: owned copies of the explicit C inputs.
struct Call {
    name: String,
    args: Vec<OsString>,
    env: MapEnv,
    cwd: PathBuf,
}

/// Rust-owned result, including bytes written before a contained panic.
struct Capture {
    outcome: Outcome,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Capture {
    /// Publish only completed captures to the C host. The Rust run retains
    /// its partial bytes; the C ABI keeps both caller slots untouched on panic.
    ///
    /// # Safety
    /// Both output slots were validated by Call::decode and remain writable.
    unsafe fn publish(self, stdout_buf: *mut CBuf, stderr_buf: *mut CBuf) -> Outcome {
        if !matches!(self.outcome, Outcome::Panic) {
            *stdout_buf = CBuf::from_vec(self.stdout);
            *stderr_buf = CBuf::from_vec(self.stderr);
        }
        self.outcome
    }
}

impl Call {
    /// Decode the explicit host inputs. `None` on a NULL name, cwd, argv
    /// slot or output slot.
    ///
    /// # Safety
    /// The non-NULL pointers follow the [`winuxcmd_run`] contract.
    unsafe fn decode(
        name: *const c_char,
        argc: c_int,
        argv: *const *const c_char,
        envp: *const *const c_char,
        cwd: *const c_char,
        stdout_buf: *mut CBuf,
        stderr_buf: *mut CBuf,
    ) -> Option<Call> {
        if name.is_null() || cwd.is_null() || stdout_buf.is_null() || stderr_buf.is_null() {
            return None;
        }
        Some(Call {
            name: c_str(name),
            args: host_args(argc, argv)?,
            env: host_env(envp),
            cwd: PathBuf::from(c_str(cwd)),
        })
    }

    /// Dispatch through the canonical API into arbitrary sinks.
    /// `None` = not a library command.
    fn execute(
        &self,
        stdin: &mut dyn Read,
        host: &dyn HostServices,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Option<Outcome> {
        let ctx = Ctx::with_host(self.cwd.clone(), &self.env, host);
        let mut io = Io::new(stdin, out, err);
        let run = winux_cmds::run;
        // Test commands use the same containment boundary as registry commands,
        // rather than panicking outside the canonical API under the outer guard.
        #[cfg(test)]
        let run =
            |name: &str, args: &[OsString], io: &mut Io, ctx: &Ctx| match panic_tests::lookup(name)
            {
                Some(cmd) => Some(winux_core::run_contained(cmd, args, io, ctx)),
                None => run(name, args, io, ctx),
            };
        run(&self.name, &self.args, &mut io, &ctx)
    }

    /// Run through the canonical API, retaining all captured bytes in Rust.
    /// `None` = not a library command. C buffer publication is a separate step.
    fn run(self, stdin: &mut dyn Read, page_source: PageSource) -> Option<Capture> {
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let outcome = self.execute(
            stdin,
            &RunHost::captured(page_source),
            &mut out,
            &mut err,
        )?;
        Some(Capture {
            outcome,
            stdout: out,
            stderr: err,
        })
    }
}

/// A host C string as owned UTF-8 (lossy, like every string the ABI
/// decodes).
unsafe fn c_str(p: *const c_char) -> String {
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

/// Host argv span (`argc` NUL-terminated UTF-8 strings, argv[0] NOT
/// included) as owned OsStrings. `None` on a NULL slot, or a NULL `argv`
/// with `argc > 0`.
unsafe fn host_args(argc: c_int, argv: *const *const c_char) -> Option<Vec<OsString>> {
    let count = usize::try_from(argc).unwrap_or(0);
    if count == 0 {
        return Some(Vec::new());
    }
    if argv.is_null() {
        return None;
    }
    (0..count)
        .map(|i| {
            let p = *argv.add(i);
            (!p.is_null()).then(|| OsString::from(c_str(p)))
        })
        .collect()
}

/// Host environment: a NULL-terminated `name=value` array (NULL = empty
/// environment), in the host's order; entries without `=` are skipped.
unsafe fn host_env(envp: *const *const c_char) -> MapEnv {
    let mut env = MapEnv::new();
    if envp.is_null() {
        return env;
    }
    let mut i = 0;
    loop {
        let p = *envp.add(i);
        if p.is_null() {
            break;
        }
        if let Some((key, value)) = c_str(p).split_once('=') {
            env.vars.push((OsString::from(key), OsString::from(value)));
        }
        i += 1;
    }
    env
}

/// ABI surface version, bumped on signature changes.
///
/// 2 since the C++ side adopted `winuxcmd_run_stream`. 3 since that entry
/// gained the `man` page-source parameters (`page`/`names`/`page_user_data`,
/// #1488 man lane): the C++ mirror `src/shared/rust2_abi.h` changed in the
/// same commit and the bridge refuses a mismatch, so an old header cannot
/// call a new library with the wrong argument count. 4 since the additive
/// `winuxcmd_run_v4` entry and its `HostV4` facts table (#2127): the v1/v2
/// symbols and semantics are unchanged, but the bridge adopts the new
/// entry for every run, so header and library still bump together.
#[no_mangle]
pub extern "C" fn winuxcmd_abi_version() -> c_int {
    4
}

/// Run command `name` with explicit argv/env/cwd and an explicit whole
/// stdin buffer (ABI v1).
///
/// * `argv` has `argc` C strings (the command's own arguments, argv[0] not
///   included).
/// * `envp` is a NULL-terminated array of `name=value` C strings (may be
///   NULL for an empty environment).
/// * `cwd` is the working directory the command assumes.
/// * `stdin_buf`/`stdin_len` is the input bytes (may be NULL/0).
/// * `stdout_buf`/`stderr_buf` receive the collected bytes; free them with
///   `winuxcmd_free_buf`.
///
/// Returns the command's status code, or 125 on panic / handle IO error /
/// unknown command / invalid host input. A contained panic leaves both
/// caller output slots untouched; only Rust callers retain partial output.
///
/// # Safety
/// Every non-NULL pointer must be valid for the whole call: `name`, `cwd`
/// and the `argc` argv slots and the envp entries are NUL-terminated
/// strings, `stdin_buf` holds `stdin_len` readable bytes, and the output
/// slots are writable `CBuf`s.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_run(
    name: *const c_char,
    argc: c_int,
    argv: *const *const c_char,
    envp: *const *const c_char,
    cwd: *const c_char,
    stdin_buf: *const u8,
    stdin_len: usize,
    stdout_buf: *mut CBuf,
    stderr_buf: *mut CBuf,
) -> c_int {
    contain(FAILURE, || {
        let Some(call) = Call::decode(name, argc, argv, envp, cwd, stdout_buf, stderr_buf) else {
            return FAILURE;
        };
        let input: Vec<u8> = if stdin_buf.is_null() || stdin_len == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(stdin_buf, stdin_len).to_vec()
        };
        let mut reader = std::io::Cursor::new(input);
        call.run(&mut reader, PageSource::none())
            .map_or(FAILURE, |capture| {
                capture.publish(stdout_buf, stderr_buf).status() as c_int
            })
    })
}

/// Run command `name` with stdin arriving through a host pull callback
/// (ABI v2, additive; #1488 #1550). See the module docs and
/// rust2/README.md "Streaming stdin ABI" for the full contract.
///
/// * `stdin_read`/`stdin_user_data` — the host's "fill this buffer"
///   callback and its opaque context. NULL `stdin_read` means empty stdin
///   (same as `stdin_buf == NULL` in v1). The callback returns bytes
///   filled (partial reads legal), 0 on EOF, -1 when the host stops
///   feeding (timeout), -2 on host read failure.
/// * stdout/stderr keep the v1 shape: Rust-owned buffers freed with
///   `winuxcmd_free_buf`.
///
/// Status: the command's status code; **124 when the host returned -1**
/// (GNU `timeout(1)` convention) even if the command swallowed the read
/// error; 125 on panic / handle IO error / unknown command / invalid host
/// input.
///
/// Buffer ownership: the callback's `buf` is host-owned and borrowed only
/// for the duration of one invocation; Rust never stores the pointer.
/// Threading: the callback is invoked synchronously on the caller's thread
/// (single-threaded model; the wrapper is `!Send + !Sync`).
///
/// # Safety
/// The [`winuxcmd_run`] pointer rules, plus: `stdin_read` (when non-NULL)
/// is callable with `stdin_user_data` for the whole call.
/// `page_source` (#1488 man lane) is the additive page/registry seam: the
/// host may supply a `page(name)` callback (and, optionally, a names
/// callback) so `man` reads the C++ REGISTER metadata, which the Rust
/// library cannot see. It is nullable and per-invocation; a NULL source is
/// the supported default (the driver and the ABI default), and `man` then
/// answers from `winux_cmds::registry` for existence only. The C++ caller
/// passes NULL unless it is driving `man`.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_run_stream(
    name: *const c_char,
    argc: c_int,
    argv: *const *const c_char,
    envp: *const *const c_char,
    cwd: *const c_char,
    stdin_read: Option<StreamReadFn>,
    stdin_user_data: *mut c_void,
    stdout_buf: *mut CBuf,
    stderr_buf: *mut CBuf,
    page: Option<PageFn>,
    names: Option<NameListFn>,
    page_user_data: *mut std::ffi::c_void,
) -> c_int {
    contain(FAILURE, || {
        let Some(call) = Call::decode(name, argc, argv, envp, cwd, stdout_buf, stderr_buf) else {
            return FAILURE;
        };
        let page_source = match page {
            Some(page) => PageSource::Host {
                user_data: page_user_data,
                page,
                names,
            },
            None => PageSource::none(),
        };
        let status = match stdin_read {
            None => {
                let mut empty: &[u8] = &[];
                call.run(&mut empty, page_source)
                    .map(|capture| capture.publish(stdout_buf, stderr_buf).status())
            }
            Some(read_fn) => {
                let mut reader = StreamReader::new(read_fn, stdin_user_data);
                // The timeout flag is read AFTER the run: the callback
                // fires while the command reads.
                call.run(&mut reader, page_source)
                    .map(|capture| reader.status_for(&capture.publish(stdout_buf, stderr_buf)))
            }
        };
        status.map_or(FAILURE, |s| s as c_int)
    })
}

/// `stdin_kind` values for [`HostV4`] (the C mirror is in rust2_abi.h).
pub const STDIN_UNSPECIFIED: u32 = 0;
pub const STDIN_PIPE: u32 = 1;
pub const STDIN_DISK: u32 = 2;
pub const STDIN_CONSOLE: u32 = 3;
pub const STDIN_CHARDEV: u32 = 4;
pub const STDIN_UNKNOWN: u32 = 5;

/// The host-facts table for [`winuxcmd_run_v4`] (ABI v4, #2127).
///
/// One snapshot per run (GNU reads `isatty`/`fstat` once at startup):
/// the tty class of the host's fd 0/1/2, the console geometry of its
/// stdout, and what `fstat(0)` says about the stdin it injected. The
/// host answers for the SAME streams it hands over (design doc H1): a
/// DISK `stdin_path` must name the file `stdin_read`/the stdin buffer
/// actually reads from, from offset 0 — a host that cannot promise that
/// declines by passing PIPE (or a NULL table, which is all defaults).
///
/// `size` is `sizeof(HostV4)`; fields beyond `size` read as defaults,
/// so a shorter (older) table still works. `stdout_write` /
/// `stderr_write` are the live-output callbacks: when one is non-NULL,
/// that stream's bytes go to the callback during the run and the
/// corresponding capture buffer stays empty; NULL keeps the v1 capture
/// shape for that stream.
#[repr(C)]
pub struct HostV4 {
    pub size: usize,
    /// Bit i (0, 1, 2) set when the host's fd i is a terminal.
    pub stdio_tty: u32,
    /// Console columns of the host's stdout (0 = unknown).
    pub console_width: u32,
    /// Console rows of the host's stdout (0 = unknown).
    pub console_height: u32,
    /// One of the `STDIN_*` constants.
    pub stdin_kind: u32,
    /// UTF-16 path of a DISK stdin (borrowed for the run; may be NULL).
    pub stdin_path: *const u16,
    /// Length of `stdin_path` in UTF-16 code units (no terminator).
    pub stdin_path_len: usize,
    pub stdout_write: Option<StreamWriteFn>,
    pub stdout_user_data: *mut c_void,
    pub stderr_write: Option<StreamWriteFn>,
    pub stderr_user_data: *mut c_void,
}

/// Read the field at byte `offset` of the caller's table when the
/// advertised `size` covers it in full; `None` — the field's default —
/// otherwise. Every read goes through the raw base pointer: the caller
/// may have allocated only the covered prefix, so no `&HostV4` is ever
/// formed over the whole struct.
///
/// # Safety
/// `base` points at a table laid out as `HostV4` whose first field is
/// its own byte size; `offset` and `T` describe one of its fields.
unsafe fn covered<T: Copy>(base: *const u8, size: usize, offset: usize) -> Option<T> {
    (size >= offset + std::mem::size_of::<T>())
        .then(|| unsafe { base.add(offset).cast::<T>().read_unaligned() })
}

/// The `size` field heading the caller's table (every table, prefix or
/// not, starts with it).
///
/// # Safety
/// `host` is non-NULL and readable for at least the `size` field.
unsafe fn table_size(host: *const HostV4) -> usize {
    unsafe { host.cast::<usize>().read_unaligned() }
}

/// Decode the facts table into the run's host. A NULL table is the
/// all-defaults host of the v1/v2 entries.
///
/// # Safety
/// A non-NULL `host` points at a `HostV4` (or a shorter prefix laid out
/// the same way) that stays valid for the whole run; `stdin_path` (when
/// non-NULL) holds `stdin_path_len` readable UTF-16 code units.
unsafe fn decode_host(host: *const HostV4, page_source: PageSource) -> RunHost {
    let mut run_host = RunHost::captured(page_source);
    if host.is_null() {
        return run_host;
    }
    let base = host.cast::<u8>();
    let size = unsafe { table_size(host) };
    if let Some(tty) =
        unsafe { covered::<u32>(base, size, std::mem::offset_of!(HostV4, stdio_tty)) }
    {
        run_host.stdio = StdioMeta::with_tty([tty & 1 != 0, tty & 2 != 0, tty & 4 != 0]);
    }
    if let Some(height) =
        unsafe { covered::<u32>(base, size, std::mem::offset_of!(HostV4, console_height)) }
    {
        // Width sits before height in the layout, so a table covering
        // height covers width too; the fallback is only defensive.
        let width =
            unsafe { covered::<u32>(base, size, std::mem::offset_of!(HostV4, console_width)) }
                .unwrap_or(0);
        run_host.console_size = ConsoleSize::new(width as usize, height as usize);
    }
    if let Some(raw_kind) =
        unsafe { covered::<u32>(base, size, std::mem::offset_of!(HostV4, stdin_kind)) }
    {
        let kind = match raw_kind {
            STDIN_DISK => StdinKind::Disk,
            STDIN_CONSOLE => StdinKind::Console,
            STDIN_CHARDEV => StdinKind::CharDev,
            STDIN_UNKNOWN => StdinKind::Unknown,
            // UNSPECIFIED, PIPE, and any future value degrade to the
            // pipe class: a finite stream that is never followed and
            // never hangs (design doc §3.8).
            _ => StdinKind::Pipe,
        };
        let follow_path = if kind == StdinKind::Disk {
            let path = unsafe {
                covered::<*const u16>(base, size, std::mem::offset_of!(HostV4, stdin_path))
            };
            let len = unsafe {
                covered::<usize>(base, size, std::mem::offset_of!(HostV4, stdin_path_len))
            };
            match (path, len) {
                (Some(path), Some(len)) if !path.is_null() && len > 0 => {
                    let units = unsafe { std::slice::from_raw_parts(path, len) };
                    Some(PathBuf::from(decode_utf16_path(units)))
                }
                _ => None,
            }
        } else {
            None
        };
        run_host.stdin_meta = StdinMeta { kind, follow_path };
    }
    run_host
}

/// The live writer for one stream of a v4 run. The callback and its
/// user data are covered INDEPENDENTLY: a prefix that ends between
/// them keeps the callback and passes NULL user data, exactly as the
/// shorter-prefix contract promises.
///
/// # Safety
/// The [`decode_host`] rules for `host`.
unsafe fn live_writer(
    host: *const HostV4,
    write_off: usize,
    data_off: usize,
) -> Option<StreamWriter> {
    if host.is_null() {
        return None;
    }
    let base = host.cast::<u8>();
    let size = unsafe { table_size(host) };
    let write = unsafe { covered::<Option<StreamWriteFn>>(base, size, write_off) }??;
    let user_data =
        unsafe { covered::<*mut c_void>(base, size, data_off) }.unwrap_or(std::ptr::null_mut());
    Some(StreamWriter::new(write, user_data))
}

/// A host-supplied UTF-16 path as an `OsString`, lossless on Windows
/// (paths are not text; unpaired surrogates must survive the trip).
#[cfg(windows)]
fn decode_utf16_path(units: &[u16]) -> OsString {
    std::os::windows::ffi::OsStringExt::from_wide(units)
}

#[cfg(not(windows))]
fn decode_utf16_path(units: &[u16]) -> OsString {
    OsString::from(String::from_utf16_lossy(units))
}

/// Run command `name` with the host-facts table (ABI v4, additive;
/// #2127). Inputs combine the earlier entries: stdin is the whole
/// buffer when `stdin_read` is NULL, else the pull callback (v2 rules,
/// including the 124 status); the page-source seam is v3's. The facts
/// in `host` (NULL = all defaults) describe the streams the host
/// injected, and its live write callbacks, when present, replace the
/// capture buffers stream-by-stream.
///
/// Status: as [`winuxcmd_run_stream`].
///
/// # Safety
/// The [`winuxcmd_run`] and [`winuxcmd_run_stream`] pointer rules, plus
/// the [`decode_host`] rules for `host`.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_run_v4(
    name: *const c_char,
    argc: c_int,
    argv: *const *const c_char,
    envp: *const *const c_char,
    cwd: *const c_char,
    stdin_buf: *const u8,
    stdin_len: usize,
    stdin_read: Option<StreamReadFn>,
    stdin_user_data: *mut c_void,
    host: *const HostV4,
    stdout_buf: *mut CBuf,
    stderr_buf: *mut CBuf,
    page: Option<PageFn>,
    names: Option<NameListFn>,
    page_user_data: *mut c_void,
) -> c_int {
    contain(FAILURE, || {
        let Some(call) = Call::decode(name, argc, argv, envp, cwd, stdout_buf, stderr_buf) else {
            return FAILURE;
        };
        let page_source = match page {
            Some(page) => PageSource::Host {
                user_data: page_user_data,
                page,
                names,
            },
            None => PageSource::none(),
        };
        let run_host = decode_host(host, page_source);
        clear_panic_note();

        let mut out_capture: Vec<u8> = Vec::new();
        let mut err_capture: Vec<u8> = Vec::new();
        let mut out_live = live_writer(
            host,
            std::mem::offset_of!(HostV4, stdout_write),
            std::mem::offset_of!(HostV4, stdout_user_data),
        );
        let mut err_live = live_writer(
            host,
            std::mem::offset_of!(HostV4, stderr_write),
            std::mem::offset_of!(HostV4, stderr_user_data),
        );
        let out_sink: &mut dyn Write = match out_live.as_mut() {
            Some(w) => w,
            None => &mut out_capture,
        };
        let err_sink: &mut dyn Write = match err_live.as_mut() {
            Some(w) => w,
            None => &mut err_capture,
        };

        // Live streams already delivered their bytes during the run;
        // their capture vectors are empty, so publishing them below is
        // a no-op for those streams.
        let status = match stdin_read {
            None => {
                let input: Vec<u8> = if stdin_buf.is_null() || stdin_len == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(stdin_buf, stdin_len).to_vec()
                };
                let mut reader = std::io::Cursor::new(input);
                call.execute(&mut reader, &run_host, out_sink, err_sink)
                    .map(|outcome| {
                        Capture {
                            outcome,
                            stdout: out_capture,
                            stderr: err_capture,
                        }
                        .publish(stdout_buf, stderr_buf)
                        .status()
                    })
            }
            Some(read_fn) => {
                let mut reader = StreamReader::new(read_fn, stdin_user_data);
                call.execute(&mut reader, &run_host, out_sink, err_sink)
                    .map(|outcome| {
                        let outcome = Capture {
                            outcome,
                            stdout: out_capture,
                            stderr: err_capture,
                        }
                        .publish(stdout_buf, stderr_buf);
                        reader.status_for(&outcome)
                    })
            }
        };
        status.map_or(FAILURE, |s| s as c_int)
    })
}

/// Free a buffer handed out by `winuxcmd_run` / `winuxcmd_run_stream`
/// (safe on an empty buffer and on NULL).
///
/// # Safety
/// `buf` is NULL or a `CBuf` this library filled and has not freed since.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_free_buf(buf: *mut CBuf) {
    contain((), || {
        let Some(b) = buf.as_mut() else {
            return;
        };
        if !b.ptr.is_null() && b.cap > 0 {
            drop(Vec::from_raw_parts(b.ptr, b.len, b.cap));
        }
        *b = CBuf::empty();
    })
}

/// Take (and clear) the message of the last contained panic as UTF-8 text
/// (S5). Returns 1 and fills `out` when there is one, else 0. The host calls
/// this after a run that returned 125 so it can say why; free the buffer with
/// `winuxcmd_free_buf`. Additive export: no ABI version bump.
///
/// # Safety
/// `out` is NULL or a writable `CBuf` slot.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_take_panic_note(out: *mut CBuf) -> c_int {
    contain(0, || {
        if out.is_null() {
            return 0;
        }
        let note = PANIC_NOTE.lock().ok().and_then(|mut slot| slot.take());
        match note {
            Some(text) => {
                *out = CBuf::from_vec(text.into_bytes());
                1
            }
            None => 0,
        }
    })
}

/// 1 when `name` is a library command (`winux_cmds::lookup`), else 0.
///
/// # Safety
/// `name` is NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_has_command(name: *const c_char) -> c_int {
    contain(0, || {
        c_int::from(!name.is_null() && winux_cmds::lookup(&c_str(name)).is_some())
    })
}

/// The registry's names as a sorted newline-separated buffer for the
/// host's `man` name-list callback. Free with `winuxcmd_free_buf`.
///
/// # Safety
/// `out` is NULL or a writable `CBuf` slot.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_command_names(out: *mut CBuf) -> c_int {
    contain(0, || {
        if out.is_null() {
            return 0;
        }
        let mut names: Vec<&str> = winux_cmds::registry().iter().map(|&(n, _)| n).collect();
        names.sort_unstable();
        names.dedup();
        let mut text = String::new();
        for name in names {
            text.push_str(name);
            text.push('\n');
        }
        *out = CBuf::from_vec(text.into_bytes());
        1
    })
}

/// Routing query for the grep wire (WinuxCmd #1488 grep lane): 1 when this
/// grep/egrep/fgrep argument vector selects the Perl matcher (`-P`,
/// `--perl-regexp` or `-X perl` as OPTIONS, judged with grep's own
/// getopt_long grammar — GNU argument permutation, `--` ends options,
/// POSIXLY_CORRECT stops at the first operand), else 0 (also on a NULL
/// argv slot).
///
/// The C++ handler routes such invocations to its PCRE2 face
/// (DOCS/2.0-regex-engine-decision.md §6 owner point 2: Perl matching
/// stays C++); every other shape reaches the rust2 library, which
/// implements the BRE/ERE/-F surface. `posixly_correct` is the host's
/// POSIXLY_CORRECT presence — the same flag the library derives from the
/// injected env (grep/mod.rs run), so both engines scan argv identically.
///
/// Additive export (no run-contract change); it does not bump the ABI
/// version independently of the streaming-entry signature.
///
/// # Safety
/// `argv` follows the [`winuxcmd_run`] argv rule.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_grep_uses_perl(
    argc: c_int,
    argv: *const *const c_char,
    posixly_correct: c_int,
) -> c_int {
    contain(0, || match host_args(argc, argv) {
        Some(args) => c_int::from(winux_cmds::grep::uses_perl_with(
            &args,
            posixly_correct != 0,
        )),
        None => 0,
    })
}

/// Determine the pager's first input phase using its own option grammar.
/// Discard diagnostics here. The command emits them once during dispatch.
///
/// # Safety
/// The pointers follow the same rules as winuxcmd_run.
#[no_mangle]
pub unsafe extern "C" fn winuxcmd_pager_stdin_document(
    name: *const c_char,
    argc: c_int,
    argv: *const *const c_char,
    envp: *const *const c_char,
    cwd: *const c_char,
) -> c_int {
    contain(1, || {
        if name.is_null() || cwd.is_null() { return 1; }
        let Some(args) = host_args(argc, argv) else { return 1 };
        let env = host_env(envp);
        let ctx = Ctx::new(c_str(cwd).into(), &env);
        let (mut input, mut out, mut err) = (std::io::empty(), std::io::sink(), std::io::sink());
        let mut io = Io::new(&mut input, &mut out, &mut err);
        c_int::from(match c_str(name).as_str() {
            "less" => winux_cmds::less::stdin_document(&args, &mut io, &ctx),
            "more" => winux_cmds::more::stdin_document(&args, &mut io, &ctx),
            _ => true,
        })
    })
}
