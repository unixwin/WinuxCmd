//! Linux long-format account details. Keep passwd fields and file contents
//! as bytes: GNU's printf widths count bytes and do not truncate long fields.
use super::Flags;
use std::ffi::{CStr, CString, OsStr};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use winux_core::{i18n, Ctx};

struct Account {
    real_name: Vec<u8>,
    home: Vec<u8>,
    shell: Vec<u8>,
}

fn real_name(gecos: &[u8], login: &[u8]) -> Vec<u8> {
    let mut name = Vec::new();
    for &byte in gecos {
        match byte {
            b',' => break,
            b'&' => {
                if let Some((first, rest)) = login.split_first() {
                    name.push(first.to_ascii_uppercase());
                    name.extend_from_slice(rest);
                }
            }
            _ => name.push(byte),
        }
    }
    name
}

fn lookup(name: &[u8]) -> Option<Account> {
    let name = CString::new(name).ok()?;
    let mut buf = vec![0u8; 1024];
    loop {
        let mut record = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut result = std::ptr::null_mut();
        // SAFETY: name is NUL-terminated and both output buffers are writable
        // for the duration of the call. getpwnam_r uses caller-owned storage.
        let rc = unsafe {
            libc::getpwnam_r(
                name.as_ptr(),
                record.as_mut_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut result,
            )
        };
        if rc == libc::ERANGE && buf.len() < 1024 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if rc != 0 || result.is_null() {
            return None;
        }
        // SAFETY: a successful lookup initializes the record and its C
        // strings. Copy the fields before releasing the backing buffer.
        unsafe {
            let pw = &*result;
            let bytes = |ptr: *const libc::c_char| {
                if ptr.is_null() {
                    &[][..]
                } else {
                    CStr::from_ptr(ptr).to_bytes()
                }
            };
            return Some(Account {
                real_name: real_name(bytes(pw.pw_gecos), bytes(pw.pw_name)),
                home: bytes(pw.pw_dir).to_vec(),
                shell: bytes(pw.pw_shell).to_vec(),
            });
        }
    }
}

fn field<const WIDTH: usize>(out: &mut dyn Write, value: &[u8]) -> io::Result<()> {
    out.write_all(value)?;
    out.write_all(&[b' '; WIDTH][..WIDTH.saturating_sub(value.len())])
}

fn personal_file(out: &mut dyn Write, path: &Path, label: &str) -> io::Result<()> {
    let Ok(mut file) = File::open(path) else {
        return Ok(());
    };
    out.write_all(label.as_bytes())?;
    // Like GNU, ignore read errors, propagate output errors and never
    // supply a missing newline between .project and .plan.
    let mut buf = [0; 8192];
    loop {
        match file.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => return Ok(()),
            Ok(n) => out.write_all(&buf[..n])?,
        }
    }
}

pub(super) fn long_entry(
    user: &OsStr,
    flags: &Flags,
    out: &mut dyn Write,
    ctx: &Ctx,
) -> io::Result<()> {
    let name = user.as_bytes();
    write!(
        out,
        "{} ",
        i18n::text(ctx, "command.pinky.login_name", "Login name:")
    )?;
    field::<28>(out, name)?;
    write!(
        out,
        "{}  ",
        i18n::text(ctx, "command.pinky.real_name", "In real life:")
    )?;
    let Some(account) = lookup(name) else {
        return out.write_all(b"???\n");
    };
    write_details(&account, flags, out, ctx)
}

fn write_details(
    account: &Account,
    flags: &Flags,
    out: &mut dyn Write,
    ctx: &Ctx,
) -> io::Result<()> {
    out.write_all(&account.real_name)?;
    out.write_all(b"\n")?;
    if flags.home_shell {
        write!(
            out,
            "{} ",
            i18n::text(ctx, "command.pinky.directory", "Directory:")
        )?;
        field::<29>(out, &account.home)?;
        write!(
            out,
            "{}  ",
            i18n::text(ctx, "command.pinky.shell", "Shell:")
        )?;
        out.write_all(&account.shell)?;
        out.write_all(b"\n")?;
    }
    // GNU appends "/.project" and "/.plan" even to an empty pw_dir.
    let home = if account.home.is_empty() {
        Path::new("/").to_owned()
    } else {
        ctx.cwd.join(OsStr::from_bytes(&account.home))
    };
    if flags.project {
        let label = i18n::text(ctx, "command.pinky.project", "Project:");
        personal_file(out, &home.join(".project"), &format!("{label} "))?;
    }
    if flags.plan {
        let label = i18n::text(ctx, "command.pinky.plan", "Plan:");
        personal_file(out, &home.join(".plan"), &format!("{label}\n"))?;
    }
    out.write_all(b"\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::ScratchCtx;

    #[test]
    fn gecos_expands_each_ampersand_before_first_comma() {
        assert_eq!(real_name(b"& &son,123,&", b"adA"), b"AdA AdAson");
        assert_eq!(real_name(b",office", b"root"), b"");
        assert_eq!(real_name(b"\xff&", b"bin"), b"\xffBin");
    }

    #[test]
    fn missing_home_still_prints_directory_and_shell() {
        let sc = ScratchCtx::new("pinky-missing");
        let account = Account {
            real_name: vec![],
            home: b"missing".to_vec(),
            shell: b"/usr/sbin/nologin".to_vec(),
        };
        let mut out = Vec::new();
        write_details(&account, &Flags::new(), &mut out, &sc.ctx()).unwrap();
        assert_eq!(
            out,
            b"\nDirectory: missing                      Shell:  /usr/sbin/nologin\n\n"
        );
    }

    #[test]
    fn project_and_plan_preserve_bytes_and_independent_flags() {
        let sc = ScratchCtx::new("pinky-files");
        let account = Account {
            real_name: b"Bin".to_vec(),
            home: sc.dir.as_os_str().as_bytes().to_vec(),
            shell: vec![],
        };
        let render = |project, plan| {
            let mut out = Vec::new();
            let flags = Flags {
                home_shell: false,
                project,
                plan,
                ..Flags::new()
            };
            write_details(&account, &flags, &mut out, &sc.ctx()).unwrap();
            out
        };
        assert_eq!(render(true, true), b"Bin\n\n");
        std::fs::write(sc.path(".project"), b"one\n\xff").unwrap();
        std::fs::write(sc.path(".plan"), b"two\0\n").unwrap();
        assert_eq!(
            render(true, true),
            b"Bin\nProject: one\n\xffPlan:\ntwo\0\n\n"
        );
        assert_eq!(render(false, true), b"Bin\nPlan:\ntwo\0\n\n");
        assert_eq!(render(true, false), b"Bin\nProject: one\n\xff\n");
        assert_eq!(render(false, false), b"Bin\n\n");
        std::fs::write(sc.path(".project"), b"").unwrap();
        std::fs::write(sc.path(".plan"), b"").unwrap();
        assert_eq!(render(true, true), b"Bin\nProject: Plan:\n\n");
    }
}
