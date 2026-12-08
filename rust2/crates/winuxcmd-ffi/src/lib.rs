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
//! The C ABI carries no host stream facts (terminal classes, stdin class,
//! stdout retiming), so every run gets the default host — the honest
//! description of captured buffers. The planned channel is the host_v4
//! table (DOCS/2.0-abi-stdin-meta-design.md).
//!
//! Status contract: the command's status; 125
//! ([`winux_core::ABI_FAILURE_STATUS`]) on panic, handle IO error, unknown
//! command or invalid host input (NULL name/cwd/argv slot/output slot); v2
//! host-stops-feeding -> 124 ([`StreamReader::status_for`]).
//!
//! Versioning: ABI 3 preserves main's twelve-argument streaming entry,
//! including its optional manual-page callbacks. The C++ header and bridge
//! use the same version; the canonical Rust API does not alter that ABI.

use std::ffi::{c_char, c_int, c_void, CStr, OsString};
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use winux_core::page::{NameListFn, PageFn, PageSource};
use winux_core::stream::{StreamReadFn, StreamReader};
use winux_core::{Ctx, Io, MapEnv, Outcome, ABI_FAILURE_STATUS};

/// The `HostServices` the ABI hands a command: the host's page source for
/// this one invocation, nothing else. Message lookup stays at the default
/// (no catalog), which is the ABI's documented behaviour.
struct DispatchHost {
    page_source: PageSource,
}

impl winux_core::host::HostServices for DispatchHost {
    fn page_source(&self) -> PageSource {
        self.page_source
    }
}

#[cfg(test)]
mod boundary_tests;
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

/// Run an export's body with every panic stopped here: the export returns
/// `fallback` instead of unwinding into the C++ host.
fn contain<T>(fallback: T, body: impl FnOnce() -> T) -> T {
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

    /// Run through the canonical API, retaining all captured bytes in Rust.
    /// `None` = not a library command. C buffer publication is a separate step.
    fn run(self, stdin: &mut dyn Read, page_source: PageSource) -> Option<Capture> {
        let host = DispatchHost { page_source };
        let ctx = Ctx::with_host(self.cwd, &self.env, &host);
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let mut io = Io::new(stdin, &mut out, &mut err);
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
        let outcome = run(&self.name, &self.args, &mut io, &ctx)?;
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
/// call a new library with the wrong argument count.
#[no_mangle]
pub extern "C" fn winuxcmd_abi_version() -> c_int {
    3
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
