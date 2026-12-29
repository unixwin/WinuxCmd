//! `cygpath` — convert path names between Windows and Unix formats (#1488).
//!
//! `std`-only + `winux_core`, explicit `Io`/`Ctx`, zero globals. The option
//! grammar, the system-folder face and the diagnostics follow Cygwin
//! `winsup/utils/cygpath.cc` (#1954).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('u'),
        long: "unix",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "windows",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "mixed",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "path",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "type",
        takes_value: true,
    },
    OptSpec {
        short: Some('d'),
        long: "dos",
        takes_value: false,
    },
    OptSpec {
        short: Some('a'),
        long: "absolute",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore",
        takes_value: false,
    },
    OptSpec {
        short: Some('f'),
        long: "file",
        takes_value: true,
    },
    OptSpec {
        short: Some('o'),
        long: "option",
        takes_value: false,
    },
    OptSpec {
        short: Some('l'),
        long: "long-name",
        takes_value: false,
    },
    OptSpec {
        short: Some('r'),
        long: "root-local",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "short-name",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "close",
        takes_value: true,
    },
    OptSpec {
        short: Some('U'),
        long: "proc-cygdrive",
        takes_value: false,
    },
    OptSpec {
        short: Some('C'),
        long: "codepage",
        takes_value: true,
    },
    OptSpec {
        short: Some('M'),
        long: "mode",
        takes_value: false,
    },
    OptSpec {
        short: Some('A'),
        long: "allusers",
        takes_value: false,
    },
    OptSpec {
        short: Some('D'),
        long: "desktop",
        takes_value: false,
    },
    OptSpec {
        short: Some('H'),
        long: "homeroot",
        takes_value: false,
    },
    OptSpec {
        short: Some('O'),
        long: "mydocs",
        takes_value: false,
    },
    OptSpec {
        short: Some('P'),
        long: "smprograms",
        takes_value: false,
    },
    OptSpec {
        short: Some('S'),
        long: "sysdir",
        takes_value: false,
    },
    OptSpec {
        short: Some('W'),
        long: "windir",
        takes_value: false,
    },
    OptSpec {
        short: Some('F'),
        long: "folder",
        takes_value: true,
    },
];

/// `usage()`'s first block: all a usage error prints, and the head of
/// `--help`.
const USAGE: &str = concat!(
    "Usage: cygpath (-d|-m|-u|-w|-t TYPE) [-f FILE] [OPTION]... NAME...\n",
    "       cygpath [-c HANDLE] \n",
    "       cygpath [-ADHOPSW] \n",
    "       cygpath [-F ID] \n",
    "\n",
    "Convert Unix and Windows format paths, or output system path information\n",
    "\n",
    "Output type options:\n",
    "\n",
    "  -d, --dos             print DOS (short) form of NAMEs (C:\\PROGRA~1\\)\n",
    "  -m, --mixed           like --windows, but with regular slashes (C:/WINNT)\n",
    "  -M, --mode            report on mode of file (binmode or textmode)\n",
    "  -u, --unix            (default) print Unix form of NAMEs (/cygdrive/c/winnt)\n",
    "  -w, --windows         print Windows form of NAMEs (C:\\WINNT)\n",
    "  -t, --type TYPE       print TYPE form: 'dos', 'mixed', 'unix', or 'windows'\n",
    "\n",
    "Path conversion options:\n",
    "\n",
    "  -a, --absolute        output absolute path\n",
    "  -l, --long-name       print Windows long form of NAMEs (with -w, -m only,\n",
    "                        don't mix with -r and -s)\n",
    "  -r, --root-local      print Windows path with root-local path prefix (\\\\?\\,\n",
    "                        with -w only, don't mix with -l and -s)\n",
    "  -p, --path            NAME is a PATH list (i.e., '/bin:/usr/bin')\n",
    "  -U, --proc-cygdrive   Emit /proc/cygdrive path instead of cygdrive prefix\n",
    "                        when converting Windows path to UNIX path.\n",
    "  -s, --short-name      print DOS (short) form of NAMEs (with -w, -m only,\n",
    "                        don't mix with -l and -r)\n",
    "  -C, --codepage CP     print DOS, Windows, or mixed pathname in Windows\n",
    "                        codepage CP.  CP can be a numeric codepage identifier,\n",
    "                        or one of the reserved words ANSI, OEM, or UTF8.\n",
    "                        If this option is missing, cygpath defaults to the\n",
    "                        character set defined by the current locale.\n",
    "\n",
    "System information:\n",
    "\n",
    "  -A, --allusers        use `All Users' instead of current user for -D, -O, -P\n",
    "  -D, --desktop         output `Desktop' directory and exit\n",
    "  -H, --homeroot        output `Profiles' directory (home root) and exit\n",
    "  -O, --mydocs          output `My Documents' directory and exit\n",
    "  -P, --smprograms      output Start Menu `Programs' directory and exit\n",
    "  -S, --sysdir          output system directory and exit\n",
    "  -W, --windir          output `Windows' directory and exit\n",
    "  -F, --folder ID       output special folder with numeric ID and exit\n",
);

