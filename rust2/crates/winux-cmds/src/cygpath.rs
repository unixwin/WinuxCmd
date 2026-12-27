//! `cygpath` — convert path names between Windows and Unix formats (#1488).
//!
//! `std`-only + `winux_core`, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{win32_env_get, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('u'), long: "unix", takes_value: false },
    OptSpec { short: Some('w'), long: "windows", takes_value: false },
    OptSpec { short: Some('m'), long: "mixed", takes_value: false },
    OptSpec { short: Some('p'), long: "path", takes_value: false },
    OptSpec { short: Some('t'), long: "type", takes_value: true },
    OptSpec { short: Some('d'), long: "dos", takes_value: false },
    OptSpec { short: Some('a'), long: "absolute", takes_value: false },
    OptSpec { short: Some('i'), long: "ignore", takes_value: false },
    OptSpec { short: Some('f'), long: "file", takes_value: true },
    OptSpec { short: Some('o'), long: "option", takes_value: false },
    OptSpec { short: Some('l'), long: "long-name", takes_value: false },
    OptSpec { short: Some('s'), long: "short-name", takes_value: false },
    OptSpec { short: Some('U'), long: "proc-cygdrive", takes_value: false },
    OptSpec { short: Some('C'), long: "codepage", takes_value: true },
    OptSpec { short: Some('M'), long: "mode", takes_value: false },
    OptSpec { short: Some('A'), long: "allusers", takes_value: false },
    OptSpec { short: Some('D'), long: "desktop", takes_value: false },
    OptSpec { short: Some('H'), long: "homeroot", takes_value: false },
    OptSpec { short: Some('O'), long: "mydocs", takes_value: false },
    OptSpec { short: Some('P'), long: "smprograms", takes_value: false },
    OptSpec { short: Some('S'), long: "sysdir", takes_value: false },
    OptSpec { short: Some('W'), long: "windir", takes_value: false },
    OptSpec { short: Some('F'), long: "folder", takes_value: true },
];

// `cygpath --help` verbatim from the C++ body this port replaced
// (`winuxcmd cygpath --help` from the pre-port build, which rendered the
// `CYGPATH_OPTIONS` table plus the shared EXIT STATUS and attribution tail);
// GNU has no cygpath, so that block is this command's oracle.
const CYGPATH_HELP: &str = r#"Usage: cygpath [OPTION] NAME...

Convert path names between Windows and Unix formats.
Convert path names between Windows and Unix/Cygwin formats.
Default is to convert Windows paths to Unix paths.

OPTIONS:
  -u, --unix           print Unix form of NAME
  -w, --windows        print Windows form of NAME
  -m, --mixed          print Windows form, with regular slashes
  -p, --path           NAME is a PATH list
  -t, --type ARG       print TYPE form: dos, mixed, unix, or windows
  -d, --dos            print DOS short form of NAMEs
  -a, --absolute       output absolute path [accepted, partial lexical support]
  -i, --ignore         ignore missing or empty arguments
  -f, --file ARG       read input paths from FILE
  -o, --option         read options from FILE as well [accepted, not
                       implemented]
  -l, --long-name      print Windows long form
  -s, --short-name     print DOS short form
  -U, --proc-cygdrive  emit /proc/cygdrive paths
  -C, --codepage ARG   print Windows path in codepage CP
  -M, --mode           report file text/binary mode
  -A, --allusers       use All Users for special folders
  -D, --desktop        output Desktop directory
  -H, --homeroot       output Profiles directory
  -O, --mydocs         output My Documents directory
  -P, --smprograms     output Start Menu Programs directory
  -S, --sysdir         output system directory
  -W, --windir         output Windows directory
  -F, --folder ARG     output special folder ID [not implemented]
      --help           display this help and exit
      --version        output version information and exit

EXIT STATUS:
  0  if OK,
  1  if minor problems,
  2  if serious trouble.

WinuxCmd is a Windows implementation of GNU CoreUtils for Linux-Windows developers and AI coding assistants.
Home: <https://unixwin.dev>
"#;

#[derive(Copy, Clone, PartialEq, Eq)]
enum OutputMode {
    Unix,
    Windows,
    Mixed,
}

fn is_drive_letter(b: u8) -> bool {
    b.is_ascii_alphabetic()
}

fn has_windows_drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 2 && is_drive_letter(b[0]) && b[1] == b':'
}

fn remove_extended_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

fn make_absolute_windows(path: &str, ctx: &Ctx) -> String {
    if path.is_empty()
        || has_windows_drive(path)
        || path.starts_with(r"\\")
        || path.starts_with("//")
    {
        return path.to_string();
    }
    let joined = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        ctx.cwd.join(path)
    };
    joined.to_string_lossy().into_owned()
}

