//! The `man` page-source seam (#1488 man lane).
//!
//! `man` needs two things from the host: which command names exist (for
//! `-w`, `-l` and `-k`), and — on the product path — the rendered page text.
//! Both live in C++: `REGISTER_COMMAND` metadata is the only page source, and
//! the Rust library cannot see it (winuxcmd-ffi exports no page or registry
//! call).
//!
//! So the host supplies them, per invocation, the same way
//! [`crate::stream::StreamReadFn`] supplies stdin:
//!
//! * [`PageSource::Host`] — the product: the C++ bridge answers `page(name)`
//!   (the REGISTER-rendered text) and lists the commands it registered.
//! * [`PageSource::None`] — the driver and the ABI default: there is no host.
//!   `man` then falls back to [`winux_cmds::registry`] for *existence* (the
//!   names it knows) and has no page text at all.
//!
//! No global state, and a missing source is a supported configuration — the
//! gate's Rust side runs with `PageSource::None` and must still answer `-w`,
//! `-l` and `-k` consistently, which is why the fallback exists rather than
//! "no pages means every lookup fails".
//!
//! The rule this seam keeps: **no gated row may depend on which source
//! answered**. A row whose verdict changes between the 97-name fallback and
//! the 178-name product is a `win` row, by definition.
//!
//! ## Buffer ownership (no cross-allocator free)
//!
//! A page is *text*, and the host owns the allocator that produced it (C++
//! builds it from `REGISTER` metadata). So the callback hands back a borrowed
//! pointer plus a length, valid until the next call on the same source, and
//! the command copies it into its own `String` immediately. Rust never frees
//! host memory and the host never frees Rust memory — the same discipline as
//! the streaming-stdin reader.

use std::ffi::c_void;

/// Host "rendered page for this name" callback.
///
/// C form: `int (*)(void* user_data, const char* name, const unsigned char**
/// out, size_t* out_len)`.
///
/// Return `1` and set `*out`/`*out_len` to host-owned bytes (UTF-8, valid
/// until the next call on this source) when the page exists; return `0` (and
/// leave the out-params untouched) when it does not. The caller copies
/// immediately; it must not retain the pointer.
pub type PageFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    name: *const u8,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32;

/// Host "list the registered command names" callback.
///
/// C form: `int (*)(void* user_data, const unsigned char** out, size_t*
/// out_len)`: newline-separated names with the same borrowing rule as
/// [`PageFn`]. Return `1` on success, `0` when the host cannot answer.
pub type NameListFn =
    unsafe extern "C" fn(user_data: *mut c_void, out: *mut *const u8, out_len: *mut usize) -> i32;

/// Where a `man` invocation reads pages and command names from.
///
/// Constructed once per invocation by the boundary and reached through
/// [`winux_core::host::HostServices`]. Holds raw pointers, so it is
/// `!Send + !Sync` by construction (single-threaded model, same as
/// [`crate::stream::StreamReader`]).
#[derive(Clone, Copy)]
pub enum PageSource {
    /// The product path: C++ answers from REGISTER metadata.
    Host {
        user_data: *mut c_void,
        page: PageFn,
        names: Option<NameListFn>,
    },
    /// No host (the driver, the ABI default, every unit test): `man` uses
    /// [`winux_cmds::registry`] for existence and has no page text.
    None,
}

impl PageSource {
    /// A source that never has anything; the ABI default and every test.
    pub const fn none() -> PageSource {
        PageSource::None
    }

    /// Whether a host page source was supplied.
    pub const fn is_host(&self) -> bool {
        matches!(self, PageSource::Host { .. })
    }

    /// The rendered page for `name`, copied out of host memory, or `None`
    /// when there is no page (or no host).
    pub fn page(&self, name: &str) -> Option<String> {
        let PageSource::Host {
            user_data,
            page,
            names: _,
        } = self
        else {
            return None;
        };
        let c_name = std::ffi::CString::new(name).ok()?;
        let mut ptr: *const u8 = std::ptr::null();
        let mut len: usize = 0;
        let found = unsafe { (page)(*user_data, c_name.as_ptr() as *const u8, &mut ptr, &mut len) };
        if found != 1 || ptr.is_null() {
            return None;
        }
        // Copy immediately: the host's bytes are borrowed, not owned.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    /// The host's registered command names, or `None` when there is no host
    /// or it cannot answer. Callers fall back to the Rust registry.
    pub fn names(&self) -> Option<Vec<String>> {
        let PageSource::Host {
            user_data,
            names: Some(names),
            ..
        } = self
        else {
            return None;
        };
        let mut ptr: *const u8 = std::ptr::null();
        let mut len: usize = 0;
        if unsafe { (names)(*user_data, &mut ptr, &mut len) } != 1 || ptr.is_null() {
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        let text = String::from_utf8_lossy(bytes);
        Some(
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect(),
        )
    }
}

// The raw pointers make this !Send + !Sync, which is the contract: the source
// is valid only for one invocation on the caller's thread. No unsafe impls,
// so the compiler enforces it.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_source_has_no_pages_or_names() {
        let s = PageSource::none();
        assert!(!s.is_host());
        assert_eq!(s.page("stty"), None);
        assert_eq!(s.names(), None);
    }

    #[test]
    fn none_variant_is_the_same_as_none_source() {
        assert_eq!(PageSource::None.is_host(), PageSource::none().is_host());
    }
}
