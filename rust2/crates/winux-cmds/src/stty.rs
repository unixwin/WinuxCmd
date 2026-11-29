//! `stty` — print or change terminal characteristics (`#1488`).
//!
//! Ported from `src/commands/stty.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('a'), long: "all", takes_value: false },
    OptSpec { short: Some('g'), long: "save", takes_value: false },
    OptSpec { short: Some('F'), long: "file", takes_value: true },
];

const HELP: &str = "\
Usage: stty [-a|--all] [-g|--save] [SETTING...]
Print or change terminal characteristics.

Handle the tty line connected to standard input, or the device named
by -F/--file.  With no arguments, prints all terminal settings in
human-readable form.

  -a, --all     print all current settings in human-readable form
  -g, --save    print all current settings in a stty-readable form
  -F, --file    open and use the specified device instead of stdin
      --help    display this help and exit
      --version output version information and exit
";

#[cfg(windows)]
mod sys {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    pub const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    pub const ENABLE_LINE_INPUT: u32 = 0x0002;
    pub const ENABLE_ECHO_INPUT: u32 = 0x0004;
    pub const ENABLE_ECHO_NEWLINE: u32 = 0x0004;

    #[repr(C)]
    #[derive(Default)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ConsoleScreenBufferInfo {
        dw_size: Coord,
        dw_cursor_position: Coord,
        w_attributes: u16,
        sr_window: SmallRect,
        dw_maximum_window_size: Coord,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(nStdHandle: u32) -> isize;
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *const u8,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: isize,
        ) -> isize;
        fn CloseHandle(hObject: isize) -> i32;
        fn GetConsoleMode(hConsoleHandle: isize, lpMode: *mut u32) -> i32;
        fn SetConsoleMode(hConsoleHandle: isize, dwMode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(
            hConsoleOutput: isize,
            lpConsoleScreenBufferInfo: *mut ConsoleScreenBufferInfo,
        ) -> i32;
        fn GetLastError() -> u32;
    }

    pub struct HandleGuard {
        pub handle: isize,
        close_on_drop: bool,
    }

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if self.close_on_drop && self.handle != 0 && self.handle != -1 {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    pub fn open_stdin_console() -> HandleGuard {
        const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
        let h = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        HandleGuard {
            handle: h,
            close_on_drop: false,
        }
    }

    pub fn open_device_console(path: &Path) -> Result<HandleGuard, u32> {
        const GENERIC_READ: u32 = 0x8000_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_SHARE_WRITE: u32 = 0x0000_0002;
        const OPEN_EXISTING: u32 = 3;
        const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

        let wide: Vec<u16> = OsStr::new(path.as_os_str())
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                0,
            )
        };
        if h == -1 || h == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(HandleGuard {
                handle: h,
                close_on_drop: true,
            })
        }
    }

    pub fn get_console_mode(h: isize) -> Option<u32> {
        let mut mode = 0u32;
        if unsafe { GetConsoleMode(h, &mut mode) } != 0 {
            Some(mode)
        } else {
            None
        }
    }

    pub fn set_console_mode(h: isize, mode: u32) -> bool {
        unsafe { SetConsoleMode(h, mode) != 0 }
    }

    pub fn console_window_size(h: isize) -> Option<(i32, i32)> {
        let mut csbi = ConsoleScreenBufferInfo::default();
        if unsafe { GetConsoleScreenBufferInfo(h, &mut csbi) } == 0 {
            return None;
        }
        let cols = (csbi.sr_window.right - csbi.sr_window.left + 1) as i32;
        let rows = (csbi.sr_window.bottom - csbi.sr_window.top + 1) as i32;
        Some((rows, cols))
    }
}

#[cfg(not(windows))]
mod sys {
    use std::path::Path;

    pub const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    pub const ENABLE_LINE_INPUT: u32 = 0x0002;
    pub const ENABLE_ECHO_INPUT: u32 = 0x0004;
    pub const ENABLE_ECHO_NEWLINE: u32 = 0x0004;

    pub struct HandleGuard {
        pub handle: isize,
    }

    pub fn open_stdin_console() -> HandleGuard {
        HandleGuard { handle: -1 }
    }

    pub fn open_device_console(_path: &Path) -> Result<HandleGuard, u32> {
        Err(2)
    }

    pub fn get_console_mode(_h: isize) -> Option<u32> {
        None
    }

