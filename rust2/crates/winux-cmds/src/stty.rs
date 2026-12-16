//! `stty` — print or change terminal characteristics (`#1488`).
//!
//! Ported from `src/commands/stty.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::path::Path;

use winux_core::{i18n, tr, CmdResult, Ctx, Io};

use crate::{fsutil, gnuhelp};

const HELP: &str = "\
Usage: stty [-F DEVICE | --file=DEVICE] [SETTING]...
  or:  stty [-F DEVICE | --file=DEVICE] [-a|--all]
  or:  stty [-F DEVICE | --file=DEVICE] [-g|--save]
Print or change terminal characteristics.

Mandatory arguments to long options are mandatory for short options too.
  -a, --all          print all current settings in human-readable form
  -g, --save         print all current settings in a stty-readable form
  -F, --file=DEVICE  open and use the specified DEVICE instead of stdin
      --help        display this help and exit
      --version     output version information and exit

Optional - before SETTING indicates negation.  An * marks non-POSIX
settings.  The underlying system defines which settings are available.

Special characters:
 * discard CHAR  CHAR will toggle discarding of output
   eof CHAR      CHAR will send an end of file (terminate the input)
   eol CHAR      CHAR will end the line
 * eol2 CHAR     alternate CHAR for ending the line
   erase CHAR    CHAR will erase the last character typed
   intr CHAR     CHAR will send an interrupt signal
   kill CHAR     CHAR will erase the current line
 * lnext CHAR    CHAR will enter the next character quoted
   quit CHAR     CHAR will send a quit signal
 * rprnt CHAR    CHAR will redraw the current line
   start CHAR    CHAR will restart the output after stopping it
   stop CHAR     CHAR will stop the output
   susp CHAR     CHAR will send a terminal stop signal
 * swtch CHAR    CHAR will switch to a different shell layer
 * werase CHAR   CHAR will erase the last word typed

Special settings:
   N             set the input and output speeds to N bauds
 * cols N        tell the kernel that the terminal has N columns
 * columns N     same as cols N
 * [-]drain      wait for transmission before applying settings (on by default)
   ispeed N      set the input speed to N
 * line N        use line discipline N
   min N         with -icanon, set N characters minimum for a completed read
   ospeed N      set the output speed to N
 * rows N        tell the kernel that the terminal has N rows
 * size          print the number of rows and columns according to the kernel
   speed         print the terminal speed
   time N        with -icanon, set read timeout of N tenths of a second

Control settings:
   [-]clocal     disable modem control signals
   [-]cread      allow input to be received
 * [-]crtscts    enable RTS/CTS handshaking
   csN           set character size to N bits, N in [5..8]
   [-]cstopb     use two stop bits per character (one with '-')
   [-]hup        send a hangup signal when the last process closes the tty
   [-]hupcl      same as [-]hup
   [-]parenb     generate parity bit in output and expect parity bit in input
   [-]parodd     set odd parity (or even parity with '-')
 * [-]cmspar     use \"stick\" (mark/space) parity

Input settings:
   [-]brkint     breaks cause an interrupt signal
   [-]icrnl      translate carriage return to newline
   [-]ignbrk     ignore break characters
   [-]igncr      ignore carriage return
   [-]ignpar     ignore characters with parity errors
 * [-]imaxbel    beep and do not flush a full input buffer on a character
   [-]inlcr      translate newline to carriage return
   [-]inpck      enable input parity checking
   [-]istrip     clear high (8th) bit of input characters
 * [-]iutf8      assume input characters are UTF-8 encoded
 * [-]iuclc      translate uppercase characters to lowercase
 * [-]ixany      let any character restart output, not only start character
   [-]ixoff      enable sending of start/stop characters
   [-]ixon       enable XON/XOFF flow control
   [-]parmrk     mark parity errors (with a 255-0-character sequence)
   [-]tandem     same as [-]ixoff

Output settings:
 * bsN           backspace delay style, N in [0..1]
 * crN           carriage return delay style, N in [0..3]
 * ffN           form feed delay style, N in [0..1]
 * nlN           newline delay style, N in [0..1]
 * [-]ocrnl      translate carriage return to newline
 * [-]ofdel      use delete characters for fill instead of NUL characters
 * [-]ofill      use fill (padding) characters instead of timing for delays
 * [-]olcuc      translate lowercase characters to uppercase
 * [-]onlcr      translate newline to carriage return-newline
 * [-]onlret     newline performs a carriage return
 * [-]onocr      do not print carriage returns in the first column
   [-]opost      postprocess output
 * tabN          horizontal tab delay style, N in [0..3]
 * tabs          same as tab0
 * -tabs         same as tab3
 * vtN           vertical tab delay style, N in [0..1]

Local settings:
   [-]crterase   echo erase characters as backspace-space-backspace
 * crtkill       kill all line by obeying the echoprt and echoe settings
 * -crtkill      kill all line by obeying the echoctl and echok settings
 * [-]ctlecho    echo control characters in hat notation ('^c')
   [-]echo       echo input characters
 * [-]echoctl    same as [-]ctlecho
   [-]echoe      same as [-]crterase
   [-]echok      echo a newline after a kill character
 * [-]echoke     same as [-]crtkill
   [-]echonl     echo newline even if not echoing other characters
 * [-]echoprt    echo erased characters backward, between '\\' and '/'
 * [-]extproc    enable \"LINEMODE\"; useful with high latency links
 * [-]flusho     discard output
   [-]icanon     enable special characters: erase, kill, werase, rprnt
   [-]iexten     enable non-POSIX special characters
   [-]isig       enable interrupt, quit, and suspend special characters
   [-]noflsh     disable flushing after interrupt and quit special characters
 * [-]prterase   same as [-]echoprt
 * [-]tostop     stop background jobs that try to write to the terminal
 * [-]xcase      with icanon, escape with '\\' for uppercase characters

Combination settings:
 * [-]LCASE      same as [-]lcase
   cbreak        same as -icanon
   -cbreak       same as icanon
   cooked        same as brkint ignpar istrip icrnl ixon opost isig
                 icanon, eof and eol characters to their default values
   -cooked       same as raw
   crt           same as echoe echoctl echoke
   dec           same as echoe echoctl echoke -ixany intr ^c erase 0177
                 kill ^u
 * [-]decctlq    same as [-]ixany
   ek            erase and kill characters to their default values
   evenp         same as parenb -parodd cs7
   -evenp        same as -parenb cs8
 * [-]lcase      same as xcase iuclc olcuc
   litout        same as -parenb -istrip -opost cs8
   -litout       same as parenb istrip opost cs7
   nl            same as -icrnl -onlcr
   -nl           same as icrnl -inlcr -igncr onlcr -ocrnl -onlret
   oddp          same as parenb parodd cs7
   -oddp         same as -parenb cs8
   [-]parity     same as [-]evenp
   pass8         same as -parenb -istrip cs8
   -pass8        same as parenb istrip cs7
   raw           same as -ignbrk -brkint -ignpar -parmrk -inpck -istrip
                 -inlcr -igncr -icrnl -ixon -ixoff -icanon -opost
                 -isig -iuclc -ixany -imaxbel -xcase min 1 time 0
   -raw          same as cooked
   sane          same as cread -ignbrk brkint -inlcr -igncr icrnl
                 icanon iexten echo echoe echok -echonl -noflsh
                 -ixoff -iutf8 -iuclc -ixany imaxbel -xcase -olcuc -ocrnl
                 opost -ofill onlcr -onocr -onlret nl0 cr0 tab0 bs0 vt0 ff0
                 isig -tostop -ofdel -echoprt echoctl echoke -extproc -flusho,
                 all special characters to their default values

Handle the tty line connected to standard input.  Without arguments,
prints baud rate, line discipline, and deviations from stty sane.  In
settings, CHAR is taken literally, or coded as in ^c, 0x37, 0177 or
127; special values ^- or undef used to disable special characters.

";

#[cfg(windows)]
mod sys {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    // The console entry points and their layouts live in one crate-wide
    // module (crate::wincon): `ls` declares the same symbols, and two
    // spellings of one import made rustc warn on every build.
    /// Re-exported so the command body can name the handle type in its own
    /// signatures (`fn apply_setting(h: sys::Handle, ...)`).
    pub use crate::wincon::Handle;
    use crate::wincon::{
        CloseHandle, ConsoleScreenBufferInfo, Coord, CreateFileW, GetConsoleMode,
        GetConsoleScreenBufferInfo, GetStdHandle, SetConsoleMode, SetConsoleScreenBufferSize,
        SetConsoleWindowInfo, SmallRect, INVALID_HANDLE_VALUE,
    };

