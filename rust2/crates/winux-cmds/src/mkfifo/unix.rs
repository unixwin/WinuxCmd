//! Unix backend shared by mkfifo and mknod p.
use super::ModeError;
use crate::modemap::{self, Clause, ModeSpec};
use std::ffi::{c_char, c_int, CStr, CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use winux_core::Ctx;

// This workspace is std-only. mode_t is narrower than u32 on some Unix ABIs.
#[allow(deprecated)]
type Mode = std::os::unix::raw::mode_t;

extern "C" {
    fn mkfifo(path: *const c_char, mode: Mode) -> c_int;
    fn umask(mask: Mode) -> Mode;
}

pub(crate) fn native_path(ctx: &Ctx, name: &OsStr) -> PathBuf {
    // Keep arbitrary Unix bytes, trailing slashes, and the empty name (ENOENT).
    if name.is_empty() {
        PathBuf::new()
    } else {
        ctx.cwd.join(name)
    }
}

fn current_mask() -> u32 {
    #[cfg(target_os = "linux")]
    if let Ok(status) = std::fs::read_to_string("/proc/thread-self/status") {
        if let Some(bits) = status
            .lines()
            .find_map(|line| line.strip_prefix("Umask:"))
            .and_then(|s| u32::from_str_radix(s.trim(), 8).ok())
        {
            return bits;
        }
    }
    // POSIX has no getter. Use a restrictive mask while sampling it.
    unsafe {
        let old = umask(0o777);
        umask(old);
        old as u32
    }
}

pub fn evaluate_mode(mode: &str) -> Result<u32, ModeError> {
    let mut bits = 0o666;
    let mut mask = None;
    for part in mode.split(',') {
        // GNU also accepts operator-prefixed octal clauses, e.g. -022.
        let (op, value) = match part.as_bytes() {
            [op @ (b'+' | b'-' | b'='), b'0'..=b'9', ..] => (*op, &part[1..]),
            _ => (0, part),
        };
        match modemap::parse_mode_spec(value).map_err(|_| ModeError::Invalid)? {
            ModeSpec::Num(n) => {
                bits = match op {
                    b'+' => bits | n,
                    b'-' => bits & !n,
                    b'=' => n,
                    _ if part == mode => n,
                    _ => return Err(ModeError::Invalid),
                }
            }
            ModeSpec::Sym(clauses) => {
                for Clause { who, ops } in clauses {
                    // Each X sees the preceding operation's execute bits.
                    let mask = if who == 0 {
                        *mask.get_or_insert_with(current_mask)
                    } else {
                        0
                    };
                    for op in ops {
                        let clause = Clause { who, ops: vec![op] };
                        bits = modemap::eval_clauses(bits, false, &[clause], mask);
                    }
                }
            }
        }
    }
    if bits & !modemap::RWX != 0 {
        return Err(ModeError::NotPermissionBits);
    }
    Ok(bits)
}

fn make(path: &CStr, mode: u32) -> io::Result<()> {
    // SAFETY: path is NUL-terminated and remains alive for the call.
    if unsafe { mkfifo(path.as_ptr(), mode as Mode) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

// Set the final permissions atomically. A subsequent chmod by name could
// follow a replacement symlink, and opening a FIFO to fchmod can block.
fn create_explicit(path: &CStr, bits: u32) -> io::Result<()> {
    if current_mask() & bits == 0 {
        return make(path, bits);
    }

    // On Linux use a short-lived thread with a private filesystem context.
    // Its umask changes cannot affect other commands running in the host.
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn unshare(flags: c_int) -> c_int;
        }
        const CLONE_FS: c_int = 0x200;
        let result = std::thread::scope(|scope| {
            let worker = std::thread::Builder::new()
                .spawn_scoped(scope, || {
                    if unsafe { unshare(CLONE_FS) } != 0 {
                        return None;
                    }
                    unsafe { umask(0) };
                    Some(make(path, bits))
                })
                .ok()?;
            worker.join().unwrap()
        });
        if let Some(result) = result {
            return result;
        }
    }

    // POSIX fallback (including Linux sandboxes that deny unshare).
    // The mask is process-wide here. Only the syscall and errno capture
    // may occur before it is restored.
    let old = unsafe { umask(0) };
    let result = make(path, bits);
    unsafe { umask(old) };
    result
}

pub(crate) fn create_fifo(native: &Path, mode: Option<u32>) -> Result<(), String> {
    // Only library callers can supply an embedded NUL in an operand.
    let path = CString::new(native.as_os_str().as_bytes()).map_err(|_| "Invalid argument")?;
    let result = match mode {
        None => make(&path, 0o666),
        Some(bits) => create_explicit(&path, bits),
    };
    result.map_err(|err| {
        // Keep the system strerror text without Rust's trailing errno annotation.
        let mut text = err.to_string();
        if let Some(pos) = text.rfind(" (os error ") {
            text.truncate(pos);
        }
        text
    })
}