const HELP_TAIL: &str = concat!(
    "\n",
    "Other options:\n",
    "\n",
    "  -f, --file FILE       read FILE for input; use - to read from STDIN\n",
    "  -o, --option          read options from FILE as well (for use with --file)\n",
    "  -c, --close HANDLE    close HANDLE (for use in captured process)\n",
    "  -i, --ignore          ignore missing argument\n",
    "      --help            output usage information and exit\n",
    "      --version         output version information and exit\n",
    "\n",
);

const MAX_PATH: usize = 260;
const CP_UTF8: u32 = 65001;

/// An early end of the run: the exit status, its diagnostic already written.
struct Exit(u32);

/// One `do_options` result. Option lines read through `-o` start from a
/// fresh value.
#[derive(Default)]
struct Options {
    path: bool,
    unix: bool,
    windows: bool,
    mixed: bool,
    mode: bool,
    absolute: bool,
    short_name: bool,
    long_name: bool,
    root_local: bool,
    ignore: bool,
    all_users: bool,
    proc_cygdrive: bool,
    from_file_options: bool,
    codepage: u32,
    /// The last of `-D -H -O -P -S -W -F`.
    folder: Option<char>,
    folder_id: String,
    file: Option<String>,
}

/// `usage(stderr, 1)`; `-i` silences it and turns the status into 0.
fn usage(io: &mut Io, ignore: bool) -> Exit {
    if ignore {
        return Exit(0);
    }
    let _ = writeln!(
        io.stderr,
        "{USAGE}Try `cygpath --help' for more information."
    );
    Exit(1)
}

/// `-C`: a reserved word or a decimal codepage identifier.
fn parse_codepage(value: &str) -> Option<u32> {
    if value.eq_ignore_ascii_case("ANSI") {
        return Some(win32::ansi_codepage());
    }
    if value.eq_ignore_ascii_case("OEM") {
        return Some(win32::oem_codepage());
    }
    if value.eq_ignore_ascii_case("UTF8") || value.eq_ignore_ascii_case("UTF-8") {
        return Some(CP_UTF8);
    }
    if value.is_empty() {
        return Some(0);
    }
    // cygpath.cc checks strtoul's end pointer only. Cygwin uses a
    // 64-bit unsigned long and then casts to the 32-bit UINT code page.
    let trimmed = value.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = match digits.parse::<u64>() {
        Ok(n) if trimmed.starts_with('-') => n.wrapping_neg(),
        Ok(n) => n,
        Err(_) => u64::MAX,
    };
    Some(value as u32)
}

/// `-F`'s `sscanf("%i")`: decimal, `0x` hex or leading-0 octal, not negative.
fn parse_folder_id(value: &str) -> Option<i32> {
    let body = value.trim_start();
    let body = body.strip_prefix('+').unwrap_or(body);
    let (radix, digits) =
        if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            (16, hex)
        } else if body.len() > 1 && body.starts_with('0') {
            (8, &body[1..])
        } else {
            (10, body)
        };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    i32::from_str_radix(digits, radix).ok()
}

/// `do_options`: apply the options in argv order, then the cross checks.
/// `inherited` is the `-o` state when the options come from a file line.
fn build_options(
    parsed: &argopt::Parsed,
    from_file: bool,
    inherited: bool,
    io: &mut Io,
) -> Result<Options, Exit> {
    let mut o = Options {
        from_file_options: from_file && inherited,
        ..Options::default()
    };
    for event in &parsed.events {
        let value = event.value.as_deref().unwrap_or("");
        match event.key.as_str() {
            "absolute" => o.absolute = true,
            "close" => {
                let digits = value.trim_start();
                let digits = digits
                    .strip_prefix("0x")
                    .or_else(|| digits.strip_prefix("0X"))
                    .unwrap_or(digits);
                let end = digits
                    .find(|c: char| !c.is_ascii_hexdigit())
                    .unwrap_or(digits.len());
                if end != digits.len() {
                    return Err(usage(io, o.ignore));
                }
                let handle = usize::from_str_radix(digits, 16).map_err(|_| usage(io, o.ignore))?;
                if handle == usize::MAX {
                    return Err(usage(io, o.ignore));
                }
                if handle != 0 {
                    win32::close_handle(handle);
                }
            }
            "dos" => {
                o.windows = true;
                o.short_name = true;
            }
            "file" => {
                if from_file {
                    return Err(usage(io, o.ignore));
                }
                o.file = Some(value.to_string());
            }
            "mode" => o.mode = true,
            "option" => {
                if from_file {
                    return Err(usage(io, o.ignore));
                }
                o.from_file_options = true;
            }
            "path" => o.path = true,
            "unix" => o.unix = true,
            "windows" => o.windows = true,
            "mixed" => {
                o.windows = true;
                o.mixed = true;
            }
            "long-name" => o.long_name = true,
            "short-name" => o.short_name = true,
            "root-local" => o.root_local = true,
            "type" => {
                let kind = value.strip_prefix('=').unwrap_or(value);
                match kind.to_ascii_lowercase().as_str() {
                    "dos" => {
                        o.windows = true;
                        o.short_name = true;
                    }
                    "mixed" => {
                        o.windows = true;
                        o.mixed = true;
                    }
                    "unix" => o.unix = true,
                    "windows" => o.windows = true,
                    _ => return Err(usage(io, o.ignore)),
                }
            }
            "allusers" => o.all_users = true,
            "proc-cygdrive" => o.proc_cygdrive = true,
            "codepage" => match parse_codepage(value) {
                Some(cp) => o.codepage = cp,
                None => return Err(usage(io, o.ignore)),
            },
            "desktop" => o.folder = Some('D'),
            "homeroot" => o.folder = Some('H'),
            "mydocs" => o.folder = Some('O'),
            "smprograms" => o.folder = Some('P'),
            "sysdir" => o.folder = Some('S'),
            "windir" => o.folder = Some('W'),
            "folder" => {
                o.folder = Some('F');
                o.folder_id = value.to_string();
            }
            "ignore" => o.ignore = true,
            _ => {}
        }
    }

    // `-u` is the default, except on a command line that carries `-o`.
    if !o.unix && !o.windows && !o.mode && (from_file || !o.from_file_options) {
        o.unix = true;
    }
    let kinds = u32::from(o.unix) + u32::from(o.windows) + u32::from(o.mode);
    let allowed = 1 + u32::from(!from_file && o.from_file_options);
    let forms = u32::from(o.long_name) + u32::from(o.short_name) + u32::from(o.root_local);
    if kinds > allowed
        || (!from_file && o.from_file_options && o.file.is_none())
        || forms > 1
        || (forms > 0 && !o.windows)
        || (o.root_local && o.mixed)
    {
        return Err(usage(io, o.ignore));
    }
    Ok(o)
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

/// A `/`-rooted spelling is already absolute: `-a` never joins it onto the
/// cwd, whichever way the conversion goes.
fn make_absolute_posix(path: &str, ctx: &Ctx) -> String {
    if path.is_empty() || path.starts_with('/') {
        return path.to_string();
    }
    make_absolute_windows(path, ctx)
}

// sys/_default_fcntl.h. These are mount flags, independent of file contents.
fn mode_label(flags: Option<usize>) -> Option<&'static str> {
    match flags {
        None | Some(0x10000) => Some("binary"),
        Some(0x20000) => Some("text"),
        _ => None,
    }
}