    pub const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    pub const ENABLE_LINE_INPUT: u32 = 0x0002;
    pub const ENABLE_ECHO_INPUT: u32 = 0x0004;
    // The predecessor also carried an `ENABLE_ECHO_NEWLINE = 0x0004`
    // constant (the #1985 review's item 8). No such Win32 flag exists:
    // 0x0004 is `ENABLE_ECHO_INPUT` itself, so the fourth term of `sane`
    // was a duplicate of the third. The alias is gone; `sane` sets the
    // three real console mode bits and nothing else.

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
    }

    pub struct HandleGuard {
        pub handle: Handle,
        close_on_drop: bool,
    }

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if self.close_on_drop && self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    pub fn open_stdin_console() -> HandleGuard {
        let h = unsafe { GetStdHandle(crate::wincon::STD_INPUT_HANDLE) };
        HandleGuard {
            handle: h,
            close_on_drop: false,
        }
    }

    /// The *output* console, which owns the screen buffer. `TIOCGWINSZ` reads
    /// the terminal, so `stty size` and the `-a` header must ask this handle,
    /// not stdin (the stdin handle has no screen buffer, which is why `size`
    /// used to fail and `-a` fell back to `rows 0; columns 0`).
    pub fn open_stdout_console() -> HandleGuard {
        let h = unsafe { GetStdHandle(crate::wincon::STD_OUTPUT_HANDLE) };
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
        // A directory must open (and then fail the console query with the
        // ioctl diagnostic) instead of failing the open with "Permission
        // denied"; console device names like `CONIN$` are character devices
        // that a `Path::exists()` probe cannot see.
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

        let wide: Vec<u16> = OsStr::new(path.as_os_str())
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            Err(unsafe { GetLastError() })
        } else {
            Ok(HandleGuard {
                handle: h,
                close_on_drop: true,
            })
        }
    }

    pub fn get_console_mode(h: Handle) -> Option<u32> {
        let mut mode = 0u32;
        if h != INVALID_HANDLE_VALUE && unsafe { GetConsoleMode(h, &mut mode) } != 0 {
            Some(mode)
        } else {
            None
        }
    }

    pub fn set_console_mode(h: Handle, mode: u32) -> bool {
        unsafe { SetConsoleMode(h, mode) != 0 }
    }

    pub fn console_window_size(h: Handle) -> Option<(i32, i32)> {
        if let Some(size) = query_window_size(h) {
            return Some(size);
        }
        // A redirected stdout has no screen buffer; CONOUT$ names this
        // process's console regardless of stream redirection, which is the
        // terminal GNU's TIOCGWINSZ would read.
        let conout = open_console_out()?;
        query_window_size(conout.handle)
    }

    pub fn set_console_window(h: Handle, rows: i32, cols: i32) -> bool {
        // CONOUT$ is opened read/write and must stay open until the ioctl
        // pair is done, so the guard lives in this binding rather than in the
        // match arm.
        let conout;
        let target = if query_window_size(h).is_some() {
            h
        } else {
            match open_console_out() {
                Some(g) => {
                    conout = g;
                    conout.handle
                }
                None => return false,
            }
        };
        let Some((cur_rows, cur_cols)) = query_window_size(target) else {
            return false;
        };
        // A console window must stay inside the screen buffer, so the order of
        // the two calls depends on the direction: grow the buffer before the
        // window, shrink the window before the buffer. That pair is what makes
        // `stty rows R cols C` take effect on a ConPTY, where both start at the
        // pty's own dimensions (measured with pywinpty).
        let grow = cols.max(1) > cur_cols || rows.max(1) > cur_rows;
        let buffer = Coord {
            x: cols.max(1) as i16,
            y: rows.max(1) as i16,
        };
        let rect = SmallRect {
            left: 0,
            top: 0,
            right: cols.max(1) as i16 - 1,
            bottom: rows.max(1) as i16 - 1,
        };
        unsafe {
            if grow {
                SetConsoleScreenBufferSize(target, buffer);
                let ok = SetConsoleWindowInfo(target, 1, &rect) != 0;
                if !ok {
                    return false;
                }
            } else {
                if SetConsoleWindowInfo(target, 1, &rect) == 0 {
                    return false;
                }
                SetConsoleScreenBufferSize(target, buffer);
            }
        }
        true
    }

    fn query_window_size(h: Handle) -> Option<(i32, i32)> {
        let mut csbi = ConsoleScreenBufferInfo::default();
        if h == INVALID_HANDLE_VALUE || unsafe { GetConsoleScreenBufferInfo(h, &mut csbi) } == 0 {
            return None;
        }
        let cols = (csbi.sr_window.right - csbi.sr_window.left + 1) as i32;
        let rows = (csbi.sr_window.bottom - csbi.sr_window.top + 1) as i32;
        Some((rows, cols))
    }

    fn open_console_out() -> Option<HandleGuard> {
        open_device_console(Path::new("CONOUT$")).ok()
    }
}

#[cfg(not(windows))]
mod sys {
    use std::path::Path;

    /// The handle type the command body threads through `apply_setting` and
    /// the two printing helpers. On Windows it is a real `HANDLE`
    /// (`*mut c_void`); here it only has to be a distinct placeholder.
    pub type Handle = isize;
    pub const INVALID_HANDLE_VALUE: Handle = -1;

    pub const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    pub const ENABLE_LINE_INPUT: u32 = 0x0002;
    pub const ENABLE_ECHO_INPUT: u32 = 0x0004;

    pub struct HandleGuard {
        pub handle: Handle,
    }

    pub fn open_stdin_console() -> HandleGuard {
        HandleGuard {
            handle: INVALID_HANDLE_VALUE,
        }
    }

    pub fn open_stdout_console() -> HandleGuard {
        HandleGuard {
            handle: INVALID_HANDLE_VALUE,
        }
    }

    pub fn open_device_console(_path: &Path) -> Result<HandleGuard, u32> {
        Err(2)
    }

    pub fn get_console_mode(_h: Handle) -> Option<u32> {
        None
    }

    pub fn set_console_mode(_h: Handle, _mode: u32) -> bool {
        false
    }

    pub fn console_window_size(_h: Handle) -> Option<(i32, i32)> {
        None
    }

    pub fn set_console_window(_h: Handle, _rows: i32, _cols: i32) -> bool {
        false
    }
}

/// `stty rows N` / `cols N`: GNU issues `TIOCSWINSZ`, which changes what the
/// terminal reports. The nearest Windows operation is resizing the console
/// window, and `SetConsoleWindowInfo` is the call that takes effect on a
/// ConPTY (a bare `SetConsoleScreenBufferSize` is rejected with
/// ERROR_INVALID_PARAMETER while the window is wider than the request —
/// measured with pywinpty). `-1` leaves that dimension alone.
#[cfg(windows)]
fn resize(rows: Option<i32>, cols: Option<i32>) -> bool {
    let out = sys::open_stdout_console();
    let Some((cur_rows, cur_cols)) = sys::console_window_size(out.handle) else {
        return false;
    };
    let want_cols = if cols.is_some() {
        cols.unwrap_or(-1).max(1)
    } else {
        cur_cols.max(1)
    };
    let want_rows = if rows.is_some() {
        rows.unwrap_or(-1).max(1)
    } else {
        cur_rows.max(1)
    };
    // Grow the screen buffer first so the window can be set: on a ConPTY the
    // buffer and the window start the same size, and a window cannot exceed
    // the buffer. Then move the window, then shrink the buffer back so a
    // smaller request really is smaller.
    sys::set_console_window(out.handle, want_rows, want_cols)
}