fn make_absolute_posix(path: &str, ctx: &Ctx) -> String {
    if path.is_empty() || path.starts_with('/') {
        return path.to_string();
    }
    make_absolute_windows(path, ctx)
}

#[cfg(windows)]
mod win32 {
    use std::ffi::OsStr;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(lpBuffer: *mut u16, uSize: u32) -> u32;
        fn GetWindowsDirectoryW(lpBuffer: *mut u16, uSize: u32) -> u32;
        fn GetShortPathNameW(lpszLongPath: *const u16, lpszShortPath: *mut u16, cchBuffer: u32) -> u32;
        fn GetLongPathNameW(lpszShortPath: *const u16, lpszLongPath: *mut u16, cchBuffer: u32) -> u32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        std::ffi::OsString::from_wide(buf)
            .to_string_lossy()
            .into_owned()
    }

    pub fn windows_directory(system: bool) -> String {
        let mut buf = vec![0u16; 260];
        let mut written = unsafe {
            if system {
                GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32)
            } else {
                GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32)
            }
        };
        if written == 0 {
            return String::new();
        }
        if written as usize >= buf.len() {
            buf.resize(written as usize + 1, 0);
            written = unsafe {
                if system {
                    GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32)
                } else {
                    GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32)
                }
            };
        }
        from_wide(&buf[..written as usize])
    }

    pub fn short_path_name(path: &str) -> String {
        let w = to_wide(path);
        let needed = unsafe { GetShortPathNameW(w.as_ptr(), std::ptr::null_mut(), 0) };
        if needed == 0 {
            return path.to_string();
        }
        let mut out = vec![0u16; needed as usize];
        let written = unsafe { GetShortPathNameW(w.as_ptr(), out.as_mut_ptr(), needed) };
        if written == 0 {
            return path.to_string();
        }
        from_wide(&out[..written as usize])
    }

    pub fn long_path_name(path: &str) -> String {
        let w = to_wide(path);
        let needed = unsafe { GetLongPathNameW(w.as_ptr(), std::ptr::null_mut(), 0) };
        if needed == 0 {
            return path.to_string();
        }
        let mut out = vec![0u16; needed as usize];
        let written = unsafe { GetLongPathNameW(w.as_ptr(), out.as_mut_ptr(), needed) };
        if written == 0 {
            return path.to_string();
        }
        from_wide(&out[..written as usize])
    }
}

#[cfg(not(windows))]
mod win32 {
    pub fn windows_directory(system: bool) -> String {
        if system {
            r"C:\Windows\System32".to_string()
        } else {
            r"C:\Windows".to_string()
        }
    }

    pub fn short_path_name(path: &str) -> String {
        path.to_string()
    }

    pub fn long_path_name(path: &str) -> String {
        path.to_string()
    }
}

fn windows_to_unix(path: &str, proc_cygdrive: bool, ctx: &Ctx) -> String {
    let path = remove_extended_prefix(path);
    if let Some(display) = winux_core::path::shell_tree_display(ctx.env, &path, false) {
        return display;
    }
    let path = path.replace('\\', "/");
    if has_windows_drive(&path) {
        let drive = (path.as_bytes()[0] as char).to_ascii_lowercase();
        let mut tail = path[2..].to_string();
        if !tail.is_empty() && !tail.starts_with('/') {
            tail.insert(0, '/');
        }
        if proc_cygdrive {
            return format!("/proc/cygdrive/{drive}{tail}");
        }
        return format!("/{drive}{tail}");
    }
    path
}

fn unix_to_windows(path: &str, mixed: bool, ctx: &Ctx) -> String {
    // Invert -U only for drive paths, leaving other /proc children alone.
    let mut path = path
        .strip_prefix("/proc/cygdrive")
        .filter(|drive| drive.starts_with('/'))
        .and_then(winux_core::path::fold_drive_dialect)
        .unwrap_or_else(|| path.to_string());
    if path.starts_with('/') {
        let folded = winux_core::path::prepare_operand(ctx.env, &path);
        if has_windows_drive(&folded) {
            path = folded;
        }
    }
    let b = path.as_bytes();
    if path.starts_with("/cygdrive/")
        && b.len() >= 11
        && is_drive_letter(b[10])
        && (b.len() == 11 || b[11] == b'/')
    {
        let drive = (b[10] as char).to_ascii_uppercase();
        let mut tail = path[11..].to_string();
        if !tail.is_empty() && !tail.starts_with('/') {
            tail.insert(0, '/');
        }
        path = format!("{drive}:{tail}");
    } else if b.len() >= 2
        && b[0] == b'/'
        && is_drive_letter(b[1])
        && (b.len() == 2 || b[2] == b'/')
    {
        let drive = (b[1] as char).to_ascii_uppercase();
        let mut tail = path[2..].to_string();
        if !tail.is_empty() && !tail.starts_with('/') {
            tail.insert(0, '/');
        }
        path = format!("{drive}:{tail}");
    }

    if mixed {
        path.replace('\\', "/")
    } else {
        path.replace('/', "\\")
    }
}