#[cfg(windows)]
mod win32 {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut isize) -> i32;
        fn GetProcAddress(module: isize, proc_name: *const u8) -> *const c_void;
        fn FreeLibrary(module: isize) -> i32;
        fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32;
        fn GetSystemWindowsDirectoryW(buf: *mut u16, size: u32) -> u32;
        fn GetShortPathNameW(long: *const u16, short: *mut u16, size: u32) -> u32;
        fn GetLongPathNameW(short: *const u16, long: *mut u16, size: u32) -> u32;
        fn GetACP() -> u32;
        fn GetOEMCP() -> u32;
        fn WideCharToMultiByte(
            codepage: u32,
            flags: u32,
            wide: *const u16,
            wide_len: i32,
            out: *mut u8,
            out_len: i32,
            default_char: *const u8,
            used_default: *mut i32,
        ) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHGetSpecialFolderLocation(
            owner: *mut c_void,
            folder: i32,
            id_list: *mut *mut c_void,
        ) -> i32;
        fn SHGetPathFromIDListW(id_list: *const c_void, path: *mut u16) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoTaskMemFree(p: *mut c_void);
    }

    #[link(name = "userenv")]
    extern "system" {
        fn GetProfilesDirectoryW(dir: *mut u16, size: *mut u32) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        std::ffi::OsString::from_wide(&buf[..end])
            .to_string_lossy()
            .into_owned()
    }

    // A standalone process can consult the installation's static mounts.
    pub fn installed_root() -> Option<std::path::PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        if let Ok(exe) = std::env::current_exe() {
            if let Some(bin) = exe.parent() {
                if bin.join("cygwin1.dll").is_file() {
                    return bin.parent().map(std::path::Path::to_owned);
                }
            }
        }
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn RegGetValueW(
                key: isize,
                sub: *const u16,
                name: *const u16,
                flags: u32,
                ty: *mut u32,
                data: *mut c_void,
                len: *mut u32,
            ) -> i32;
        }
        let key: Vec<_> = r"SOFTWARE\Cygwin\setup".encode_utf16().chain([0]).collect();
        let value: Vec<_> = "rootdir".encode_utf16().chain([0]).collect();
        for hive in [-2147483647isize, -2147483646isize] {
            // HKCU, HKLM
            let mut buf = vec![0u16; 32768];
            let mut bytes = (buf.len() * 2) as u32;
            if unsafe {
                RegGetValueW(
                    hive,
                    key.as_ptr(),
                    value.as_ptr(),
                    2,
                    std::ptr::null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut bytes,
                )
            } == 0
            {
                let root = std::path::PathBuf::from(std::ffi::OsString::from_wide(
                    &buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())],
                ));
                if root.has_root() && root.to_string_lossy().as_bytes().get(1) == Some(&b':') {
                    return Some(root);
                }
            }
        }
        None
    }

    // Only an existing Cygwin host has a live mount table. Never load a DLL
    // from the command's working directory to answer a mode query.
    pub fn mount_flags(name: &str) -> Option<usize> {
        let path = std::ffi::CString::new(name).ok()?;
        let dll: Vec<u16> = "cygwin1.dll".encode_utf16().chain([0]).collect();
        let mut module = 0;
        // SAFETY: GetModuleHandleExW takes a reference until FreeLibrary.
        // sys/cygwin.h declares uintptr_t cygwin_internal(enum, ...).
        // The CW_GET_BINMODE case in external.cc consumes one const char*.
        unsafe {
            if GetModuleHandleExW(0, dll.as_ptr(), &mut module) == 0 {
                return None;
            }
            let addr = GetProcAddress(module, c"cygwin_internal".as_ptr().cast());
            let flags = if addr.is_null() {
                None
            } else {
                const CW_GET_BINMODE: i32 = 27;
                let query: unsafe extern "C" fn(i32, ...) -> usize = std::mem::transmute(addr);
                Some(query(CW_GET_BINMODE, path.as_ptr()))
            };
            FreeLibrary(module);
            flags
        }
    }

    pub fn system_directory() -> String {
        let mut buf = [0u16; super::MAX_PATH];
        let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
        from_wide(&buf[..(n as usize).min(buf.len())])
    }

    pub fn windows_directory() -> String {
        let mut buf = [0u16; super::MAX_PATH];
        let n = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
        from_wide(&buf[..(n as usize).min(buf.len())])
    }

    pub fn profiles_directory() -> String {
        let mut buf = [0u16; super::MAX_PATH];
        let mut len = buf.len() as u32;
        if unsafe { GetProfilesDirectoryW(buf.as_mut_ptr(), &mut len) } == 0 {
            return String::new();
        }
        from_wide(&buf)
    }

    /// The folder behind a CSIDL; empty when the shell has no path for it.
    pub fn special_folder(id: i32) -> String {
        let mut list: *mut c_void = std::ptr::null_mut();
        let mut buf = [0u16; super::MAX_PATH];
        unsafe {
            if SHGetSpecialFolderLocation(std::ptr::null_mut(), id, &mut list) != 0 {
                return String::new();
            }
            let ok = SHGetPathFromIDListW(list, buf.as_mut_ptr());
            CoTaskMemFree(list);
            if ok == 0 {
                return String::new();
            }
        }
        from_wide(&buf)
    }

    fn path_form(
        path: &str,
        call: unsafe extern "system" fn(*const u16, *mut u16, u32) -> u32,
    ) -> String {
        let w = to_wide(path);
        let needed = unsafe { call(w.as_ptr(), std::ptr::null_mut(), 0) };
        if needed == 0 {
            return path.to_string();
        }
        let mut out = vec![0u16; needed as usize];
        let written = unsafe { call(w.as_ptr(), out.as_mut_ptr(), needed) };
        if written == 0 {
            return path.to_string();
        }
        from_wide(&out[..(written as usize).min(out.len())])
    }

    pub fn short_path_name(path: &str) -> String {
        path_form(path, GetShortPathNameW)
    }

    pub fn long_path_name(path: &str) -> String {
        path_form(path, GetLongPathNameW)
    }

    pub fn ansi_codepage() -> u32 {
        unsafe { GetACP() }
    }

    pub fn oem_codepage() -> u32 {
        unsafe { GetOEMCP() }
    }

    /// `text` in `codepage`; empty when Windows rejects the codepage.
    pub fn encode(text: &str, codepage: u32) -> Vec<u8> {
        let w: Vec<u16> = text.encode_utf16().collect();
        if w.is_empty() {
            return Vec::new();
        }
        let call = |out: *mut u8, len: i32| unsafe {
            WideCharToMultiByte(
                codepage,
                0,
                w.as_ptr(),
                w.len() as i32,
                out,
                len,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        let needed = call(std::ptr::null_mut(), 0);
        if needed <= 0 {
            return Vec::new();
        }
        let mut out = vec![0u8; needed as usize];
        let written = call(out.as_mut_ptr(), needed);
        out.truncate(written.max(0) as usize);
        out
    }

    pub fn close_handle(handle: usize) {
        unsafe {
            CloseHandle(handle as *mut c_void);
        }
    }
}

#[cfg(not(windows))]
mod win32 {
    pub fn installed_root() -> Option<std::path::PathBuf> {
        None
    }
    pub fn mount_flags(_: &str) -> Option<usize> {
        None
    }

    pub fn system_directory() -> String {
        r"C:\Windows\System32".to_string()
    }

    pub fn windows_directory() -> String {
        r"C:\Windows".to_string()
    }

    pub fn profiles_directory() -> String {
        r"C:\Users".to_string()
    }

    pub fn special_folder(id: i32) -> String {
        // Use the same Windows directory model as -W, -S and -H.
        match id {
            0x24 => windows_directory(),
            0x25 => system_directory(),
            0x2e => format!(r"{}\Public\Documents", profiles_directory()),
            _ => String::new(),
        }
    }

    pub fn short_path_name(path: &str) -> String {
        path.to_string()
    }

    pub fn long_path_name(path: &str) -> String {
        path.to_string()
    }

    pub fn ansi_codepage() -> u32 {
        1252
    }

    pub fn oem_codepage() -> u32 {
        437
    }

    pub fn encode(text: &str, codepage: u32) -> Vec<u8> {
        if codepage != 1252 {
            return text.as_bytes().to_vec();
        }
        const C1: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
        text.chars()
            .map(|ch| match ch {
                '\0'..='\x7f' | '\u{a0}'..='ÿ' => ch as u8,
                _ => C1
                    .chars()
                    .position(|c| c == ch)
                    .map_or(b'?', |i| i as u8 + 128),
            })
            .collect()
    }

    pub fn close_handle(_handle: usize) {}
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

/// `/proc/cygdrive/c[/...]` names the drive itself (`C:\...`).
fn proc_cygdrive_to_windows(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/proc/cygdrive/")?;
    let b = rest.as_bytes();
    if b.is_empty() || !is_drive_letter(b[0]) || (b.len() > 1 && b[1] != b'/') {
        return None;
    }
    let drive = (b[0] as char).to_ascii_uppercase();
    let tail = rest.get(2..).unwrap_or("");
    Some(format!("{drive}:\\{tail}"))
}

fn unix_to_windows(path: &str, ctx: &Ctx) -> String {
    let mut path = path.to_string();
    if let Some(drive_form) = proc_cygdrive_to_windows(&path) {
        path = drive_form;
    } else if path.starts_with('/') {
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

    path.replace('/', "\\")
}

/// `-r`: the `\\?\` (or `\\?\UNC\`) spelling.
fn root_local_name(path: &str) -> String {
    if path.starts_with(r"\\?\") {
        path.to_string()
    } else if path.starts_with(r"\\") {
        format!(r"\\?\UNC{}", &path[1..])
    } else {
        format!(r"\\?\{path}")
    }
}

/// Without `-r`, a `\\?\` prefix is dropped when the plain spelling still
/// fits `MAX_PATH`.
fn drop_needless_root_local(path: String) -> String {
    let b = path.as_bytes();
    if !path.starts_with(r"\\?\") {
        return path;
    }
    if b.get(5) == Some(&b':') && path.len() < MAX_PATH + 4 {
        return path[4..].to_string();
    }
    if b[4..].starts_with(br"UNC\") && path.len() < MAX_PATH + 6 {
        return format!(r"\{}", &path[7..]);
    }
    path
}

/// The NAME as `-a` asks for it, before either conversion.
fn source_name(raw: &str, o: &Options, ctx: &Ctx) -> String {
    if o.absolute {
        make_absolute_posix(raw, ctx)
    } else {
        raw.to_string()
    }
}

/// One name toward Windows form, still with backslashes.
fn to_windows_form(raw: &str, o: &Options, ctx: &Ctx) -> String {
    let mut path = unix_to_windows(&source_name(raw, o, ctx), ctx);
    if o.short_name {
        path = win32::short_path_name(&path);
    }
    if o.long_name {
        path = win32::long_path_name(&path);
    }
    path
}

fn to_unix_form(raw: &str, o: &Options, ctx: &Ctx) -> String {
    windows_to_unix(&source_name(raw, o, ctx), o.proc_cygdrive, ctx)
}

/// The converted text of one NAME (`do_pathconv`).
fn convert(name: &str, o: &Options, ctx: &Ctx) -> String {
    if o.path {
        let in_sep = if o.unix { ';' } else { ':' };
        let out_sep = if o.unix { ":" } else { ";" };
        let parts: Vec<String> = name
            .split(in_sep)
            .map(|part| {
                if part.is_empty() {
                    String::new()
                } else if o.unix {
                    to_unix_form(part, o, ctx)
                } else {
                    to_windows_form(part, o, ctx)
                }
            })
            .collect();
        let joined = parts.join(out_sep);
        return if o.mixed && !o.unix {
            joined.replace('\\', "/")
        } else {
            joined
        };
    }
    if o.unix {
        return to_unix_form(name, o, ctx);
    }
    let mut path = to_windows_form(name, o, ctx);
    path = if o.root_local {
        root_local_name(&path)
    } else {
        drop_needless_root_local(path)
    };
    if o.mixed {
        path = path.replace('\\', "/");
    }
    path
}

fn print_line(io: &mut Io, text: &str, codepage: u32) -> std::io::Result<()> {
    if codepage == 0 || codepage == CP_UTF8 {
        io.stdout.write_all(text.as_bytes())?;
    } else {
        io.stdout.write_all(&win32::encode(text, codepage))?;
    }
    io.stdout.write_all(b"\n")
}

/// System folders are not necessarily case-correct; take the on-disk case
/// for the Unix spelling, and nothing else the filesystem may say.
fn correct_case(path: String) -> String {
    let Ok(real) = std::fs::canonicalize(&path) else {
        return path;
    };
    let real = remove_extended_prefix(&real.to_string_lossy());
    if real.to_lowercase() == path.to_lowercase() {
        real
    } else {
        path
    }
}

/// `do_sysfolders`.
fn system_folder(option: char, o: &Options, io: &mut Io, ctx: &Ctx) -> Result<(), Exit> {
    // CSIDL values, current user / All Users.
    let pick = |user: i32, common: i32| if o.all_users { common } else { user };
    let path = match option {
        'D' => win32::special_folder(pick(0x10, 0x19)),
        'P' => win32::special_folder(pick(0x02, 0x17)),
        'O' => win32::special_folder(pick(0x05, 0x2e)),
        'F' => match parse_folder_id(&o.folder_id) {
            Some(id) => win32::special_folder(id),
            None => {
                let _ = writeln!(
                    io.stderr,
                    "cygpath: syntax error in special folder ID {}",
                    o.folder_id
                );
                return Err(Exit(1));
            }
        },
        'H' => win32::profiles_directory(),
        'S' => win32::system_directory(),
        _ => win32::windows_directory(),
    };
    if path.is_empty() {
        let _ = writeln!(io.stderr, "cygpath: failed to retrieve special folder path");
        return Ok(());
    }
    let (text, codepage) = if !o.windows {
        (
            windows_to_unix(&correct_case(path), o.proc_cygdrive, ctx),
            0,
        )
    } else {
        let mut text = if o.short_name {
            win32::short_path_name(&path)
        } else {
            path
        };
        if o.mixed {
            text = text.replace('\\', "/");
        }
        (text, o.codepage)
    };
    print_line(io, &text, codepage).map_err(|_| Exit(1))
}

fn fstab_flags(table: &str, name: &str) -> Option<usize> {
    let path = name.replace('\\', "/").to_ascii_lowercase();
    let mut best = None;
    for line in table.lines() {
        let fields: Vec<_> = line.split('#').next()?.split_whitespace().collect();
        if fields.len() < 4 || fields[2] == "cygdrive" {
            continue;
        }
        let key = if path.starts_with('/') {
            fields[1]
        } else {
            fields[0]
        };
        let prefix = key
            .replace(r"\040", " ")
            .replace('\\', "/")
            .to_ascii_lowercase();
        let prefix = prefix.trim_end_matches('/');
        if path != prefix
            && !path
                .strip_prefix(prefix)
                .is_some_and(|tail| tail.starts_with('/'))
        {
            continue;
        }
        let mode = fields[3].split(',').fold(0x10000, |v, flag| match flag {
            "text" => 0x20000,
            "binary" => 0x10000,
            _ => v,
        });
        if best.is_none_or(|(n, _)| prefix.len() >= n) {
            best = Some((prefix.len(), mode));
        }
    }
    best.map(|(_, mode)| mode)
}

fn static_mount_flags(name: &str, ctx: &Ctx) -> Option<usize> {
    let etc = win32::installed_root()?.join("etc");
    let mut table = std::fs::read_to_string(etc.join("fstab")).unwrap_or_default();
    if let Some(user) = ctx.env.get("USERNAME") {
        if matches!(
            Path::new(&user).components().collect::<Vec<_>>().as_slice(),
            [std::path::Component::Normal(_)]
        ) {
            if let Ok(extra) = std::fs::read_to_string(etc.join("fstab.d").join(user)) {
                table.push('\n');
                table.push_str(&extra);
            }
        }
    }
    let path = if name.starts_with('/') {
        name.to_string()
    } else {
        make_absolute_windows(name, ctx)
    };
    fstab_flags(&table, &path)
}

/// `action`: one set of options applied to its operands.
fn action(
    o: &Options,
    folder: Option<char>,
    names: &[String],
    io: &mut Io,
    ctx: &Ctx,
) -> Result<(), Exit> {
    if let Some(option) = folder {
        if !names.is_empty() {
            return Err(usage(io, o.ignore));
        }
        return system_folder(option, o, io, ctx);
    }
    if names.is_empty() {
        return Err(usage(io, o.ignore));
    }
    for name in names {
        if o.mode {
            let mode = if name.is_empty() || name.contains('\0') {
                None
            } else {
                mode_label(win32::mount_flags(name).or_else(|| static_mount_flags(name, ctx)))
            };
            if let Some(mode) = mode {
                writeln!(io.stdout, "{name}: {mode}").map_err(|_| Exit(1))?;
            } else {
                let _ = writeln!(
                    io.stderr,
                    "cygpath: file '{name}' - No such file or directory"
                );
            }
            continue;
        }
        if name.is_empty() {
            if o.ignore {
                continue;
            }
            let _ = writeln!(io.stderr, "cygpath: can't convert empty path");
            return Err(Exit(1));
        }
        let codepage = if o.unix { 0 } else { o.codepage };
        print_line(io, &convert(name, o, ctx), codepage).map_err(|_| Exit(1))?;
    }
    Ok(())
}

fn operands(parsed: &argopt::Parsed) -> Vec<String> {
    parsed
        .positionals
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

fn run(parsed: &argopt::Parsed, io: &mut Io, ctx: &Ctx) -> Result<(), Exit> {
    let mut options = build_options(parsed, false, false, io)?;
    let names = operands(parsed);
    let Some(file) = options.file.clone() else {
        return action(&options, options.folder, &names, io, ctx);
    };
    if !names.is_empty() {
        return Err(usage(io, options.ignore));
    }

    use std::io::{BufRead, BufReader, Read};
    let report = |err: &mut dyn std::io::Write, e| {
        let _ = writeln!(err, "cygpath: {}", fsutil::reason(&e));
        Exit(1)
    };
    let input: Box<dyn Read + '_> = if file == "-" {
        Box::new(&mut *io.stdin)
    } else {
        fsutil::open_read_operand(ctx, &file).map_err(|e| report(io.stderr, e))?
    };
    // Option parsing and conversion write diagnostics but never read stdin.
    let mut empty = std::io::empty();
    let io = &mut Io::new(&mut empty, io.stdout, io.stderr);
    let from_file_options = options.from_file_options;
    // Only LF terminates a name. Keep a preceding CR and process each
    // operand as it arrives, even if the writer keeps the pipe open.
    for bytes in BufReader::new(input).split(b'\n') {
        let bytes = bytes.map_err(|e| report(io.stderr, e))?;
        let line = String::from_utf8_lossy(&bytes);
        if from_file_options && line.starts_with('-') {
            let mut argv: Vec<OsString> = Vec::new();
            match line.split_once(|c: char| c.is_ascii_whitespace()) {
                Some((option, rest)) => {
                    argv.push(option.into());
                    let rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
                    if !rest.is_empty() {
                        argv.push(rest.into());
                    }
                }
                None => argv.push(line.as_ref().into()),
            }
            let parsed = argopt::parse("cygpath", &argv, OPTS, io, ctx, 1).map_err(Exit)?;
            options = build_options(&parsed, true, true, io)?;
            let names = operands(&parsed);
            action(&options, options.folder, &names, io, ctx)?;
        } else {
            // A plain line keeps the current options but is always a name.
            action(&options, None, &[line.to_string()], io, ctx)?;
        }
    }
    Ok(())
}

pub fn cygpath_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("cygpath", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{USAGE}{HELP_TAIL}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) {
        write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("cygpath", "WinuxCmd")
        )?;
        return Ok(0);
    }
    match run(&p, io, ctx) {
        Ok(()) => Ok(0),
        Err(Exit(status)) => Ok(status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    fn run_in(sb: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let ctx = sb.ctx();
        let mut h = MemIo::new(stdin);
        let rc = cygpath_cmd(&os(args), &mut h.split(), &ctx).unwrap();
        (rc, h.out(), h.err())
    }

    fn cyg(args: &[&str]) -> (u32, String, String) {
        run_in(&ScratchCtx::new("cygpath"), args, "")
    }

    fn ok(args: &[&str]) -> String {
        let (rc, out, err) = cyg(args);
        assert_eq!(rc, 0, "{args:?}: {err}");
        out
    }

    fn assert_usage(args: &[&str]) {
        let (rc, out, err) = cyg(args);
        assert_eq!(rc, 1, "{args:?}");
        assert!(out.is_empty(), "{args:?}: {out}");
        assert!(
            err.starts_with("Usage: cygpath (-d|-m|-u|-w|-t TYPE)"),
            "{err}"
        );
        assert!(err.ends_with("Try `cygpath --help' for more information.\n"));
    }

    #[test]
    fn cygpath_unix_windows_mixed() {
        assert_eq!(
            ok(&["-u", r"C:\Users\Alice\file.txt"]),
            "/c/Users/Alice/file.txt\n"
        );
        assert_eq!(
            ok(&["-w", "/c/Users/Alice/file.txt"]),
            "C:\\Users\\Alice\\file.txt\n"
        );
        assert_eq!(ok(&["-m", "/cygdrive/d/work/a.txt"]), "D:/work/a.txt\n");
        assert_eq!(ok(&["-w", "-m", "/c/x"]), "C:/x\n");
        assert_eq!(ok(&["-t", "=Mixed", r"C:\x"]), "C:/x\n");
    }

    #[test]
    fn exclusive_output_types_and_forms() {
        for args in [
            &["-u", "-w", "x"][..],
            &["-u", "-d", "x"],
            &["-M", "-u", "x"],
            &["-M", "-w", "x"],
            &["-u", "-s", "x"],
            &["-u", "-l", "x"],
            &["-s", "x"],
            &["-M", "-s", "x"],
            &["-w", "-l", "-s", "x"],
            &["-d", "-l", "x"],
            &["-r", "x"],
            &["-r", "-m", "x"],
            &["-w", "-r", "-l", "x"],
            &["-t", "bogus", "x"],
            &["-C", "12x", "-w", "x"],
            &["-o", "-w", "x"],
            &[],
        ] {
            assert_usage(args);
        }
        // -i silences the usage error and succeeds.
        assert_eq!(cyg(&["-i"]), (0, String::new(), String::new()));
        assert_eq!(
            cyg(&["-i", "-u", "-w", "x"]),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn mount_mode_distinguishes_text_binary_and_query_failure() {
        assert_eq!(super::mode_label(Some(0x20000)), Some("text"));
        assert_eq!(super::mode_label(Some(0x10000)), Some("binary"));
        assert_eq!(super::mode_label(None), Some("binary"));
        assert_eq!(super::mode_label(Some(usize::MAX)), None);
    }

    #[test]
    fn static_mounts_match_longest_component_and_native_alias() {
        let table = r"C:/text\040files /text ntfs text,acl 0 0
C:/text\040files/bin /text/bin ntfs binary 0 0";
        assert_eq!(super::fstab_flags(table, "/text/doc"), Some(0x20000));
        assert_eq!(super::fstab_flags(table, r"c:\text files\a"), Some(0x20000));
        assert_eq!(super::fstab_flags(table, "/text/bin/foo"), Some(0x10000));
        assert_eq!(super::fstab_flags(table, "/textual"), None);
    }

    #[test]
    fn mode_reports_path_and_mode() {
        assert_eq!(ok(&["-M", r"C:\A", "b"]), "C:\\A: binary\nb: binary\n");
        let (rc, out, err) = cyg(&["-M", ""]);
        assert_eq!((rc, out.as_str()), (0, ""));
        assert_eq!(err, "cygpath: file '' - No such file or directory\n");
    }

    #[test]
    fn absolute_posix_input_is_not_rejoined() {
        assert_eq!(ok(&["-a", "/usr/bin"]), "/usr/bin\n");
        assert_eq!(ok(&["-a", "-u", "/opt/x"]), "/opt/x\n");
    }

    #[test]
    fn proc_cygdrive_restores_the_drive() {
        assert_eq!(ok(&["-w", "/proc/cygdrive/c/x"]), "C:\\x\n");
        assert_eq!(ok(&["-w", "/proc/cygdrive/c"]), "C:\\\n");
        assert_eq!(ok(&["-m", "/proc/cygdrive/d/a/b"]), "D:/a/b\n");
    }

    #[test]
    fn root_local_prefix() {
        assert_eq!(ok(&["-r", "-w", r"C:\x"]), "\\\\?\\C:\\x\n");
        assert_eq!(
            ok(&["--root-local", "-w", r"\\srv\share\x"]),
            "\\\\?\\UNC\\srv\\share\\x\n"
        );
        assert_eq!(ok(&["-w", r"\\?\C:\x"]), "C:\\x\n");
        assert_eq!(ok(&["-w", r"\\?\UNC\srv\s"]), "\\\\srv\\s\n");
    }

    #[test]
    fn system_folders_take_the_last_option_and_no_operands() {
        assert_eq!(ok(&["-W", "-S", "-w"]), ok(&["-S", "-w"]));
        assert_eq!(ok(&["-S", "-W", "-w"]), ok(&["-W", "-w"]));
        // 0x24 is CSIDL_WINDOWS, 36 the same number.
        assert_eq!(
            ok(&["-F", "0x24", "-w"]).to_lowercase(),
            ok(&["-W", "-w"]).to_lowercase()
        );
        assert_eq!(ok(&["-F", "36", "-w"]), ok(&["-F", "044", "-w"]));
        assert!(ok(&["-A", "-O", "-w"]).to_lowercase().contains("public"));
        assert!(!ok(&["-H", "-w"]).is_empty());
        assert!(ok(&["-d", "-W"]).contains('\\'));
        assert_usage(&["-W", "extra"]);

        let (rc, _, err) = cyg(&["-F", "zz"]);
        assert_eq!(rc, 1);
        assert_eq!(err, "cygpath: syntax error in special folder ID zz\n");
        let (rc, out, err) = cyg(&["-F", "999"]);
        assert_eq!((rc, out.as_str()), (0, ""));
        assert_eq!(err, "cygpath: failed to retrieve special folder path\n");
    }

    #[test]
    fn codepage_selects_the_output_encoding() {
        assert_eq!(super::parse_codepage("4294967296"), Some(0));
        assert_eq!(super::parse_codepage("4295032297"), Some(65001));
        assert_eq!(super::parse_codepage("-1"), Some(u32::MAX));
        assert_eq!(super::parse_codepage("1252x"), None);
        assert_eq!(
            super::parse_codepage("18446744073709551616"),
            Some(u32::MAX)
        );
        let sb = ScratchCtx::new("cygpath-cp");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let args = os(&["-C", "1252", "-w", "/c/caf\u{e9}"]);
        assert_eq!(cygpath_cmd(&args, &mut h.split(), &ctx).unwrap(), 0);
        assert_eq!(h.output, b"C:\\caf\xe9\n");
        assert_eq!(ok(&["-C", "utf8", "-w", "/c/x"]), "C:\\x\n");
        assert_eq!(ok(&["-C", "OEM", "-w", "/c/x"]), "C:\\x\n");
    }

    #[test]
    fn file_input_rules() {
        let sb = ScratchCtx::new("cygpath-file");
        assert_eq!(run_in(&sb, &["-wf-"], "/c/A\n/d/B\n").1, "C:\\A\nD:\\B\n");
        std::fs::write(sb.path("list"), "C:\\A\r\nD:\\B\r\n").unwrap();
        assert_eq!(run_in(&sb, &["-f", "list"], "").1, "/c/A\r\n/d/B\r\n");
        assert_eq!(run_in(&sb, &["-f", "-"], "C:\\A\n").1, "/c/A\n");

        let (rc, _, err) = run_in(&sb, &["-f", "list", "extra"], "");
        assert_eq!(rc, 1);
        assert!(err.starts_with("Usage: cygpath"));

        let (rc, _, err) = run_in(&sb, &["-f", "missing"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "cygpath: No such file or directory\n");
    }

    #[test]
    fn option_lines_apply_until_replaced() {
        let sb = ScratchCtx::new("cygpath-opts");
        std::fs::write(
            sb.path("o"),
            "C:\\x\n-w /c/x\n-u C:\\y\nfoo\n-m /d/z\nbar\n",
        )
        .unwrap();
        let (rc, out, err) = run_in(&sb, &["-o", "-f", "o"], "");
        assert_eq!(rc, 0, "{err}");
        assert_eq!(out, "C:\\x\nC:\\x\n/c/y\nfoo\nD:/z\nbar\n");

        // Without -o the same line is a name.
        let (_, out, _) = run_in(&sb, &["-f", "-"], "-w /c/x\n");
        assert_eq!(out, "-w /c/x\n");

        // An option line with no operand is a usage error.
        let (rc, _, err) = run_in(&sb, &["-o", "-f", "-"], "-w\n");
        assert_eq!(rc, 1);
        assert!(err.starts_with("Usage: cygpath"));
    }

    #[test]
    fn closing_a_null_handle_is_harmless() {
        assert_eq!(ok(&["-c", "0", "x"]), "x\n");
    }
}