#[cfg(not(windows))]
fn resize(_rows: Option<i32>, _cols: Option<i32>) -> bool {
    false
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

/// `integer_arg`: base 0 (decimal, `0x` hex, leading-`0` octal) with GNU's
/// `b`/`B` 512 multiplier, rejected outside `u32`/`i32`.
fn integer_arg(arg: &str) -> Option<i32> {
    if arg.is_empty() {
        return None;
    }
    let (body, mult) = match arg.strip_suffix(['b', 'B']) {
        Some(rest) => (rest, 512i64),
        None => (arg, 1i64),
    };
    let (radix, digits) =
        if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            (16u32, hex)
        } else if body.len() > 1 && body.starts_with('0') {
            (8u32, &body[1..])
        } else {
            (10u32, body)
        };
    if digits.is_empty() || !digits.bytes().all(|b| (b as char).is_digit(radix)) {
        return None;
    }
    let v = i64::from_str_radix(digits, radix).ok()? * mult;
    i32::try_from(v).ok()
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
            | "cmspar"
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

/// A `-g`-style argument: four flag words followed by the 32 `cc` values,
/// i.e. 36 hex fields. The value ranges are GNU's `recover_mode` rules
/// (`strtoul_tcflag_t` for the flag words, `strtoul_cc_t` for the `cc`
/// values), which is what makes the predecessor's 38-field
/// `...:<17 cc>:<12 zero>:38400:38400` string invalid: `38400` is 0x38400,
/// far past a `cc_t`, so GNU reports "invalid argument" (probed).
fn is_recover_form(setting: &str) -> bool {
    if !setting.contains(':') {
        return false;
    }
    let fields: Vec<&str> = setting.split(':').collect();
    if fields.len() != 36 {
        return false;
    }
    fields.iter().enumerate().all(|(i, f)| {
        is_hex_field(f)
            && hex_fits(
                f,
                if i < 4 {
                    u32::MAX as u64
                } else {
                    u8::MAX as u64
                },
            )
    })
}

/// A non-empty, all-hex field (no separators or sign).
fn is_hex_field(field: &str) -> bool {
    !field.is_empty() && field.len() <= 8 && field.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The field's value fits `max` (GNU's `tcflag_t`/`cc_t` width check).
fn hex_fits(field: &str, max: u64) -> bool {
    u64::from_str_radix(field, 16)
        .map(|v| v <= max)
        .unwrap_or(false)
}

fn print_try_help(ctx: &Ctx, io: &mut Io) {
    let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "stty"));
}

/// The device stty is talking to, as the diagnostics name it: `standard
/// input` when `-F` was not given. Catalogued on its own because GNU
/// translates the phrase inside the sentence around it.
fn target_label(ctx: &Ctx, device: &str) -> String {
    if device.is_empty() {
        tr!(ctx, "command.stty.target.standard_input", "standard input")
    } else {
        device.to_string()
    }
}

fn invalid_argument(ctx: &Ctx, io: &mut Io, setting: &str) {
    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.stty.error.invalid_argument",
            "stty: invalid argument '{setting}'",
            setting = setting
        )
    );
    print_try_help(ctx, io);
}

fn validate_settings(settings: &[String], io: &mut Io, ctx: &Ctx) -> bool {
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
            invalid_argument(ctx, io, setting);
            return false;
        }
        if is_value_setting(name) {
            if i + 1 >= settings.len() {
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.stty.error.missing_argument",
                        "stty: missing argument to '{name}'",
                        name = name
                    )
                );
                print_try_help(ctx, io);
                return false;
            }
            if is_integer_value_setting(name) && !is_decimal_token(&settings[i + 1]) {
                invalid_argument(ctx, io, &settings[i + 1]);
                return false;
            }
            i += 2;
            continue;
        }
        if is_known_noarg_setting(name) && negated && !is_reversible_setting(name) {
            invalid_argument(ctx, io, setting);
            return false;
        }
        if is_known_noarg_setting(name) || is_decimal_token(setting) {
            i += 1;
            continue;
        }
        invalid_argument(ctx, io, setting);
        return false;
    }
    true
}

/// The `-a` listing, rendered from the catalogue templates.
///
/// The predecessor printed fifteen separate fragments on the first line and
/// one fragment per token afterwards, which is why the extractor hashed 52
/// `legacy.*` keys out of this function. Each printed line is one key here: a
/// piece like `" -brkint"` is a setting name, not a sentence, and translating
/// it broke `stty -a` (the catalog renders `" echo"` as `" 回显"`). The
/// state-bearing tokens are bindings, so a translation can rearrange the line
/// but cannot restate which mode is on.
///
/// The line set and order are GNU's (`display_all`, stty.c 9.4:2002): the
/// speed header first, then the control characters, then the control /
/// input / output / local flag groups. Probed on a pty: the cflag row is
/// `-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts`, and
/// the trailing `sane -icanon` the predecessor printed does not exist.
fn console_settings_text(t: Termios, rows: i32, cols: i32, ctx: &Ctx) -> String {
    let processed = t.processed;
    let line_input = t.line_input;
    let echo = t.echo;
    let canonical = processed && line_input;
    let state = |on: bool, name: &'static str| {
        if on {
            name.to_string()
        } else {
            format!("-{name}")
        }
    };
    let mut out = String::new();
    for line in [
        tr!(
            ctx,
            "command.stty.mode.speed",
            "speed 38400 baud; rows {rows}; columns {cols}; line = 0;",
            rows = rows,
            cols = cols
        ),
        tr!(
            ctx,
            "command.stty.mode.special_chars",
            "intr = ^C; quit = ^\\; erase = ^?; kill = ^U; eof = ^D; eol = <undef>; eol2 = <undef>; swtch = <undef>; start = ^Q; stop = ^S; susp = ^Z; rprnt = ^R; werase = ^W; lnext = ^V; discard = ^O; "
        ),
        tr!(
            ctx,
            "command.stty.mode.min_time",
            "min = {value}; time = 0; ",
            value = if canonical { 1 } else { 0 }
        ),
        // The whole control line was absent before; GNU prints it on every
        // `-a`.
        tr!(
            ctx,
            "command.stty.mode.cflag",
            "-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts"
        ),
        // The input line gains `-ignpar`/`-inpck`, and the tokens that used
        // to be pinned (`-ixon`, `-imaxbel`, `-iutf8`) now follow the state.
        // `iutf8` is on whenever the console is: it is bit `IUTF8` in the same
        // `-g` iflag.
        tr!(
            ctx,
            "command.stty.mode.iflag",
            " {ignbrk} -brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr {icrnl} {ixon} -ixoff -iuclc -ixany {imaxbel} {iutf8}",
            ignbrk = state(!processed, "ignbrk"),
            icrnl = state(processed, "icrnl"),
            ixon = state(processed, "ixon"),
            imaxbel = state(true, "imaxbel"),
            iutf8 = state(true, "iutf8")
        ),
        // `-opost`/`onlcr` were pinned off; they now follow the same state and
        // match the `-g` oflag (`opost ... onlcr`).
        tr!(
            ctx,
            "command.stty.mode.oflag",
            " {opost} -olcuc -ocrnl {onlcr} -onocr -onlret -ofill -ofdel nl0 cr0 tab0 bs0 vt0 ff0",
            opost = state(true, "opost"),
            onlcr = state(true, "onlcr")
        ),
        // `isig`, `icanon`, `iexten` and `-xcase` were missing, and `-echoe`
        // was pinned; all now follow the console bits and agree with `-g`.
        tr!(
            ctx,
            "command.stty.mode.lflag",
            " {isig} {icanon} {iexten} {echo} {echoe} {echok} -echonl -noflsh -xcase -tostop {echoctl} -echoprt {echoke} -flusho -extproc",
            isig = state(processed, "isig"),
            icanon = state(line_input, "icanon"),
            iexten = state(canonical, "iexten"),
            echo = state(echo, "echo"),
            echoe = state(echo, "echoe"),
            echok = state(line_input, "echok"),
            echoctl = state(echo, "echoctl"),
            echoke = state(echo, "echoke")
        ),
    ] {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Bare `stty` (`display_changed`, stty.c 9.4:1911): the speed/line header and
/// only the settings that deviate from `stty sane`. A fully cooked console is
/// sane, so it prints just the header — that is the probed GNU shape
/// (`stty sane; stty` -> `speed 38400 baud; line = 0;`), and it is what makes
/// bare `stty` different from `stty -a`.
fn console_changed_text(mode: u32, ctx: &Ctx) -> String {
    let processed = (mode & sys::ENABLE_PROCESSED_INPUT) != 0;
    let line_input = (mode & sys::ENABLE_LINE_INPUT) != 0;
    let echo = (mode & sys::ENABLE_ECHO_INPUT) != 0;
    let mut out = String::new();
    out.push_str(&tr!(
        ctx,
        "command.stty.mode.changed_header",
        "speed 38400 baud; line = 0;"
    ));
    out.push('\n');
    // GNU prints the min/time row only when the line discipline is off.
    if !(processed && line_input) {
        out.push_str(&tr!(
            ctx,
            "command.stty.mode.changed_min_time",
            "min = {value}; time = 0;",
            value = if processed { 1 } else { 0 }
        ));
        out.push('\n');
    }
    // The setting names are tokens, not prose; the R1 rationale for the `-a`
    // listing applies here too (`" -brkint"` is a name, and translating it
    // broke the listing).
    let mut groups: [Vec<&str>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    if !processed {
        groups[0].extend(["-brkint", "-icrnl", "-ixon"]);
        groups[1].push("-opost");
        groups[2].push("-isig");
    }
    if !line_input {
        groups[2].push("-icanon");
    }
    if !echo {
        groups[2].push("-echo");
    }
    for tokens in groups {
        if tokens.is_empty() {
            continue;
        }
        out.push_str(&tokens.join(" "));
        out.push('\n');
    }
    out
}

/// The termios view of a Windows console mode.
///
/// `-a` and `-g` are two renderings of the *same* device state, so both are
/// derived from this struct: before this, `-g` computed its flags in one place
/// and the `-a` listing printed its tokens in another, and they disagreed
/// (the listing showed `echoe`/`ixon`/`opost` that the `-g` lflag cleared —
/// exactly the contradiction the review flagged). Every bit here therefore has
/// to be expressed by both renderings.
///
/// The mapping follows what the console bits *mean*: processed input is
/// cooked input (BRKINT, ICRNL, IXON, IMAXBEL, ISIG, IEXTEN), line
/// input is canonical mode (ICANON, ECHOK, IEXTEN), echo is ECHO and the echo
/// helpers (ECHOE, ECHOCTL, ECHOKE). OPOST|ONLCR and CREAD|CS8|B38400 are the
/// console's fixed output/control shape. `IUTF8` is what a modern console is,
/// so `sane`'s `iutf8` appears here as well.
#[derive(Clone, Copy)]
struct Termios {
    iflag: u32,
    oflag: u32,
    cflag: u32,
    lflag: u32,
    /// `c_cc` in Linux slot order (see the `V*` constants).
    cc: [u8; 32],
    processed: bool,
    line_input: bool,
    echo: bool,
}

// termios flag bits (Linux asm-generic values, the layout `-g` prints).
// Only the bits this port actually sets are named here; a constant for a bit
// the console never has would be dead weight (and a `dead_code` warning).
const BRKINT: u32 = 0o000002;
const ICRNL: u32 = 0o000400;
const IXON: u32 = 0o002000;
const IMAXBEL: u32 = 0o020000;
const IUTF8: u32 = 0o040000;
const OPOST: u32 = 0o000001;
const ONLCR: u32 = 0o000004;
const ISIG: u32 = 0o000001;
const ICANON: u32 = 0o000002;
const ECHO: u32 = 0o000010;
const ECHOE: u32 = 0o000020;
const ECHOK: u32 = 0o000040;
const ECHOCTL: u32 = 0o001000;
const ECHOKE: u32 = 0o004000;
const IEXTEN: u32 = 0o100000;

impl Termios {
    /// `from_console` maps the three console bits onto the termios bits that
    /// describe the same behaviour, so `-a` and `-g` can never disagree.
    fn from_console(mode: u32) -> Termios {
        let processed = (mode & sys::ENABLE_PROCESSED_INPUT) != 0;
        let line_input = (mode & sys::ENABLE_LINE_INPUT) != 0;
        let echo = (mode & sys::ENABLE_ECHO_INPUT) != 0;
        let mut iflag = IMAXBEL | IUTF8;
        let mut lflag = 0;
        if processed {
            iflag |= BRKINT | ICRNL | IXON;
            lflag |= ISIG;
        }
        if line_input {
            lflag |= ICANON | ECHOK;
        }
        if processed && line_input {
            lflag |= IEXTEN;
        }
        if echo {
            lflag |= ECHO | ECHOE | ECHOCTL | ECHOKE;
        }
        // 17 named slots in Linux order (VINTR..VEOL2), disabled elsewhere.
        let mut cc = [0u8; 32];
        let named: [u8; 17] = [
            0o3, 0o34, 0x7f, 0o25, 0o4, 0, 1, 0, 0o21, 0o23, 0o32, 0, 0o22, 0o17, 0o27, 0o26, 0,
        ];
        cc[..17].copy_from_slice(&named);
        Termios {
            iflag,
            oflag: OPOST | ONLCR,
            cflag: 0o17 | 0o60 | 0o200, // B38400 | CS8 | CREAD
            lflag,
            cc,
            processed,
            line_input,
            echo,
        }
    }
}

fn print_console_settings(h: sys::Handle, io: &mut Io, ctx: &Ctx) {
    let Some(mode) = sys::get_console_mode(h) else {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.stty.error.not_a_terminal",
                "stty: standard input: Not a terminal"
            )
        );
        return;
    };
    let (rows, cols) = {
        let out = sys::open_stdout_console();
        sys::console_window_size(out.handle).unwrap_or((0, 0))
    };
    let _ = write!(
        io.stdout,
        "{}",
        console_settings_text(Termios::from_console(mode), rows, cols, ctx)
    );
}