    pub fn set_console_mode(_h: isize, _mode: u32) -> bool {
        false
    }

    pub fn console_window_size(_h: isize) -> Option<(i32, i32)> {
        None
    }
}

fn normalized_setting_name(setting: &str) -> &str {
    if setting != "-" {
        setting.strip_prefix('-').unwrap_or(setting)
    } else {
        setting
    }
}

fn is_value_setting(name: &str) -> bool {
    matches!(
        name,
        "intr"
            | "quit"
            | "erase"
            | "kill"
            | "eof"
            | "eol"
            | "eol2"
            | "swtch"
            | "start"
            | "stop"
            | "susp"
            | "dsusp"
            | "rprnt"
            | "werase"
            | "lnext"
            | "discard"
            | "flush"
            | "status"
            | "min"
            | "time"
            | "rows"
            | "cols"
            | "columns"
            | "line"
            | "ispeed"
            | "ospeed"
    )
}

fn is_integer_value_setting(name: &str) -> bool {
    matches!(
        name,
        "rows" | "cols" | "columns" | "line" | "min" | "time" | "ispeed" | "ospeed"
    )
}

fn is_decimal_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_reversible_setting(name: &str) -> bool {
    matches!(
        name,
        "parenb"
            | "parodd"
            | "hupcl"
            | "hup"
            | "cstopb"
            | "cread"
            | "clocal"
            | "crtscts"
            | "ignbrk"
            | "brkint"
            | "ignpar"
            | "parmrk"
            | "inpck"
            | "istrip"
            | "inlcr"
            | "igncr"
            | "icrnl"
            | "ixon"
            | "ixoff"
            | "tandem"
            | "iuclc"
            | "ixany"
            | "imaxbel"
            | "iutf8"
            | "opost"
            | "olcuc"
            | "ocrnl"
            | "onlcr"
            | "onocr"
            | "onlret"
            | "ofill"
            | "ofdel"
            | "isig"
            | "icanon"
            | "iexten"
            | "echo"
            | "echoe"
            | "crterase"
            | "echok"
            | "echonl"
            | "noflsh"
            | "xcase"
            | "tostop"
            | "echoprt"
            | "prterase"
            | "echoctl"
            | "ctlecho"
            | "echoke"
            | "crtkill"
            | "flusho"
            | "extproc"
            | "drain"
    )
}

fn is_known_noarg_setting(name: &str) -> bool {
    is_reversible_setting(name)
        || matches!(
            name,
            "sane"
                | "raw"
                | "cooked"
                | "cbreak"
                | "ek"
                | "evenp"
                | "parity"
                | "oddp"
                | "nl"
                | "pass8"
                | "litout"
                | "decctlq"
                | "tabs"
                | "lcase"
                | "LCASE"
                | "crt"
                | "dec"
                | "cs5"
                | "cs6"
                | "cs7"
                | "cs8"
                | "nl0"
                | "nl1"
                | "cr0"
                | "cr1"
                | "cr2"
                | "cr3"
                | "tab0"
                | "tab1"
                | "tab2"
                | "tab3"
                | "bs0"
                | "bs1"
                | "vt0"
                | "vt1"
                | "ff0"
                | "ff1"
        )
}