fn convert_one(
    raw: &str,
    mode: OutputMode,
    absolute: bool,
    proc_cygdrive: bool,
    short_name: bool,
    long_name: bool,
    ctx: &Ctx,
) -> String {
    let mut path = if absolute {
        if mode == OutputMode::Unix {
            make_absolute_windows(raw, ctx)
        } else {
            make_absolute_posix(raw, ctx)
        }
    } else {
        raw.to_string()
    };

    if mode != OutputMode::Unix {
        path = unix_to_windows(&path, false, ctx);
        if short_name {
            path = win32::short_path_name(&path);
        }
        if long_name {
            path = win32::long_path_name(&path);
        }
        return if mode == OutputMode::Mixed {
            path.replace('\\', "/")
        } else {
            path.replace('/', "\\")
        };
    }

    if short_name {
        path = win32::short_path_name(&path);
    }
    if long_name {
        path = win32::long_path_name(&path);
    }
    windows_to_unix(&path, proc_cygdrive, ctx)
}

fn convert_path_list(
    value: &str,
    mode: OutputMode,
    absolute: bool,
    proc_cygdrive: bool,
    short_name: bool,
    long_name: bool,
    ctx: &Ctx,
) -> String {
    let in_sep = if mode == OutputMode::Unix { ';' } else { ':' };
    let out_sep = if mode == OutputMode::Unix { ':' } else { ';' };
    let parts: Vec<String> = value
        .split(in_sep)
        .map(|part| {
            if part.is_empty() {
                String::new()
            } else {
                convert_one(
                    part,
                    mode,
                    absolute,
                    proc_cygdrive,
                    short_name,
                    long_name,
                    ctx,
                )
            }
        })
        .collect();
    parts.join(&out_sep.to_string())
}