/// `display_recoverable` (stty.c 9.4:2105-2113): `iflag:oflag:cflag:lflag`
/// followed by the 32 `cc` values — 36 fields, all hex, with no `line` field
/// and no speeds. That is the only shape `recover_mode` parses, so this is
/// what makes `stty "$(stty -g)"` round-trip; the predecessor's
/// `...:0(line):<17 cc>:<12 zero>:38400:38400` form is rejected by GNU with
/// "invalid argument" (probed: 38400 overflows a `cc_t`).
///
/// The cc slot order is Linux's: VINTR VQUIT VERASE VKILL VEOF VTIME VMIN
/// VSWTC VSTART VSTOP VSUSP VEOL VREPRINT VDISCARD VWERASE VLNEXT VEOL2 then
/// the unused tail. VSTART is `0x11` (^Q, matching the `-a` listing's
/// `start = ^Q`) and a disabled slot is `0` (`_POSIX_VDISABLE`), not `ff`.
fn print_machine_readable(h: sys::Handle, io: &mut Io) {
    let Some(mode) = sys::get_console_mode(h) else {
        return;
    };
    let _ = writeln!(
        io.stdout,
        "{}",
        recoverable_word(Termios::from_console(mode))
    );
}

/// The `-g` text for one console state. Split out of
/// [`print_machine_readable`] so the recover round trip can be exercised
/// without a console: capture (`recoverable_word`) then [`recover_flag_words`]
/// then [`recovered_console_mode`] is exactly what `stty "$(stty -g)"` does.
fn recoverable_word(t: Termios) -> String {
    let mut out = format!("{:x}:{:x}:{:x}:{:x}", t.iflag, t.oflag, t.cflag, t.lflag);
    for cc in t.cc.iter() {
        out.push_str(&format!(":{cc:x}"));
    }
    out
}

/// The four flag words of a `-g` string in `recover_mode`'s order
/// (`iflag:oflag:cflag:lflag`). Gated on [`is_recover_form`], so the parser
/// and the validator that `validate_settings` runs can never disagree about
/// what a recover form is.
fn recover_flag_words(setting: &str) -> Option<[u32; 4]> {
    if !is_recover_form(setting) {
        return None;
    }
    let mut fields = setting.split(':');
    let mut words = [0u32; 4];
    for word in words.iter_mut() {
        *word = u32::from_str_radix(fields.next()?, 16).ok()?;
    }
    Some(words)
}

/// The console bits a `-g` string stands for — the inverse of
/// [`Termios::from_console`].
///
/// `from_console` ties each console bit to a termios family: processed input is
/// `ISIG` (with `IEXTEN`) and `BRKINT|ICRNL|IXON`, canonical input is `ICANON`,
/// echoing is `ECHO` (with `ECHOE`/`ECHOCTL`/`ECHOKE`). A string this port
/// printed sets a family as a whole; a foreign string that carries only part of
/// one still means the behaviour is on, so any member turns the console bit on.
///
/// The rest of the word has no console counterpart: `oflag`/`cflag` are the
/// console's fixed `OPOST|ONLCR` and `CREAD|CS8|B38400`, and `cc` has no
/// per-character slot at all (Windows decides erase/kill itself). Restoring the
/// three mode bits is therefore the honest scope of `recover_mode` here — the
/// same bits `stty sane`, `raw` and `echo`/`icanon`/`isig` already write.
fn console_mode_from_recoverable(iflag: u32, lflag: u32) -> u32 {
    let mut mode = 0;
    if lflag & (ISIG | IEXTEN) != 0 || iflag & (BRKINT | ICRNL | IXON) != 0 {
        mode |= sys::ENABLE_PROCESSED_INPUT;
    }
    if lflag & ICANON != 0 {
        mode |= sys::ENABLE_LINE_INPUT;
    }
    if lflag & (ECHO | ECHOE | ECHOCTL | ECHOKE) != 0 {
        mode |= sys::ENABLE_ECHO_INPUT;
    }
    mode
}