fn is_recover_form(setting: &str) -> bool {
    if !setting.contains(':') {
        return false;
    }
    let fields: Vec<&str> = setting.split(':').collect();
    if fields.len() != 36 {
        return false;
    }
    fields
        .iter()
        .all(|f| !f.is_empty() && f.len() <= 8 && f.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn print_try_help(io: &mut Io) {
    let _ = writeln!(io.stderr, "Try 'stty --help' for more information.");
}

fn validate_settings(settings: &[String], io: &mut Io) -> bool {
    let mut i = 0usize;
    while i < settings.len() {
        let setting = &settings[i];
        if is_recover_form(setting) {
            i += 1;
            continue;
        }
        let name = normalized_setting_name(setting);
        let negated = setting.len() > 1 && setting.starts_with('-');
        if is_value_setting(name) && negated {
            let _ = writeln!(io.stderr, "stty: invalid argument '{setting}'");
            print_try_help(io);
            return false;
        }
        if is_value_setting(name) {
            if i + 1 >= settings.len() {
                let _ = writeln!(io.stderr, "stty: missing argument to '{name}'");
                print_try_help(io);
                return false;
            }
            if is_integer_value_setting(name) && !is_decimal_token(&settings[i + 1]) {
                let _ = writeln!(io.stderr, "stty: invalid argument '{}'", settings[i + 1]);
                print_try_help(io);
                return false;
            }
            i += 2;
            continue;
        }
        if is_known_noarg_setting(name) && negated && !is_reversible_setting(name) {
            let _ = writeln!(io.stderr, "stty: invalid argument '{setting}'");
            print_try_help(io);
            return false;
        }
        if is_known_noarg_setting(name) || is_decimal_token(setting) {
            i += 1;
            continue;
        }
        let _ = writeln!(io.stderr, "stty: invalid argument '{setting}'");
        print_try_help(io);
        return false;
    }
    true
}

fn print_console_settings(h: isize, io: &mut Io) {
    let Some(mode) = sys::get_console_mode(h) else {
        let _ = writeln!(io.stderr, "stty: standard input: Not a terminal");
        return;
    };
    let _ = writeln!(
        io.stdout,
        "intr = ^C; quit = ^\\; erase = ^?; kill = ^U; eof = ^D; eol = <undef>; eol2 = <undef>; swtch = <undef>; start = ^Q; stop = ^S; susp = ^Z; rprnt = ^R; werase = ^W; lnext = ^V; discard = ^O; "
    );
    let min_val = if (mode & sys::ENABLE_PROCESSED_INPUT) != 0 {
        1
    } else {
        0
    };
    let _ = writeln!(io.stdout, "min = {min_val}; time = 0; ");
    let (rows, cols) = sys::console_window_size(h).unwrap_or((0, 0));
    let _ = writeln!(
        io.stdout,
        "speed 38400 baud; rows {rows}; columns {cols}; line = 0;"
    );
    let ignbrk = if (mode & sys::ENABLE_PROCESSED_INPUT) != 0 {
        "-ignbrk"
    } else {
        "ignbrk"
    };
    let icrnl = if (mode & sys::ENABLE_PROCESSED_INPUT) != 0 {
        "icrnl"
    } else {
        "-icrnl"
    };
    let _ = writeln!(
        io.stdout,
        " {ignbrk} -brkint -parmrk -istrip -inlcr -igncr {icrnl} -ixon -ixoff -iuclc -ixany -imaxbel -iutf8"
    );
    let _ = writeln!(
        io.stdout,
        " -opost -olcuc -ocrnl -onlcr -onocr -onlret -ofill -ofdel nl0 cr0 tab0 bs0 vt0 ff0"
    );
    let echo = if (mode & sys::ENABLE_ECHO_INPUT) != 0 {
        "echo"
    } else {
        "-echo"
    };
    let echok = if (mode & sys::ENABLE_LINE_INPUT) != 0 {
        "echok"
    } else {
        "-echok"
    };
    let echoctl = if (mode & sys::ENABLE_ECHO_INPUT) != 0 {
        "echoctl"
    } else {
        "-echoctl"
    };
    let echoke = if (mode & sys::ENABLE_ECHO_INPUT) != 0 {
        "echoke"
    } else {
        "-echoke"
    };
    let _ = writeln!(
        io.stdout,
        " {echo} -echoe {echok} -echonl -noflsh -tostop {echoctl} -echoprt {echoke} -flusho -extproc"
    );
    let _ = writeln!(io.stdout, "sane -icanon");
}

fn print_machine_readable(h: isize, io: &mut Io) {
    let Some(mode) = sys::get_console_mode(h) else {
        return;
    };
    let processed = (mode & sys::ENABLE_PROCESSED_INPUT) != 0;
    let line_input = (mode & sys::ENABLE_LINE_INPUT) != 0;
    let echo_input = (mode & sys::ENABLE_ECHO_INPUT) != 0;

    let iflag: u32 = if processed { 0x100 } else { 0 };
    let oflag: u32 = 0;
    let cflag: u32 = 0x30 | 0x80;
    let mut lflag: u32 = 0;
    if processed {
        lflag |= 0x1;
    }
    if line_input {
        lflag |= 0x2 | 0x40;
    }
    if echo_input {
        lflag |= 0x8 | 0x200 | 0x800;
    }
    let min_cc = if processed { "1" } else { "0" };
    let mut out = format!(
        "{iflag:x}:{oflag:x}:{cflag:x}:{lflag:x}:0:3:1c:7f:15:4:0:{min_cc}:ff:13:13:1a:ff:12:f:17:16:ff:"
    );
    for _ in 0..12 {
        out.push_str("0:");
    }
    out.push_str("38400:38400");
    let _ = writeln!(io.stdout, "{out}");
}

fn apply_setting(h: isize, setting: &str) -> bool {
    let mut mode = sys::get_console_mode(h).unwrap_or(0);
    if is_recover_form(setting) {
        return true;
    }
    match setting {
        "sane" => {
            return sys::set_console_mode(
                h,
                sys::ENABLE_PROCESSED_INPUT
                    | sys::ENABLE_LINE_INPUT
                    | sys::ENABLE_ECHO_INPUT
                    | sys::ENABLE_ECHO_NEWLINE,
            );
        }
        "raw" => return sys::set_console_mode(h, 0),
        "cooked" | "-raw" => {
            return sys::set_console_mode(
                h,
                sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT,
            );
        }
        "cbreak" => {
            return sys::set_console_mode(
                h,
                sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_ECHO_INPUT,
            );
        }
        _ => {}
    }

    let (value, name) = if let Some(rest) = setting.strip_prefix('-') {
        (false, rest)
    } else {
        (true, setting)
    };
    match name {
        "echo" => {
            if value {
                mode |= sys::ENABLE_ECHO_INPUT;
            } else {
                mode &= !sys::ENABLE_ECHO_INPUT;
            }
            return sys::set_console_mode(h, mode);
        }
        "icanon" => {
            if value {
                mode |= sys::ENABLE_LINE_INPUT;
            } else {
                mode &= !sys::ENABLE_LINE_INPUT;
            }
            return sys::set_console_mode(h, mode);
        }
        "isig" => {
            if value {
                mode |= sys::ENABLE_PROCESSED_INPUT;
            } else {
                mode &= !sys::ENABLE_PROCESSED_INPUT;
            }
            return sys::set_console_mode(h, mode);
        }
        _ => {}
    }
    is_known_noarg_setting(name) || is_value_setting(name) || is_decimal_token(setting)
}

pub fn stty_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // Strip hidden ---debug before argopt::parse, and stop option parsing
    // on negative settings like `-echo` / `-icanon` by passing them as positionals.
    let mut pre_args: Vec<OsString> = Vec::with_capacity(args.len());
    let mut extra_settings: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut all = false;
    let mut save = false;
    let mut device = String::new();

    while i < args.len() {
        let s = args[i].to_string_lossy();
        if s == "---debug" {
            i += 1;
            continue;
        }
        if s == "--help" {
            let _ = write!(io.stdout, "{HELP}");
            return Ok(0);
        }
        if s == "--version" {
            let _ = write!(
                io.stdout,
                "{}",
                gnuhelp::coreutils_version("stty", "WinuxCmd")
            );
            return Ok(0);
        }
        if s == "-a" || s == "--all" {
            all = true;
            i += 1;
            continue;
        }
        if s == "-g" || s == "--save" {
            save = true;
            i += 1;
            continue;
        }
        if s == "-F" || s == "--file" {
            if i + 1 < args.len() {
                device = args[i + 1].to_string_lossy().into_owned();
                i += 2;
                continue;
            }
            pre_args.push(args[i].clone());
            i += 1;
            continue;
        }
        if let Some(v) = s.strip_prefix("--file=").or_else(|| s.strip_prefix("-F")) {
            if s.starts_with("--file=") || s.len() > 2 {
                device = v.to_string();
                i += 1;
                continue;
            }
        }
        if s.starts_with("--") && s != "--" {
            pre_args.push(args[i].clone());
            i += 1;
            continue;
        }
        extra_settings.push(s.into_owned());
        i += 1;
    }

    if !pre_args.is_empty() {
        let parsed = match argopt::parse("stty", &pre_args, OPTS, io, ctx, 1) {
            Ok(p) => p,
            Err(rc) => return Ok(rc),
        };
        if parsed.has("all") {
            all = true;
        }
        if parsed.has("save") {
            save = true;
        }
        if let Some(f) = parsed.value_of("file") {
            device = f.to_string();
        }
    }

    let mut size_req = false;
    let mut speed_req = false;
    let mut settings: Vec<String> = Vec::new();
    let mut idx = 0usize;
    while idx < extra_settings.len() {
        let s = &extra_settings[idx];
        let name = normalized_setting_name(s);
        if is_value_setting(name) {
            settings.push(s.clone());
            if idx + 1 < extra_settings.len() {
                settings.push(extra_settings[idx + 1].clone());
                idx += 2;
            } else {
                idx += 1;
            }
            continue;
        }
        if s == "size" {
            size_req = true;
        } else if s == "speed" {
            speed_req = true;
        } else {
            settings.push(s.clone());
        }
        idx += 1;
    }

    let output_styles =
        (all as usize) + (save as usize) + (size_req as usize) + (speed_req as usize);
    if output_styles > 1 {
        let _ = writeln!(
            io.stderr,
            "stty: the options for verbose and stty-readable output styles are"
        );
        let _ = writeln!(io.stderr, "mutually exclusive");
        return Ok(1);
    }
    if output_styles > 0 && !settings.is_empty() {
        let _ = writeln!(
            io.stderr,
            "stty: when specifying an output style, modes may not be set"
        );
        return Ok(1);
    }
    if !validate_settings(&settings, io) {
        return Ok(1);
    }

    let guard = if !device.is_empty() {
        let resolved = fsutil::resolve(ctx, &device);
        if !Path::new(&resolved).exists() {
            let _ = writeln!(
                io.stderr,
                "stty: {}: No such file or directory",
                fsutil::quotef(&device)
            );
            return Ok(1);
        }
        match sys::open_device_console(&resolved) {
            Ok(g) => g,
            Err(_) => {
                let _ = writeln!(io.stderr, "stty: {device}: Permission denied");
                return Ok(1);
            }
        }
    } else {
        sys::open_stdin_console()
    };

    if sys::get_console_mode(guard.handle).is_none() {
        let target = if device.is_empty() {
            "standard input"
        } else {
            device.as_str()
        };
        let _ = writeln!(
            io.stderr,
            "stty: '{target}': Inappropriate ioctl for device"
        );
        return Ok(1);
    }

    if !settings.is_empty() {
        let mut ok = true;
        let mut j = 0usize;
        while j < settings.len() {
            let s = &settings[j];
            let name = normalized_setting_name(s);
            if is_value_setting(name) {
                j += 2;
                continue;
            }
            if !apply_setting(guard.handle, s) {
                let _ = writeln!(io.stderr, "stty: invalid argument '{s}'");
                print_try_help(io);
                ok = false;
            }
            j += 1;
        }
        return Ok(if ok { 0 } else { 1 });
    }

    if size_req {
        let Some((rows, cols)) = sys::console_window_size(guard.handle) else {
            let target = if device.is_empty() {
                "standard input"
            } else {
                device.as_str()
            };
            let _ = writeln!(io.stderr, "stty: {target}: Inappropriate ioctl for device");
            return Ok(1);
        };
        let _ = writeln!(io.stdout, "{rows} {cols}");
        return Ok(0);
    }

    if speed_req {
        let _ = writeln!(io.stdout, "38400");
        return Ok(0);
    }

    if save {
        print_machine_readable(guard.handle, io);
        return Ok(0);
    }

    print_console_settings(guard.handle, io);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn validation_and_mutual_exclusion() {
        let sc = ScratchCtx::new("stty-val");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("");
        let args1 = vec![OsString::from("-cs8")];
        assert_eq!(stty_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 1);
        assert!(io1.err().contains("invalid argument '-cs8'"));

        let mut io2 = MemIo::new("");
        let args2 = vec![OsString::from("-a"), OsString::from("-g")];
        assert_eq!(stty_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 1);
        assert!(io2.err().contains("mutually exclusive"));

        let mut io3 = MemIo::new("");
        let args3 = vec![OsString::from("-a"), OsString::from("echo")];
        assert_eq!(stty_cmd(&args3, &mut io3.split(), &ctx).unwrap(), 1);
        assert!(io3.err().contains("modes may not be set"));
    }

    #[test]
    fn recover_form_validation() {
        assert!(!is_recover_form("0:0:0:0:0:0:0:0:0:0"));
        let valid = "100:0:bf:8a3b:0:3:1c:7f:15:4:0:1:ff:13:13:1a:ff:12:f:17:16:ff:0:0:0:0:0:0:0:0:0:0:0:0:38400:38400";
        assert!(is_recover_form(valid));
    }
}