fn env_str(ctx: &Ctx, name: &str) -> String {
    win32_env_get(ctx.env, name)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn append_rel(base: &str, tail: &str) -> String {
    if base.is_empty() {
        return String::new();
    }
    Path::new(base).join(tail).to_string_lossy().into_owned()
}

fn selected_special_paths(p: &argopt::Parsed, ctx: &Ctx) -> Vec<String> {
    let all_users = p.has("allusers");
    let userprofile = env_str(ctx, "USERPROFILE");
    let public_dir = env_str(ctx, "PUBLIC");
    let appdata = env_str(ctx, "APPDATA");
    let programdata = env_str(ctx, "ProgramData");

    let mut paths = Vec::new();
    if p.has("desktop") {
        let base = if all_users { &public_dir } else { &userprofile };
        paths.push(append_rel(base, "Desktop"));
    }
    if p.has("homeroot") && !userprofile.is_empty() {
        if let Some(parent) = Path::new(&userprofile).parent() {
            paths.push(parent.to_string_lossy().into_owned());
        }
    }
    if p.has("mydocs") {
        paths.push(append_rel(&userprofile, "Documents"));
    }
    if p.has("smprograms") {
        let base = if all_users { &programdata } else { &appdata };
        paths.push(append_rel(base, r"Microsoft\Windows\Start Menu\Programs"));
    }
    if p.has("sysdir") {
        paths.push(win32::windows_directory(true));
    }
    if p.has("windir") {
        paths.push(win32::windows_directory(false));
    }
    paths.retain(|s| !s.is_empty());
    paths
}

pub fn cygpath_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("cygpath", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{CYGPATH_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) {
        write!(io.stdout, "{}", gnuhelp::coreutils_version("cygpath", "WinuxCmd"))?;
        return Ok(0);
    }

    if p.has("option") {
        writeln!(
            io.stderr,
            "cygpath: option 'option' is accepted for compatibility but not implemented yet"
        )?;
        return Ok(1);
    }
    if p.has("folder") {
        writeln!(
            io.stderr,
            "cygpath: option 'folder' is accepted for compatibility but not implemented yet"
        )?;
        return Ok(1);
    }

    let mut mode = OutputMode::Unix;
    let mut mode_count = 0usize;
    let mut short_name = p.has("dos") || p.has("short-name");
    if p.has("unix") {
        mode = OutputMode::Unix;
        mode_count += 1;
    }
    if p.has("windows") {
        mode = OutputMode::Windows;
        mode_count += 1;
    }
    if p.has("mixed") {
        mode = OutputMode::Mixed;
        mode_count += 1;
    }
    if let Some(t) = p.value_of("type") {
        let tl = t.to_ascii_lowercase();
        match tl.as_str() {
            "unix" => mode = OutputMode::Unix,
            "windows" => mode = OutputMode::Windows,
            "mixed" => mode = OutputMode::Mixed,
            "dos" => {
                mode = OutputMode::Windows;
                short_name = true;
            }
            _ => {
                writeln!(
                    io.stderr,
                    "cygpath: invalid type '{tl}'; expected dos, mixed, unix, or windows"
                )?;
                return Ok(1);
            }
        }
        mode_count += 1;
    }
    if mode_count > 1 {
        writeln!(
            io.stderr,
            "cygpath: only one output type may be specified (-u, -w, -m, or -t)"
        )?;
        return Ok(1);
    }
    if p.has("dos") {
        mode = OutputMode::Windows;
    }

    let absolute = p.has("absolute");
    let ignore = p.has("ignore");
    let is_path = p.has("path");
    let proc_cygdrive = p.has("proc-cygdrive");
    let long_name = p.has("long-name");
    let report_mode = p.has("mode");

    let mut paths = selected_special_paths(&p, ctx);
    if let Some(file) = p.value_of("file") {
        let data = if file == "-" {
            let mut raw = Vec::new();
            io.stdin.read_to_end(&mut raw)?;
            String::from_utf8_lossy(&raw).into_owned()
        } else {
            match fsutil::read_operand_all(ctx, file) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(_) => {
                    writeln!(io.stderr, "cygpath: cannot open '{file}' for reading")?;
                    return Ok(1);
                }
            }
        };
        for line in data.lines() {
            paths.push(line.to_string());
        }
    }

    if p.positionals.is_empty() && paths.is_empty() {
        if ignore {
            return Ok(0);
        }
        writeln!(io.stderr, "cygpath: missing operand")?;
        return Ok(1);
    }

    for pos in &p.positionals {
        paths.push(pos.to_string_lossy().into_owned());
    }

    for path in &paths {
        if path.is_empty() {
            if ignore {
                continue;
            }
            writeln!(io.stderr, "cygpath: can't convert empty path")?;
            return Ok(1);
        }
        if report_mode {
            writeln!(io.stdout, "binmode")?;
            continue;
        }
        let out = if is_path {
            convert_path_list(
                path,
                mode,
                absolute,
                proc_cygdrive,
                short_name,
                long_name,
                ctx,
            )
        } else {
            convert_one(
                path,
                mode,
                absolute,
                proc_cygdrive,
                short_name,
                long_name,
                ctx,
            )
        };
        writeln!(io.stdout, "{out}")?;
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn proc_cygdrive_round_trip_and_non_drive_children() {
        let sb = ScratchCtx::new("cygpath-proc");
        let ctx = sb.ctx();
        let convert = |args: &[&str]| {
            let mut h = MemIo::new("");
            assert_eq!(cygpath_cmd(&os(args), &mut h.split(), &ctx).unwrap(), 0);
            assert_eq!(h.err(), "");
            h.out()
        };
        let posix = convert(&["-U", "-u", r"D:\work dir\file.txt"]);
        assert_eq!(posix, "/proc/cygdrive/d/work dir/file.txt\n");
        assert_eq!(
            convert(&["-w", posix.trim_end()]),
            "D:\\work dir\\file.txt\n"
        );
        assert_eq!(convert(&["-m", "/proc/cygdrive/D"]), "D:/\n");
        assert_eq!(
            convert(&["-m", "/proc/cygdrive/data/a"]),
            "/proc/cygdrive/data/a\n"
        );
        assert_eq!(
            convert(&["-m", "/proc/cygdriveX/d/a"]),
            "/proc/cygdriveX/d/a\n"
        );
    }

    #[test]
    fn cygpath_unix_windows_mixed() {
        let sb = ScratchCtx::new("cygpath");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = cygpath_cmd(&os(&["-u", r"C:\Users\Alice\file.txt"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(h.out(), "/c/Users/Alice/file.txt\n");

        let mut h2 = MemIo::new("");
        let mut io2 = h2.split();
        let rc2 = cygpath_cmd(&os(&["-w", "/c/Users/Alice/file.txt"]), &mut io2, &ctx).unwrap();
        assert_eq!(rc2, 0);
        assert_eq!(h2.out(), "C:\\Users\\Alice\\file.txt\n");

        let mut h3 = MemIo::new("");
        let mut io3 = h3.split();
        let rc3 = cygpath_cmd(&os(&["-m", "/cygdrive/d/work/a.txt"]), &mut io3, &ctx).unwrap();
        assert_eq!(rc3, 0);
        assert_eq!(h3.out(), "D:/work/a.txt\n");
    }
}