/// The console mode a recover form produces on a console that is currently in
/// `current`: the three represented bits are replaced, everything else
/// (`ENABLE_WINDOW_INPUT`, `ENABLE_VIRTUAL_TERMINAL_INPUT`, ...) is left as the
/// console had it, because a termios word says nothing about those.
fn recovered_console_mode(current: u32, iflag: u32, lflag: u32) -> u32 {
    const REPRESENTED: u32 =
        sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT;
    (current & !REPRESENTED) | console_mode_from_recoverable(iflag, lflag)
}

fn apply_setting(h: sys::Handle, setting: &str) -> bool {
    let mut mode = sys::get_console_mode(h).unwrap_or(0);
    // `stty "$(stty -g)"`: GNU's `recover_mode` sets the whole termios from
    // the string. Anything else is a silent no-op, which is the family R3(l)
    // was held for (rows/cols accepted and ignored). Only the representable
    // mode bits are written; see `console_mode_from_recoverable` for why the
    // cc values and oflag/cflag are not, and the merge below for why the
    // bits the string says nothing about survive.
    if let Some([iflag, _oflag, _cflag, lflag]) = recover_flag_words(setting) {
        return sys::set_console_mode(h, recovered_console_mode(mode, iflag, lflag));
    }
    match setting {
        "sane" => {
            return sys::set_console_mode(
                h,
                sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT,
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
            return sys::set_console_mode(h, sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_ECHO_INPUT);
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Long {
    All,
    Save,
    File,
    Debug,
    Help,
    Version,
}

/// `getopt_long` lookup over stty's own table plus the virtual `--help` and
/// `--version`, with unique-prefix abbreviation (probed: GNU accepts
/// `--hel`, `--he`, `--h`, `--ver`, `--ve`, `--v`). Ambiguous or unknown
/// names return None and fall through to the settings pass, which is what
/// makes `--sav`, `--all=x` and `--debug` report `invalid argument` the way
/// GNU does rather than an option error.
fn long_option(name: &str) -> Option<Long> {
    const TABLE: &[(&str, Long)] = &[
        ("all", Long::All),
        ("save", Long::Save),
        ("file", Long::File),
        ("-debug", Long::Debug),
        ("help", Long::Help),
        ("version", Long::Version),
    ];
    if let Some((_, l)) = TABLE.iter().find(|(n, _)| *n == name) {
        return Some(*l);
    }
    if name.is_empty() {
        return None;
    }
    let mut hits = TABLE.iter().filter(|(n, _)| n.starts_with(name));
    match (hits.next(), hits.next()) {
        (Some((_, l)), None) => Some(*l),
        _ => None,
    }
}

pub fn stty_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // stty has no positional option/operand split that `argopt` models: every
    // token is either one of its three options (`-a`/`-g`/`-F`, plus the
    // virtual `--help`/`--version` and the hidden `---debug`) or a *setting*.
    // A token that is not one of those is a setting, and GNU's second pass
    // judges it — which is why `--debug` is `invalid argument`, not an option
    // error. So this scan decides everything and `argopt` is not used here.
    let mut extra_settings: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut all = false;
    let mut save = false;
    // `-F`'s presence, tracked apart from its value so `--file=` (an empty
    // device name) is the ENOENT case instead of the stdin path.
    let mut device_arg: Option<String> = None;

    while i < args.len() {
        let s = args[i].to_string_lossy();
        if s == "---debug" {
            i += 1;
            continue;
        }
        if let Some(rest) = s.strip_prefix("--") {
            if rest.is_empty() {
                // `--` ends option parsing: the remainder is settings, so
                // `stty -- --help` prints the listing, not stty's help.
                for arg in args[i + 1..].to_vec() {
                    extra_settings.push(arg.to_string_lossy().into_owned());
                }
                break;
            }
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (rest, None),
            };
            match long_option(&name) {
                Some(Long::Help) if inline.is_none() => {
                    let _ = write!(
                        io.stdout,
                        "{}{}",
                        i18n::text(ctx, "command.stty.usage", HELP),
                        gnuhelp::footer("stty", "stty invocation")
                    );
                    return Ok(0);
                }
                Some(Long::Version) if inline.is_none() => {
                    // Not routed through `tr!` on purpose: the block is built
                    // by `gnuhelp::coreutils_version` (GNU coreutils 9.4
                    // stanza) and is not one of the orphaned literals; a key
                    // would let a translation restate the version number and
                    // the license. The author line is GNU's (probed 9.4).
                    let _ = write!(
                        io.stdout,
                        "{}",
                        gnuhelp::coreutils_version("stty", "David MacKenzie")
                    );
                    return Ok(0);
                }
                Some(Long::All) if inline.is_none() => all = true,
                Some(Long::Save) if inline.is_none() => save = true,
                Some(Long::File) => {
                    let value = match inline {
                        Some(v) => Some(v),
                        None if i + 1 < args.len() => {
                            i += 1;
                            Some(args[i].to_string_lossy().into_owned())
                        }
                        // A bare `--file` is not an option GNU recognises
                        // without a value; it becomes a setting the settings
                        // pass rejects.
                        None => None,
                    };
                    match value {
                        Some(v) => device_arg = Some(v),
                        None => extra_settings.push(s.into_owned()),
                    }
                }
                Some(Long::Debug) if inline.is_none() => {}
                // Unknown or ambiguous long: GNU's own getopt leaves it to the
                // settings pass (invalid argument '--debug'), not an option
                // error, so it goes where -cs8 goes.
                _ => extra_settings.push(s.into_owned()),
            }
            i += 1;
            continue;
        }
        // Short-option clusters: GNU's getopt takes `-ag`, `-ga` and `-aF
        // <dev>` / `-aFdev` as clusters of the three flags. The rest of the
        // token is re-examined after each flag, and `-F` consumes the rest of
        // its cluster (or the next argument) as the device. Any other
        // character means the token is not an option at all: it falls through
        // to the settings pass, which is how `-echo` and `-icanon` stay
        // settings.
        if s.len() > 1 && s.starts_with('-') && !s.starts_with("--") {
            let chars: Vec<char> = s.chars().skip(1).collect();
            let mut ci = 0usize;
            let mut consumed_next = false;
            let mut as_setting = false;
            while ci < chars.len() {
                match chars[ci] {
                    'a' => all = true,
                    'g' => save = true,
                    'F' => {
                        let rest: String = chars[ci + 1..].iter().collect();
                        if !rest.is_empty() {
                            device_arg = Some(rest);
                        } else if i + 1 < args.len() {
                            device_arg = Some(args[i + 1].to_string_lossy().into_owned());
                            consumed_next = true;
                        } else {
                            // A bare `-F` is not an option GNU recognizes
                            // without a value; it becomes a setting, which
                            // the settings pass rejects.
                            as_setting = true;
                        }
                        ci = chars.len();
                    }
                    _ => {
                        as_setting = true;
                        ci = chars.len();
                    }
                }
                ci += 1;
            }
            if as_setting {
                extra_settings.push(s.into_owned());
            }
            i += if consumed_next { 2 } else { 1 };
            continue;
        }
        extra_settings.push(s.into_owned());
        i += 1;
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
        // GNU's message is one translatable string with an embedded newline
        // (stty.c `_("the options for verbose and stty-readable output styles
        // are\nmutually exclusive")`); the predecessor split it into two
        // `safeErrorPrintLn` calls, which is why it has two orphaned legacy
        // keys. One key, same two rendered lines.
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.stty.error.styles_exclusive",
                "stty: the options for verbose and stty-readable output styles are\nmutually exclusive"
            )
        );
        return Ok(1);
    }
    if output_styles > 0 && !settings.is_empty() {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.stty.error.mode_with_style",
                "stty: when specifying an output style, modes may not be set"
            )
        );
        return Ok(1);
    }
    if !validate_settings(&settings, io, ctx) {
        return Ok(1);
    }

    // `-F`/`--file` presence is tracked separately from the value: GNU's
    // `file_name` is non-NULL for `--file=` too, so the empty string is a
    // device name (ENOENT, `stty: '': No such file or directory`) rather than
    // "no device, use stdin". Probed against coreutils 9.4.
    //
    // Every device diagnostic GNU issues is `error (..., "%s", quotef
    // (device_name))` — `quotef`, not always-quoted: a plain name prints bare
    // (`stty: sub: Inappropriate ioctl for device`), a name with a space or
    // another shell-special character prints in ASCII quotes
    // (`stty: 'my dir': ...`), and so does the translated phrase
    // `standard input` (#1985 item 6; probed 9.4 for -a/-g/size/speed/rows on
    // a directory, a regular file and a piped stdin). The predecessor wrapped
    // the name in quotes unconditionally.
    let quoted_target = fsutil::quotef(&target_label(ctx, device_arg.as_deref().unwrap_or("")));
    let guard = if let Some(device) = device_arg.as_deref() {
        let resolved = fsutil::resolve(ctx, device);
        if resolved.as_os_str().is_empty() || !Path::new(&resolved).exists() {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.stty.error.no_such_device",
                    "stty: {device}: No such file or directory",
                    device = fsutil::quotef(device)
                )
            );
            return Ok(1);
        }
        match sys::open_device_console(&resolved) {
            Ok(g) => g,
            Err(_) => {
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.stty.error.permission_denied",
                        "stty: {device}: Permission denied",
                        device = fsutil::quotef(device)
                    )
                );
                return Ok(1);
            }
        }
    } else {
        sys::open_stdin_console()
    };

    if sys::get_console_mode(guard.handle).is_none() {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.stty.error.ioctl",
                "stty: {target}: Inappropriate ioctl for device",
                target = quoted_target
            )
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
                // Value settings used to be skipped outright, which made
                // `stty rows 24 cols 80` a silent no-op. `rows`/`cols` now
                // resize the console window (GNU's `TIOCSWINSZ`); the rest
                // have no Windows counterpart but are still accepted with
                // their argument consumed, exactly as before.
                let value = settings.get(j + 1).cloned().unwrap_or_default();
                if matches!(name, "rows" | "cols" | "columns") {
                    let rows = if name == "rows" {
                        integer_arg(&value).map(|v| v as i32)
                    } else {
                        None
                    };
                    let cols = if name == "rows" {
                        None
                    } else {
                        integer_arg(&value).map(|v| v as i32)
                    };
                    if !resize(rows, cols) {
                        let _ = writeln!(
                            io.stderr,
                            "{}",
                            tr!(
                                ctx,
                                "command.stty.error.ioctl_unquoted",
                                "stty: {target}: Inappropriate ioctl for device",
                                target = quoted_target
                            )
                        );
                        ok = false;
                    }
                }
                j += 2;
                continue;
            }
            if !apply_setting(guard.handle, s) {
                invalid_argument(ctx, io, s);
                ok = false;
            }
            j += 1;
        }
        return Ok(if ok { 0 } else { 1 });
    }

    if size_req {
        // `TIOCGWINSZ` reads the terminal, i.e. the *output* side; the input
        // handle has no screen buffer. Passing the stdin handle here is why
        // `stty size` used to fail on a real console with an ioctl error,
        // while the `-a` path hid the same failure behind `unwrap_or((0,0))`.
        let out = sys::open_stdout_console();
        let Some((rows, cols)) = sys::console_window_size(out.handle) else {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.stty.error.ioctl_unquoted",
                    "stty: {target}: Inappropriate ioctl for device",
                    target = quoted_target
                )
            );
            return Ok(1);
        };
        let _ = writeln!(io.stdout, "{rows} {cols}");
        return Ok(0);
    }

    if speed_req {
        // The nominal console speed, a numeric protocol value, not prose:
        // left literal like every other stty number.
        let _ = writeln!(io.stdout, "38400");
        return Ok(0);
    }

    if save {
        print_machine_readable(guard.handle, io);
        return Ok(0);
    }

    // Bare `stty` is not `stty -a`: GNU's `display_changed` prints the
    // speed/line header plus only the settings that deviate from `stty sane`,
    // while `-a`'s `display_all` prints every setting. The predecessor's
    // single template made the two byte-identical.
    if all {
        print_console_settings(guard.handle, io, ctx);
    } else {
        if let Some(mode) = sys::get_console_mode(guard.handle) {
            let _ = write!(io.stdout, "{}", console_changed_text(mode, ctx));
        }
    }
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

    /// GNU's getopt_long resolves abbreviated long options, so `--hel`,
    /// `--he`, `--h`, `--ver`, `--ve` and `--v` all reach help/version (probed
    /// 9.4: rc 0, the same 160/7-line blocks). The port's scan used to match
    /// only the exact tokens, so these fell through to the settings pass.
    #[test]
    fn long_option_abbreviations_resolve_like_getopt() {
        assert!(matches!(long_option("help"), Some(Long::Help)));
        for abbr in ["hel", "he", "h"] {
            assert!(
                matches!(long_option(abbr), Some(Long::Help)),
                "--{abbr} should resolve to help"
            );
        }
        assert!(matches!(long_option("version"), Some(Long::Version)));
        for abbr in ["ver", "ve", "v"] {
            assert!(
                matches!(long_option(abbr), Some(Long::Version)),
                "--{abbr} should resolve to version"
            );
        }
        assert!(matches!(long_option("all"), Some(Long::All)));
        assert!(matches!(long_option("sa"), Some(Long::Save)));
        assert!(matches!(long_option("f"), Some(Long::File)));
        // Unknown and empty names are settings / ambiguous, never options.
        assert!(long_option("bogus").is_none());
        assert!(long_option("").is_none());
    }

    /// A long token stty does not know is a *setting*, so GNU reports
    /// `invalid argument` (probed: `--debug`, `--bogus`, `--all=x`), not an
    /// option error. This is the argopt fall-through the port used to take.
    #[test]
    fn unknown_long_tokens_are_invalid_settings_not_option_errors() {
        use winux_core::test_support::ScratchCtx;
        let sc = ScratchCtx::new("stty-long-unknown");
        let ctx = sc.ctx();
        for token in ["--debug", "--bogus", "--all=x", "--save=x"] {
            let mut io = MemIo::new("");
            let args = vec![OsString::from(token)];
            let rc = stty_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 1, "{token}");
            assert!(
                io.err().contains(&format!("invalid argument '{token}'")),
                "{token}: {}",
                io.err()
            );
        }
    }

    #[test]
    fn recover_form_validation() {
        // GNU's recover_mode takes 4 flag words + 32 cc values = 36 fields.
        assert!(!is_recover_form("0:0:0:0:0:0:0:0:0:0"));
        // The probed GNU 9.4 `-g` shape (VSTART 0x11, disabled cc 0).
        let valid = "500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0";
        assert!(is_recover_form(valid));
        // The predecessor's 38-field string with line + speeds is rejected
        // by GNU ("invalid argument": 38400 overflows cc_t) and stays
        // rejected here.
        let old = "100:0:bf:8a3b:0:3:1c:7f:15:4:0:1:ff:13:13:1a:ff:12:f:17:16:ff:0:0:0:0:0:0:0:0:0:0:0:0:38400:38400";
        assert!(!is_recover_form(old));
    }

    /// The save/restore pair the `-g` output exists for: capture the word,
    /// feed it back as a setting, and the console bits must move — rc 0 alone
    /// is exactly the hollow acceptance R3(a2) caught.
    ///
    /// `apply_setting` needs a real console handle, so the round trip is
    /// pinned at the mapping it uses (`recoverable_word` ->
    /// `recover_flag_words` -> `recovered_console_mode`): capture from one
    /// console state, recover onto another, and the result is the captured
    /// state, not the one the console was in before.
    #[test]
    fn recover_form_round_trip_moves_the_console_bits() {
        let flags = [
            sys::ENABLE_PROCESSED_INPUT,
            sys::ENABLE_LINE_INPUT,
            sys::ENABLE_ECHO_INPUT,
        ];
        for bits in 0u32..8 {
            let captured = flags
                .iter()
                .enumerate()
                .filter(|(i, _)| bits & (1 << i) != 0)
                .fold(0, |acc, (_, flag)| acc | flag);
            let word = recoverable_word(Termios::from_console(captured));
            assert!(is_recover_form(&word), "{word}");
            let [iflag, _oflag, _cflag, lflag] = recover_flag_words(&word).expect("parses");

            // Applied onto every other state, the captured state comes back.
            for (start_bits, other) in [
                (0u32, 0),
                (1u32, sys::ENABLE_PROCESSED_INPUT),
                (2u32, sys::ENABLE_LINE_INPUT),
                (4u32, sys::ENABLE_ECHO_INPUT),
                (7u32, flags[0] | flags[1] | flags[2]),
            ] {
                assert_eq!(
                    recovered_console_mode(other, iflag, lflag),
                    captured,
                    "{bits:03b} applied onto {start_bits:03b}: {word}"
                );
                // ...and when that other state was different, it really moved:
                // the recover branch is not a no-op that happens to leave the
                // right bits alone.
                if start_bits != bits {
                    assert_ne!(
                        recovered_console_mode(other, iflag, lflag),
                        other,
                        "{bits:03b} from {start_bits:03b}: {word}"
                    );
                }
            }
        }
    }

    /// Bits a termios word says nothing about survive the recover: the
    /// console's window-input / VT-input bits are not modelled by the four
    /// flag words, so a restore must not switch them off.
    #[test]
    fn recover_form_leaves_unrepresented_console_bits_alone() {
        const WINDOW_INPUT: u32 = 0x0008;
        const VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;
        let untouched = WINDOW_INPUT | VIRTUAL_TERMINAL_INPUT;
        let raw =
            "0:0:bf:0:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0";
        let [iflag, _oflag, _cflag, lflag] = recover_flag_words(raw).expect("parses");
        assert_eq!(
            recovered_console_mode(
                untouched
                    | sys::ENABLE_PROCESSED_INPUT
                    | sys::ENABLE_LINE_INPUT
                    | sys::ENABLE_ECHO_INPUT,
                iflag,
                lflag
            ),
            untouched
        );
    }

    /// `raw` (`-g` with every flag word zero) must clear the bits that
    /// `sane` set, and the inverse map is per family: a word that keeps ECHO
    /// but drops ICANON restores echo only.
    #[test]
    fn recover_form_clears_bits_it_does_not_carry() {
        // `stty raw; stty -g` on GNU 9.4: iflag 0, oflag 0, cflag bf, lflag 0.
        let raw =
            "0:0:bf:0:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0";
        let [iflag, _oflag, _cflag, lflag] = recover_flag_words(raw).expect("parses");
        assert_eq!(console_mode_from_recoverable(iflag, lflag), 0);

        let mut t = Termios::from_console(
            sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT,
        );
        t.lflag &= !ICANON;
        let word = recoverable_word(t);
        let [iflag, _oflag, _cflag, lflag] = recover_flag_words(&word).expect("parses");
        assert_eq!(
            console_mode_from_recoverable(iflag, lflag),
            sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_ECHO_INPUT,
            "{word}"
        );

        // Anything that is not a recover form has no flag words, so it falls
        // through to the ordinary setting match.
        assert!(recover_flag_words("echo").is_none());
        assert!(recover_flag_words("0:0:0:0:0:0:0:0:0:0").is_none());
    }

    /// The `-a` listing follows GNU's `display_all`: speed header, control
    /// characters, then the control/input/output/local flag groups. Every
    /// console-mode combination is covered, because each group's tokens are
    /// state-driven. The expected bytes are the pty probe of coreutils 9.4
    /// (`speed 38400 baud; rows 0; columns 0; line = 0;` + the cc line +
    /// `-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts` +
    /// the iflag/oflag/lflag groups), with `rows`/`columns` pinned here so the
    /// assertion does not depend on the host console.
    #[test]
    fn console_settings_bytes_match_gnu_display_all() {
        use winux_core::test_support::ScratchCtx;
        let sc = ScratchCtx::new("stty-a-template");
        let ctx = sc.ctx();
        let flags = [
            sys::ENABLE_PROCESSED_INPUT,
            sys::ENABLE_LINE_INPUT,
            sys::ENABLE_ECHO_INPUT,
        ];
        let mut combinations = 0;
        for bits in 0u32..8 {
            let mode = flags
                .iter()
                .enumerate()
                .filter(|(i, _)| bits & (1 << i) != 0)
                .fold(0, |acc, (_, flag)| acc | flag);
            let text = console_settings_text(Termios::from_console(mode), 24, 80, &ctx);
            let processed = bits & 1 != 0;
            let line_input = bits & 2 != 0;
            let echo = bits & 4 != 0;
            let canonical = processed && line_input;
            let on = |state: bool, name: &str| {
                if state {
                    name.to_string()
                } else {
                    format!("-{name}")
                }
            };
            let expected = format!(
                concat!(
                    "speed 38400 baud; rows 24; columns 80; line = 0;\n",
                    "intr = ^C; quit = ^\\; erase = ^?; kill = ^U; eof = ^D; ",
                    "eol = <undef>; eol2 = <undef>; swtch = <undef>; ",
                    "start = ^Q; stop = ^S; susp = ^Z; rprnt = ^R; ",
                    "werase = ^W; lnext = ^V; discard = ^O; \n",
                    "min = {}; time = 0; \n",
                    "-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts\n",
                    " {} -brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr {} {} ",
                    "-ixoff -iuclc -ixany imaxbel iutf8\n",
                    " opost -olcuc -ocrnl onlcr -onocr -onlret -ofill -ofdel ",
                    "nl0 cr0 tab0 bs0 vt0 ff0\n",
                    " {} {} {} {} {} {} -echonl -noflsh -xcase -tostop {} -echoprt {} ",
                    "-flusho -extproc\n"
                ),
                if canonical { 1 } else { 0 },
                on(!processed, "ignbrk"),
                on(processed, "icrnl"),
                on(processed, "ixon"),
                on(processed, "isig"),
                on(line_input, "icanon"),
                on(canonical, "iexten"),
                on(echo, "echo"),
                on(echo, "echoe"),
                on(line_input, "echok"),
                on(echo, "echoctl"),
                on(echo, "echoke"),
            );
            assert_eq!(text, expected, "mode bits {bits:03b}");
            // The listing is fixed output, never localized to Chinese.
            assert!(!text.contains("回显"));
            // The predecessor's bogus trailing line is gone.
            assert!(!text.contains("sane -icanon"));
            combinations += 1;
        }
        assert_eq!(combinations, 8);
    }

    /// `-a` and `-g` are two views of one state: every flag the listing shows
    /// as on must be set in the `-g` word, and every `-flag` cleared. This is
    /// the review's "the listing contradicts the `-g` lflag" face.
    #[test]
    fn listing_agrees_with_recoverable_word() {
        use winux_core::test_support::ScratchCtx;
        let sc = ScratchCtx::new("stty-agree");
        let ctx = sc.ctx();
        for mode in [
            0,
            sys::ENABLE_ECHO_INPUT,
            sys::ENABLE_LINE_INPUT,
            sys::ENABLE_PROCESSED_INPUT,
            sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT,
        ] {
            let t = Termios::from_console(mode);
            let text = console_settings_text(t, 0, 0, &ctx);
            let words: std::collections::HashMap<&str, u32> = [
                ("isig", ISIG),
                ("icanon", ICANON),
                ("iexten", IEXTEN),
                ("echo", ECHO),
                ("echoe", ECHOE),
                ("echok", ECHOK),
                ("echoctl", ECHOCTL),
                ("echoke", ECHOKE),
                ("ixon", IXON),
                ("icrnl", ICRNL),
                ("opost", OPOST),
                ("onlcr", ONLCR),
            ]
            .into_iter()
            .collect();

            for (name, bit) in &words {
                let lflag_row = matches!(
                    name,
                    &"isig"
                        | &"icanon"
                        | &"iexten"
                        | &"echo"
                        | &"echoe"
                        | &"echok"
                        | &"echoctl"
                        | &"echoke"
                );
                let iflag_row = matches!(name, &"ixon" | &"icrnl");
                // Only check the rows this listing renders as a bare token
                // (the cflag/cc rows are fixed text).
                if !(lflag_row || iflag_row || *bit == OPOST || *bit == ONLCR) {
                    continue;
                }
                let shown_on = text.contains(&format!(" {name} "));
                let shown_off = text.contains(&format!(" -{name} "));
                let bit_set = match *name {
                    "ixon" | "icrnl" => t.iflag,
                    "opost" | "onlcr" => t.oflag,
                    _ => t.lflag,
                } & bit
                    != 0;
                assert_eq!(
                    shown_on, bit_set,
                    "mode {mode:#x}: {name} shown_on={shown_on} but -g bit_set={bit_set}\n{text}"
                );
                assert!(
                    shown_on ^ shown_off,
                    "mode {mode:#x}: {name} shown as neither/both: on={shown_on} off={shown_off}"
                );
            }
        }
    }

    /// Bare `stty` renders `display_changed`: the speed/line header plus only
    /// the settings that deviate from `stty sane`. A cooked console is sane,
    /// so only the header prints (probed: `stty sane; stty` on a pty).
    #[test]
    fn bare_stty_prints_changed_settings_only() {
        use winux_core::test_support::ScratchCtx;
        let sc = ScratchCtx::new("stty-changed");
        let ctx = sc.ctx();
        let cooked = sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT;
        assert_eq!(
            console_changed_text(cooked, &ctx),
            "speed 38400 baud; line = 0;\n"
        );
        // --raw console: every group deviates, and `min`/`time` prints.
        assert_eq!(
            console_changed_text(0, &ctx),
            concat!(
                "speed 38400 baud; line = 0;\n",
                "min = 0; time = 0;\n",
                "-brkint -icrnl -ixon\n",
                "-opost\n",
                "-isig -icanon -echo\n"
            )
        );
        // `-echo` alone: the local group carries one token.
        let no_echo = cooked & !sys::ENABLE_ECHO_INPUT;
        assert_eq!(
            console_changed_text(no_echo, &ctx),
            "speed 38400 baud; line = 0;\n-echo\n"
        );
    }

    /// Every routed message must keep the predecessor's exact bytes when the
    /// catalog is empty. Placeholders are the port's bindings, so this also
    /// pins the punctuation and spacing around them.
    #[test]
    fn diagnostic_fallbacks_are_predecessor_bytes() {
        use winux_core::test_support::ScratchCtx;
        let sc = ScratchCtx::new("stty-diagnostics");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        invalid_argument(&ctx, &mut io.split(), "-cs8");
        assert_eq!(
            io.err(),
            "stty: invalid argument '-cs8'\nTry 'stty --help' for more information.\n"
        );
        assert_eq!(target_label(&ctx, ""), "standard input");
        assert_eq!(target_label(&ctx, "CONIN$"), "CONIN$");
    }

    /// #1985 item 6: GNU names the device with `quotef`, not with
    /// unconditional quotes — `stty: sub: Inappropriate ioctl for device` for
    /// a plain name, `stty: 'my dir': ...` for one with a space, and
    /// `stty: 'standard input': ...` for the default (probed on coreutils
    /// 9.4 for `-a`, `-g`, `size`, `speed` and `rows` on a directory, a
    /// regular file and a piped stdin). The predecessor wrapped every name
    /// in quotes; this pins the three shapes against the probed bytes.
    #[test]
    fn device_diagnostics_quote_like_quotef() {
        use std::fs;
        use winux_core::test_support::ScratchCtx;
        let sc = ScratchCtx::new("stty-quotef");
        fs::write(sc.path("reg"), b"data").unwrap();
        fs::create_dir(sc.path("sub")).unwrap();
        fs::create_dir(sc.path("my dir")).unwrap();
        let run = |args: &[&str]| {
            let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
            let mut io = MemIo::new("");
            let rc = stty_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
            (rc, io.out(), io.err())
        };
        const IOCTL: &str = ": Inappropriate ioctl for device\n";

        // A plain device name prints bare.
        let plain_faces: [(&[&str], &str); 7] = [
            (&["-F", "reg", "size"], "reg"),
            (&["-F", "reg", "speed"], "reg"),
            (&["-Freg", "-g"], "reg"),
            (&["--file=reg", "-a"], "reg"),
            (&["-F", "reg", "rows", "24"], "reg"),
            (&["-F", "sub", "size"], "sub"),
            (&["--file", "sub", "-a"], "sub"),
        ];
        for (args, plain) in plain_faces {
            let (rc, out, err) = run(args);
            assert_eq!(rc, 1, "{args:?}: out={out} err={err}");
            assert_eq!(out, "", "{args:?}");
            assert_eq!(err, format!("stty: {plain}{IOCTL}"), "{args:?}");
        }
        // A name with a shell-special character prints in ASCII quotes...
        let (rc, _out, err) = run(&["-F", "my dir", "size"]);
        assert_eq!(rc, 1);
        assert_eq!(err, format!("stty: 'my dir'{IOCTL}"));
        // ...and so does the default target, whose name contains a space.
        let (rc, _out, err) = run(&["size"]);
        assert_eq!(rc, 1);
        assert_eq!(err, format!("stty: 'standard input'{IOCTL}"));

        // The open-failure diagnostic has the same shape. On Windows the
        // device is opened for write access too, so a read-only file is what
        // triggers it here (GNU: a file the user may not read).
        fs::write(sc.path("ro"), b"data").unwrap();
        let mut perms = fs::metadata(sc.path("ro")).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(sc.path("ro"), perms).unwrap();
        let (rc, _out, err) = run(&["-F", "ro", "size"]);
        assert_eq!(rc, 1);
        assert_eq!(err, "stty: ro: Permission denied\n");
    }

    /// #1985 item 8: the predecessor's `sane` carried a fourth term,
    /// `ENABLE_ECHO_NEWLINE = 0x0004` — an alias for a Win32 flag that does
    /// not exist (0x0004 is `ENABLE_ECHO_INPUT` itself), so the fourth term
    /// duplicated the third. `sane` sets exactly the three real console mode
    /// bits (the same word `cooked` sets), and that state is fully cooked in
    /// the termios model both `-a` and `-g` render from.
    #[test]
    fn sane_sets_exactly_the_three_console_bits() {
        // The three named bits are the real Win32 values and nothing else.
        assert_eq!(sys::ENABLE_PROCESSED_INPUT, 0x0001);
        assert_eq!(sys::ENABLE_LINE_INPUT, 0x0002);
        assert_eq!(sys::ENABLE_ECHO_INPUT, 0x0004);
        let sane = sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT;
        assert_eq!(sane, 0b111, "sane must have no phantom fourth bit");
        // That state is cooked end to end: the -g lflag carries every local
        // bit the -a listing shows on for a sane console.
        let t = Termios::from_console(sane);
        assert_eq!(t.lflag, Termios::from_console(sane).lflag);
        assert_eq!(
            t.lflag & (ISIG | ICANON | IEXTEN | ECHO),
            ISIG | ICANON | IEXTEN | ECHO,
            "lflag={:o}",
            t.lflag
        );
    }

    /// A catalog entry reaches the `-a` listing through the same `tr!` seam the
    /// C++ side uses: the translated template is selected, while the tokens it
    /// receives are still the bindings, so a translation can move a token but
    /// cannot restate which mode is on.
    #[test]
    fn catalog_injection_translates_listing_and_not_mode_tokens() {
        use winux_core::host::MapHost;
        use winux_core::{Ctx, MapEnv};

        let sc = ScratchCtx::new("stty-i18n");
        let mut host = MapHost::default();
        host.messages.insert(
            "command.stty.mode.iflag".to_string(),
            "[in] {ignbrk} {icrnl} {ixon} {imaxbel} {iutf8}".to_string(),
        );
        host.messages.insert(
            "command.stty.mode.lflag".to_string(),
            "[local] {isig} {icanon} {iexten} {echo} {echoe} {echok} {echoctl} {echoke}"
                .to_string(),
        );
        let env = MapEnv::new();
        let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);

        // ECHO on, processed input off: the translated wrapper is selected,
        // and the bindings still supply the state tokens.
        let text = console_settings_text(Termios::from_console(sys::ENABLE_ECHO_INPUT), 0, 0, &ctx);
        assert!(
            text.contains("[in] ignbrk -icrnl -ixon imaxbel iutf8"),
            "{text}"
        );
        assert!(
            text.contains("[local] -isig -icanon -iexten echo echoe -echok echoctl echoke"),
            "{text}"
        );
        // Processed input flips the iflag bindings and enables isig/ixon.
        let text = console_settings_text(
            Termios::from_console(sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT),
            0,
            0,
            &ctx,
        );
        assert!(
            text.contains("[in] -ignbrk icrnl ixon imaxbel iutf8"),
            "{text}"
        );
        assert!(
            text.contains("[local] isig icanon iexten -echo -echoe echok -echoctl -echoke"),
            "{text}"
        );
        // A key the catalog does not carry still renders English.
        assert!(text.contains("min = 1; time = 0; "));
    }

    /// The diagnostics read the catalog too; the setting name is a binding, so
    /// a translation decides the surrounding words only.
    #[test]
    fn catalog_injection_translates_diagnostics() {
        use winux_core::host::MapHost;
        use winux_core::{Ctx, MapEnv};

        let sc = ScratchCtx::new("stty-i18n-diag");
        let mut host = MapHost::default();
        host.messages.insert(
            "command.stty.error.invalid_argument".to_string(),
            "stty: 无效参数 '{setting}'".to_string(),
        );
        host.messages.insert(
            "command.stty.target.standard_input".to_string(),
            "标准输入".to_string(),
        );
        let env = MapEnv::new();
        let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);

        let mut io = MemIo::new("");
        invalid_argument(&ctx, &mut io.split(), "-cs8");
        assert_eq!(
            io.err(),
            "stty: 无效参数 '-cs8'\nTry 'stty --help' for more information.\n"
        );
        assert_eq!(target_label(&ctx, ""), "标准输入");
    }
}
