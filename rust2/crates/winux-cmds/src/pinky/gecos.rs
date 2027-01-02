//! Linux short-format Name column. Resolve the login through NSS, which may
//! use account databases other than /etc/passwd.
use std::ffi::{c_char, c_int, CStr, CString};
use std::mem::MaybeUninit;
use std::ptr;

// Linux <pwd.h>. getpwnam_r keeps concurrent applet invocations independent.
#[repr(C)]
struct Passwd {
    name: *mut c_char,
    passwd: *mut c_char,
    uid: u32,
    gid: u32,
    gecos: *mut c_char,
    dir: *mut c_char,
    shell: *mut c_char,
}

extern "C" {
    fn getpwnam_r(
        name: *const c_char,
        pwd: *mut Passwd,
        buf: *mut c_char,
        len: usize,
        result: *mut *mut Passwd,
    ) -> c_int;
}

pub(super) fn lookup(user: &[u8]) -> Option<Vec<u8>> {
    const ERANGE: c_int = 34; // Linux
    let user = CString::new(user).ok()?;
    let mut buf = vec![0u8; 1024];
    loop {
        let mut pwd = MaybeUninit::<Passwd>::uninit();
        let mut result = ptr::null_mut();
        // SAFETY: user is NUL-terminated and all three output pointers refer
        // to writable storage for the duration of the call.
        let rc = unsafe {
            getpwnam_r(
                user.as_ptr(),
                pwd.as_mut_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut result,
            )
        };
        if rc == ERANGE && buf.len() < 1024 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if rc != 0 || result.is_null() {
            return None;
        }
        // SAFETY: on success result points to the initialized pwd. Consume
        // its C strings before dropping the caller-owned backing buffer.
        unsafe {
            let pw = &*result;
            if pw.name.is_null() || pw.gecos.is_null() {
                return None;
            }
            return Some(short_name(
                CStr::from_ptr(pw.gecos).to_bytes(),
                CStr::from_ptr(pw.name).to_bytes(),
            ));
        }
    }
}

// GNU prints the expanded first GECOS field with %-19.19s (byte precision).
fn short_name(gecos: &[u8], login: &[u8]) -> Vec<u8> {
    let mut name = Vec::with_capacity(19);
    for &byte in gecos {
        if byte == b',' || name.len() == 19 {
            break;
        }
        if byte == b'&' {
            if let Some((first, rest)) = login.split_first() {
                name.push(first.to_ascii_uppercase());
                name.extend(rest.iter().take(19 - name.len()));
            }
        } else {
            name.push(byte);
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_login_before_truncating_the_name_column() {
        assert_eq!(
            short_name(b"Dr. & Example,Room 42", b"cmx"),
            b"Dr. Cmx Example"
        );
        assert_eq!(short_name(b"& &", b"abcDEFghij"), b"AbcDEFghij AbcDEFgh");
        assert_eq!(short_name(b",Room 42", b"cmx"), b"");
        assert_eq!(short_name(b"\xff&", b"cmx"), b"\xffCmx");
    }
}
