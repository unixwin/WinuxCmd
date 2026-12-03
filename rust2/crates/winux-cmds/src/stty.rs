//! `stty` — print or change terminal characteristics (`#1488`, `#1985`).
//!
//! The settings language, the three display formats and every diagnostic
//! are a port of GNU coreutils 9.4 `src/stty.c` over the Linux/glibc
//! termios layout of the WSL oracle (NCCS 32, Linux flag values, glibc
//! speed encoding), probed against `stty (GNU coreutils) 9.4` for #1985:
//!
//! * `-g` prints `iflag:oflag:cflag:lflag` then the 32 `c_cc` slots in
//!   `%lx` (a disabled slot is `0`, VSTART is `^Q` = `11`); the same string
//!   is accepted back as a setting, so the format round-trips through GNU.
//! * `-a` prints the speed/size/line line, the control characters and the
//!   four flag groups of the GNU tables, wrapped at the screen width
//!   (`wrapf`); without arguments only the deviations from `stty sane` are
//!   shown (`display_changed`), so the two outputs differ like GNU's.
//! * Options are scanned the way getopt_long("-agF:") does with opterr off:
//!   unrecognized tokens are settings, `--` ends the scan, abbreviations of
//!   `--all/--save/--file/--help/--version` work, and `--help`/`--version`
//!   print the GNU texts (the command owns them; the dispatcher passes the
//!   whole argv through).
//! * Settings are validated before the device is touched, applied to a
//!   termios image, written, read back and compared: a device that cannot
//!   represent a request reports `unable to perform all requested
//!   operations` instead of succeeding silently.
//! * Device diagnostics quote like GNU `quotef`: `'standard input'` (it has
//!   a space) but `/tmp` or `con` bare; a directory operand of `-F` is
//!   `Inappropriate ioctl for device`.
//!
//! Windows console model. The device is a console input handle (stdin, or
//! `-F` naming `CON`/`CONIN$`/`/dev/tty` or any path that opens to one).
//! Three termios bits are console-backed: `isig` <-> ENABLE_PROCESSED_INPUT,
//! `icanon` <-> ENABLE_LINE_INPUT, `echo` <-> ENABLE_ECHO_INPUT (the console
//! only echoes in line mode, so `echo` with `-icanon` is remembered and
//! takes effect when line mode returns). Everything else a pty would store
//! but a console cannot hold (speeds, line discipline, control characters,
//! the remaining flags) lives in a per-console termios record kept in the
//! console host's alias table (`AddConsoleAliasW`, exe name
//! `winuxcmd-stty`): it lives exactly as long as the console, like a pty's
//! state, and starts as `stty sane` at 38400 baud. The window size is the
//! console screen buffer's visible window (queried through `CONOUT$`, not
//! the input handle); `rows`/`cols` resize that window.

use std::ffi::OsString;

use winux_core::{CmdResult, Ctx, Io};

use crate::{fsutil, gnuhelp};

/// `stty --help` of the WSL coreutils 9.4 oracle (Linux build), verbatim.
const HELP: &str = r#"Usage: stty [-F DEVICE | --file=DEVICE] [SETTING]...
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
 * [-]cmspar     use "stick" (mark/space) parity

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
 * [-]echoprt    echo erased characters backward, between '\' and '/'
 * [-]extproc    enable "LINEMODE"; useful with high latency links
 * [-]flusho     discard output
   [-]icanon     enable special characters: erase, kill, werase, rprnt
   [-]iexten     enable non-POSIX special characters
   [-]isig       enable interrupt, quit, and suspend special characters
   [-]noflsh     disable flushing after interrupt and quit special characters
 * [-]prterase   same as [-]echoprt
 * [-]tostop     stop background jobs that try to write to the terminal
 * [-]xcase      with icanon, escape with '\' for uppercase characters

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

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/stty>
or available locally via: info '(coreutils) stty invocation'
"#;

// ---------------------------------------------------------------------------
// Linux/glibc termios layout (the oracle's ABI).
// ---------------------------------------------------------------------------

const NCCS: usize = 32;

// c_iflag
const IGNBRK: u32 = 0x1;
const BRKINT: u32 = 0x2;
const IGNPAR: u32 = 0x4;
const PARMRK: u32 = 0x8;
const INPCK: u32 = 0x10;
const ISTRIP: u32 = 0x20;
const INLCR: u32 = 0x40;
const IGNCR: u32 = 0x80;
const ICRNL: u32 = 0x100;
const IUCLC: u32 = 0x200;
const IXON: u32 = 0x400;
const IXANY: u32 = 0x800;
const IXOFF: u32 = 0x1000;
const IMAXBEL: u32 = 0x2000;
const IUTF8: u32 = 0x4000;
/// glibc's private "input speed 0" marker; tcsetattr never passes it on.
const IBAUD0: u32 = 0x8000_0000;

// c_oflag
const OPOST: u32 = 0x1;
const OLCUC: u32 = 0x2;
const ONLCR: u32 = 0x4;
const OCRNL: u32 = 0x8;
const ONOCR: u32 = 0x10;
const ONLRET: u32 = 0x20;
const OFILL: u32 = 0x40;
const OFDEL: u32 = 0x80;
const NLDLY: u32 = 0x100;
const CRDLY: u32 = 0x600;
const TABDLY: u32 = 0x1800;
const TAB3: u32 = 0x1800;
const BSDLY: u32 = 0x2000;
const VTDLY: u32 = 0x4000;
const FFDLY: u32 = 0x8000;

// c_cflag
const CBAUD: u32 = 0x100f;
const B38400: u32 = 0xf;
const CSIZE: u32 = 0x30;
const CS7: u32 = 0x20;
const CS8: u32 = 0x30;
const CSTOPB: u32 = 0x40;
const CREAD: u32 = 0x80;
const PARENB: u32 = 0x100;
const PARODD: u32 = 0x200;
const HUPCL: u32 = 0x400;
const CLOCAL: u32 = 0x800;
const CMSPAR: u32 = 0x4000_0000;
const CRTSCTS: u32 = 0x8000_0000;

// c_lflag
const ISIG: u32 = 0x1;
const ICANON: u32 = 0x2;
const XCASE: u32 = 0x4;
const ECHO: u32 = 0x8;
const ECHOE: u32 = 0x10;
const ECHOK: u32 = 0x20;
const ECHONL: u32 = 0x40;
const NOFLSH: u32 = 0x80;
const TOSTOP: u32 = 0x100;
const ECHOCTL: u32 = 0x200;
const ECHOPRT: u32 = 0x400;
const ECHOKE: u32 = 0x800;
const FLUSHO: u32 = 0x1000;
const IEXTEN: u32 = 0x8000;
const EXTPROC: u32 = 0x10000;

// c_cc slots
const VINTR: usize = 0;
const VQUIT: usize = 1;
const VERASE: usize = 2;
const VKILL: usize = 3;
const VEOF: usize = 4;
const VTIME: usize = 5;
const VMIN: usize = 6;
const VSWTC: usize = 7;
const VSTART: usize = 8;
const VSTOP: usize = 9;
const VSUSP: usize = 10;
const VEOL: usize = 11;
const VREPRINT: usize = 12;
const VDISCARD: usize = 13;
const VWERASE: usize = 14;
const VLNEXT: usize = 15;
const VEOL2: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Termios {
    iflag: u32,
    oflag: u32,
    cflag: u32,
    lflag: u32,
    line: u8,
    cc: [u8; NCCS],
}

impl Termios {
    const ZERO: Termios = Termios {
        iflag: 0,
        oflag: 0,
        cflag: 0,
        lflag: 0,
        line: 0,
        cc: [0; NCCS],
    };

    /// glibc `cfgetispeed`.
    fn ispeed(&self) -> u32 {
        if self.iflag & IBAUD0 != 0 {
            0
        } else {
            self.cflag & CBAUD
        }
    }

    /// glibc `cfgetospeed`.
    fn ospeed(&self) -> u32 {
        self.cflag & CBAUD
    }

    /// glibc `cfsetispeed`: speed 0 means "same as output".
    fn set_ispeed(&mut self, speed: u32) {
        if speed == 0 {
            self.iflag |= IBAUD0;
        } else {
            self.iflag &= !IBAUD0;
            self.cflag = (self.cflag & !CBAUD) | speed;
        }
    }

    fn set_ospeed(&mut self, speed: u32) {
        self.cflag = (self.cflag & !CBAUD) | speed;
    }

    fn flags_mut(&mut self, ty: ModeType) -> Option<&mut u32> {
        match ty {
            ModeType::Control => Some(&mut self.cflag),
            ModeType::Input => Some(&mut self.iflag),
            ModeType::Output => Some(&mut self.oflag),
            ModeType::Local => Some(&mut self.lflag),
            ModeType::Combination => None,
        }
    }

    fn flags(&self, ty: ModeType) -> u32 {
        match ty {
            ModeType::Control => self.cflag,
            ModeType::Input => self.iflag,
            ModeType::Output => self.oflag,
            ModeType::Local => self.lflag,
            ModeType::Combination => 0,
        }
    }

    /// `stty sane` applied to a 38400-baud 8-bit line: the state a Windows
    /// console starts from (and what a fresh Linux pty reports after
    /// `stty sane`: `2502:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0...`).
    fn sane_console() -> Termios {
        // `sane` leaves ixon (no SANE flag) and the line's speed/size alone,
        // so start from a fresh pty's ixon + 38400 cs8 cread.
        let mut t = Termios {
            iflag: IXON,
            cflag: B38400 | CS8 | CREAD,
            ..Termios::ZERO
        };
        sane_mode(&mut t);
        t
    }
}

// ---------------------------------------------------------------------------
// GNU tables (stty.c mode_info / control_info / speeds, Linux build).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModeType {
    Control,
    Input,
    Output,
    Local,
    Combination,
}

const SANE_SET: u8 = 1;
const SANE_UNSET: u8 = 2;
const REV: u8 = 4;
const OMIT: u8 = 8;

struct ModeInfo {
    name: &'static str,
    ty: ModeType,
    flags: u8,
    bits: u32,
    mask: u32,
}

const fn mi(name: &'static str, ty: ModeType, flags: u8, bits: u32, mask: u32) -> ModeInfo {
    ModeInfo {
        name,
        ty,
        flags,
        bits,
        mask,
    }
}

use ModeType::{Combination as Comb, Control as Ctl, Input as Inp, Local as Loc, Output as Out};

static MODE_INFO: &[ModeInfo] = &[
    mi("parenb", Ctl, REV, PARENB, 0),
    mi("parodd", Ctl, REV, PARODD, 0),
    mi("cmspar", Ctl, REV, CMSPAR, 0),
    mi("cs5", Ctl, 0, 0, CSIZE),
    mi("cs6", Ctl, 0, 0x10, CSIZE),
    mi("cs7", Ctl, 0, CS7, CSIZE),
    mi("cs8", Ctl, 0, CS8, CSIZE),
    mi("hupcl", Ctl, REV, HUPCL, 0),
    mi("hup", Ctl, REV | OMIT, HUPCL, 0),
    mi("cstopb", Ctl, REV, CSTOPB, 0),
    mi("cread", Ctl, SANE_SET | REV, CREAD, 0),
    mi("clocal", Ctl, REV, CLOCAL, 0),
    mi("crtscts", Ctl, REV, CRTSCTS, 0),
    mi("ignbrk", Inp, SANE_UNSET | REV, IGNBRK, 0),
    mi("brkint", Inp, SANE_SET | REV, BRKINT, 0),
    mi("ignpar", Inp, REV, IGNPAR, 0),
    mi("parmrk", Inp, REV, PARMRK, 0),
    mi("inpck", Inp, REV, INPCK, 0),
    mi("istrip", Inp, REV, ISTRIP, 0),
    mi("inlcr", Inp, SANE_UNSET | REV, INLCR, 0),
    mi("igncr", Inp, SANE_UNSET | REV, IGNCR, 0),
    mi("icrnl", Inp, SANE_SET | REV, ICRNL, 0),
    mi("ixon", Inp, REV, IXON, 0),
    mi("ixoff", Inp, SANE_UNSET | REV, IXOFF, 0),
    mi("tandem", Inp, REV | OMIT, IXOFF, 0),
    mi("iuclc", Inp, SANE_UNSET | REV, IUCLC, 0),
    mi("ixany", Inp, SANE_UNSET | REV, IXANY, 0),
    mi("imaxbel", Inp, SANE_SET | REV, IMAXBEL, 0),
    mi("iutf8", Inp, SANE_UNSET | REV, IUTF8, 0),
    mi("opost", Out, SANE_SET | REV, OPOST, 0),
    mi("olcuc", Out, SANE_UNSET | REV, OLCUC, 0),
    mi("ocrnl", Out, SANE_UNSET | REV, OCRNL, 0),
    mi("onlcr", Out, SANE_SET | REV, ONLCR, 0),
    mi("onocr", Out, SANE_UNSET | REV, ONOCR, 0),
    mi("onlret", Out, SANE_UNSET | REV, ONLRET, 0),
    mi("ofill", Out, SANE_UNSET | REV, OFILL, 0),
    mi("ofdel", Out, SANE_UNSET | REV, OFDEL, 0),
    mi("nl1", Out, SANE_UNSET, 0x100, NLDLY),
    mi("nl0", Out, SANE_SET, 0, NLDLY),
    mi("cr3", Out, SANE_UNSET, 0x600, CRDLY),
    mi("cr2", Out, SANE_UNSET, 0x400, CRDLY),
    mi("cr1", Out, SANE_UNSET, 0x200, CRDLY),
    mi("cr0", Out, SANE_SET, 0, CRDLY),
    mi("tab3", Out, SANE_UNSET, TAB3, TABDLY),
    mi("tab2", Out, SANE_UNSET, 0x1000, TABDLY),
    mi("tab1", Out, SANE_UNSET, 0x800, TABDLY),
    mi("tab0", Out, SANE_SET, 0, TABDLY),
    mi("bs1", Out, SANE_UNSET, 0x2000, BSDLY),
    mi("bs0", Out, SANE_SET, 0, BSDLY),
    mi("vt1", Out, SANE_UNSET, 0x4000, VTDLY),
    mi("vt0", Out, SANE_SET, 0, VTDLY),
    mi("ff1", Out, SANE_UNSET, 0x8000, FFDLY),
    mi("ff0", Out, SANE_SET, 0, FFDLY),
    mi("isig", Loc, SANE_SET | REV, ISIG, 0),
    mi("icanon", Loc, SANE_SET | REV, ICANON, 0),
    mi("iexten", Loc, SANE_SET | REV, IEXTEN, 0),
    mi("echo", Loc, SANE_SET | REV, ECHO, 0),
    mi("echoe", Loc, SANE_SET | REV, ECHOE, 0),
    mi("crterase", Loc, REV | OMIT, ECHOE, 0),
    mi("echok", Loc, SANE_SET | REV, ECHOK, 0),
    mi("echonl", Loc, SANE_UNSET | REV, ECHONL, 0),
    mi("noflsh", Loc, SANE_UNSET | REV, NOFLSH, 0),
    mi("xcase", Loc, SANE_UNSET | REV, XCASE, 0),
    mi("tostop", Loc, SANE_UNSET | REV, TOSTOP, 0),
    mi("echoprt", Loc, SANE_UNSET | REV, ECHOPRT, 0),
    mi("prterase", Loc, REV | OMIT, ECHOPRT, 0),
    mi("echoctl", Loc, SANE_SET | REV, ECHOCTL, 0),
    mi("ctlecho", Loc, REV | OMIT, ECHOCTL, 0),
    mi("echoke", Loc, SANE_SET | REV, ECHOKE, 0),
    mi("crtkill", Loc, REV | OMIT, ECHOKE, 0),
    mi("flusho", Loc, SANE_UNSET | REV, FLUSHO, 0),
    mi("extproc", Loc, SANE_UNSET | REV, EXTPROC, 0),
    mi("evenp", Comb, REV | OMIT, 0, 0),
    mi("parity", Comb, REV | OMIT, 0, 0),
    mi("oddp", Comb, REV | OMIT, 0, 0),
    mi("nl", Comb, REV | OMIT, 0, 0),
    mi("ek", Comb, OMIT, 0, 0),
    mi("sane", Comb, OMIT, 0, 0),
    mi("cooked", Comb, REV | OMIT, 0, 0),
    mi("raw", Comb, REV | OMIT, 0, 0),
    mi("pass8", Comb, REV | OMIT, 0, 0),
    mi("litout", Comb, REV | OMIT, 0, 0),
    mi("cbreak", Comb, REV | OMIT, 0, 0),
    mi("decctlq", Comb, REV | OMIT, 0, 0),
    mi("tabs", Comb, REV | OMIT, 0, 0),
    mi("lcase", Comb, REV | OMIT, 0, 0),
    mi("LCASE", Comb, REV | OMIT, 0, 0),
    mi("crt", Comb, OMIT, 0, 0),
    mi("dec", Comb, OMIT, 0, 0),
];

struct ControlInfo {
    name: &'static str,
    saneval: u8,
    offset: usize,
}

const fn ci(name: &'static str, saneval: u8, offset: usize) -> ControlInfo {
    ControlInfo {
        name,
        saneval,
        offset,
    }
}

/// `min` and `time` must stay last (the display loops stop at `min`).
static CONTROL_INFO: &[ControlInfo] = &[
    ci("intr", 3, VINTR),
    ci("quit", 28, VQUIT),
    ci("erase", 127, VERASE),
    ci("kill", 21, VKILL),
    ci("eof", 4, VEOF),
    ci("eol", 0, VEOL),
    ci("eol2", 0, VEOL2),
    ci("swtch", 0, VSWTC),
    ci("start", 17, VSTART),
    ci("stop", 19, VSTOP),
    ci("susp", 26, VSUSP),
    ci("rprnt", 18, VREPRINT),
    ci("werase", 23, VWERASE),
    ci("lnext", 22, VLNEXT),
    ci("flush", 15, VDISCARD),
    ci("discard", 15, VDISCARD),
    ci("min", 1, VMIN),
    ci("time", 0, VTIME),
];

/// glibc Linux speed table: (spelling, speed_t, numeric value).
static SPEEDS: &[(&str, u32, u64)] = &[
    ("0", 0, 0),
    ("50", 1, 50),
    ("75", 2, 75),
    ("110", 3, 110),
    ("134", 4, 134),
    ("134.5", 4, 134),
    ("150", 5, 150),
    ("200", 6, 200),
    ("300", 7, 300),
    ("600", 8, 600),
    ("1200", 9, 1200),
    ("1800", 0xa, 1800),
    ("2400", 0xb, 2400),
    ("4800", 0xc, 4800),
    ("9600", 0xd, 9600),
    ("19200", 0xe, 19200),
    ("38400", 0xf, 38400),
    ("exta", 0xe, 19200),
    ("extb", 0xf, 38400),
    ("57600", 0x1001, 57600),
    ("115200", 0x1002, 115200),
    ("230400", 0x1003, 230400),
    ("460800", 0x1004, 460800),
    ("500000", 0x1005, 500000),
    ("576000", 0x1006, 576000),
    ("921600", 0x1007, 921600),
    ("1000000", 0x1008, 1000000),
    ("1152000", 0x1009, 1152000),
    ("1500000", 0x100a, 1500000),
    ("2000000", 0x100b, 2000000),
    ("2500000", 0x100c, 2500000),
    ("3000000", 0x100d, 3000000),
    ("3500000", 0x100e, 3500000),
    ("4000000", 0x100f, 4000000),
];

fn string_to_baud(arg: &str) -> Option<u32> {
    SPEEDS
        .iter()
        .find(|(s, _, _)| *s == arg)
        .map(|&(_, b, _)| b)
}

fn baud_to_value(speed: u32) -> u64 {
    SPEEDS
        .iter()
        .find(|(_, b, _)| *b == speed)
        .map_or(0, |&(_, _, v)| v)
}

fn sane_mode(t: &mut Termios) {
    for c in CONTROL_INFO {
        t.cc[c.offset] = c.saneval;
    }
    for m in MODE_INFO {
        if m.flags & SANE_SET != 0 {
            if let Some(bits) = t.flags_mut(m.ty) {
                *bits = (*bits & !m.mask) | m.bits;
            }
        } else if m.flags & SANE_UNSET != 0 {
            if let Some(bits) = t.flags_mut(m.ty) {
                *bits = *bits & !m.mask & !m.bits;
            }
        }
    }
}

/// stty.c `set_mode`; false when `-NAME` names a non-reversible mode.
fn set_mode(info: &ModeInfo, reversed: bool, t: &mut Termios) -> bool {
    if reversed && info.flags & REV == 0 {
        return false;
    }
    if let Some(bits) = t.flags_mut(info.ty) {
        if reversed {
            *bits = *bits & !info.mask & !info.bits;
        } else {
            *bits = (*bits & !info.mask) | info.bits;
        }
        return true;
    }
    match info.name {
        "evenp" | "parity" => {
            t.cflag = if reversed {
                (t.cflag & !PARENB & !CSIZE) | CS8
            } else {
                (t.cflag & !PARODD & !CSIZE) | PARENB | CS7
            };
        }
        "oddp" => {
            t.cflag = if reversed {
                (t.cflag & !PARENB & !CSIZE) | CS8
            } else {
                (t.cflag & !CSIZE) | CS7 | PARODD | PARENB
            };
        }
        "nl" => {
            if reversed {
                t.iflag = (t.iflag | ICRNL) & !INLCR & !IGNCR;
                t.oflag = (t.oflag | ONLCR) & !OCRNL & !ONLRET;
            } else {
                t.iflag &= !ICRNL;
                t.oflag &= !ONLCR;
            }
        }
        "ek" => {
            t.cc[VERASE] = 127;
            t.cc[VKILL] = 21;
        }
        "sane" => sane_mode(t),
        "cbreak" => {
            if reversed {
                t.lflag |= ICANON;
            } else {
                t.lflag &= !ICANON;
            }
        }
        "pass8" => {
            if reversed {
                t.cflag = (t.cflag & !CSIZE) | CS7 | PARENB;
                t.iflag |= ISTRIP;
            } else {
                t.cflag = (t.cflag & !PARENB & !CSIZE) | CS8;
                t.iflag &= !ISTRIP;
            }
        }
        "litout" => {
            if reversed {
                t.cflag = (t.cflag & !CSIZE) | CS7 | PARENB;
                t.iflag |= ISTRIP;
                t.oflag |= OPOST;
            } else {
                t.cflag = (t.cflag & !PARENB & !CSIZE) | CS8;
                t.iflag &= !ISTRIP;
                t.oflag &= !OPOST;
            }
        }
        "raw" | "cooked" => {
            let cooked = (info.name == "raw") == reversed;
            if cooked {
                t.iflag |= BRKINT | IGNPAR | ISTRIP | ICRNL | IXON;
                t.oflag |= OPOST;
                t.lflag |= ISIG | ICANON;
            } else {
                t.iflag = 0;
                t.oflag &= !OPOST;
                t.lflag &= !(ISIG | ICANON | XCASE);
                t.cc[VMIN] = 1;
                t.cc[VTIME] = 0;
            }
        }
        "decctlq" => {
            if reversed {
                t.iflag |= IXANY;
            } else {
                t.iflag &= !IXANY;
            }
        }
        "tabs" => {
            let tab = if reversed { TAB3 } else { 0 };
            t.oflag = (t.oflag & !TABDLY) | tab;
        }
        "lcase" | "LCASE" => {
            if reversed {
                t.lflag &= !XCASE;
                t.iflag &= !IUCLC;
                t.oflag &= !OLCUC;
            } else {
                t.lflag |= XCASE;
                t.iflag |= IUCLC;
                t.oflag |= OLCUC;
            }
        }
        "crt" => t.lflag |= ECHOE | ECHOCTL | ECHOKE,
        "dec" => {
            t.cc[VINTR] = 3;
            t.cc[VERASE] = 127;
            t.cc[VKILL] = 21;
            t.lflag |= ECHOE | ECHOCTL | ECHOKE;
            t.iflag &= !IXANY;
        }
        _ => {}
    }
    true
}

// ---------------------------------------------------------------------------
// Diagnostics.
// ---------------------------------------------------------------------------

/// A terminating diagnostic: GNU `error (EXIT_FAILURE, ...)` (no try-help)
/// or `error (0, ...)` + `usage (EXIT_FAILURE)` (with it).
#[derive(Debug)]
struct Die {
    msg: String,
    try_help: bool,
}

fn die(msg: String) -> Die {
    Die {
        msg,
        try_help: false,
    }
}

fn usage_die(msg: String) -> Die {
    Die {
        msg,
        try_help: true,
    }
}

/// gnulib `quote()` in the C locale (straight quotes).
fn quote(text: &str) -> String {
    let mut out = String::from("'");
    for ch in text.chars() {
        match ch {
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\{:03o}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// gnulib `xnumtoumax (s, 0, 0, max, "bB", "invalid integer argument", 0)`.
fn integer_arg(s: &str, max: u64) -> Result<u64, Die> {
    let invalid = || die(format!("invalid integer argument: {}", quote(s)));
    let body = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    if body.starts_with('-') {
        return Err(invalid());
    }
    let body = body.strip_prefix('+').unwrap_or(body);
    let (radix, digits) =
        if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            (16, h)
        } else if body.len() > 1 && body.starts_with('0') {
            (8, &body[1..])
        } else {
            (10, body)
        };
    let end = digits
        .char_indices()
        .find(|&(_, c)| !c.is_digit(radix))
        .map_or(digits.len(), |(i, _)| i);
    if end == 0 && !(radix == 8 && body.starts_with('0')) {
        return Err(invalid());
    }
    let mut overflow = false;
    let mut value: u64 = 0;
    for c in digits[..end].chars() {
        match value
            .checked_mul(u64::from(radix))
            .and_then(|v| v.checked_add(u64::from(c.to_digit(radix).unwrap_or(0))))
        {
            Some(v) => value = v,
            None => overflow = true,
        }
    }
    let suffix = &digits[end..];
    let scale: u64 = match suffix {
        "" => 1,
        "b" => 512,
        "B" => 1024,
        _ => return Err(invalid()),
    };
    match value.checked_mul(scale) {
        Some(v) if !overflow => value = v,
        _ => overflow = true,
    }
    if overflow || value > max {
        let reason = if overflow || value > (i32::MAX as u64) / 2 {
            "Value too large for defined data type"
        } else {
            "Numerical result out of range"
        };
        return Err(die(format!(
            "invalid integer argument: {}: {reason}",
            quote(s)
        )));
    }
    Ok(value)
}

/// stty.c `set_control_char`.
fn set_control_char(info: &ControlInfo, arg: &str, t: &mut Termios) -> Result<(), Die> {
    let bytes = arg.as_bytes();
    let value: u64 = if info.name == "min" || info.name == "time" {
        integer_arg(arg, 255)?
    } else if bytes.len() <= 1 {
        u64::from(bytes.first().copied().unwrap_or(0))
    } else if arg == "^-" || arg == "undef" {
        0
    } else if bytes[0] == b'^' {
        if bytes[1] == b'?' {
            127
        } else {
            u64::from(bytes[1] & !0o140)
        }
    } else {
        integer_arg(arg, 255)?
    };
    t.cc[info.offset] = value as u8;
    Ok(())
}

/// strtoul-style hex field for `recover_mode`: optional blanks and `+`,
/// optional `0x`, at least one hex digit, the whole field consumed.
fn recover_field(field: &str, max: u64) -> Option<u64> {
    let f = field.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let f = f.strip_prefix('+').unwrap_or(f);
    let f = f
        .strip_prefix("0x")
        .or_else(|| f.strip_prefix("0X"))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(f);
    if f.is_empty() || !f.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u64::from_str_radix(f, 16).ok()?;
    (v <= max).then_some(v)
}

/// stty.c `recover_mode`: exactly 4 flag words and NCCS cc slots.
fn recover_mode(arg: &str, t: &mut Termios) -> bool {
    let fields: Vec<&str> = arg.split(':').collect();
    if fields.len() != 4 + NCCS {
        return false;
    }
    let mut flags = [0u32; 4];
    for (slot, f) in flags.iter_mut().zip(&fields[..4]) {
        match recover_field(f, u64::from(u32::MAX)) {
            Some(v) => *slot = v as u32,
            None => return false,
        }
    }
    let mut cc = [0u8; NCCS];
    for (slot, f) in cc.iter_mut().zip(&fields[4..]) {
        match recover_field(f, 0xff) {
            Some(v) => *slot = v as u8,
            None => return false,
        }
    }
    t.iflag = flags[0];
    t.oflag = flags[1];
    t.cflag = flags[2];
    t.lflag = flags[3];
    t.cc = cc;
    true
}

// ---------------------------------------------------------------------------
// Display (wrapf and the three formats).
// ---------------------------------------------------------------------------

struct Wrap {
    out: String,
    col: usize,
    max_col: usize,
}

impl Wrap {
    fn new(max_col: usize) -> Self {
        Wrap {
            out: String::new(),
            col: 0,
            max_col,
        }
    }

    /// stty.c `wrapf`: break before an item that would reach the margin,
    /// otherwise separate items with one space.
    fn wrapf(&mut self, item: &str) {
        let len = item.len();
        if self.col > 0 {
            if self.max_col as i64 - self.col as i64 <= len as i64 {
                self.out.push('\n');
                self.col = 0;
            } else {
                self.out.push(' ');
                self.col += 1;
            }
        }
        self.out.push_str(item);
        self.col += len;
    }

    fn newline(&mut self) {
        self.out.push('\n');
        self.col = 0;
    }
}

/// stty.c `visible`.
fn visible(ch: u8) -> String {
    if ch == 0 {
        return "<undef>".to_string();
    }
    let mut s = String::new();
    if ch >= 32 {
        if ch < 127 {
            s.push(ch as char);
        } else if ch == 127 {
            s.push_str("^?");
        } else {
            s.push_str("M-");
            if ch >= 128 + 32 {
                if ch < 128 + 127 {
                    s.push((ch - 128) as char);
                } else {
                    s.push_str("^?");
                }
            } else {
                s.push('^');
                s.push((ch - 128 + 64) as char);
            }
        }
    } else {
        s.push('^');
        s.push((ch + 64) as char);
    }
    s
}

fn display_speed(t: &Termios, fancy: bool, w: &mut Wrap) {
    if t.ispeed() == 0 || t.ispeed() == t.ospeed() {
        let v = baud_to_value(t.ospeed());
        if fancy {
            w.wrapf(&format!("speed {v} baud;"));
        } else {
            w.wrapf(&format!("{v}\n"));
        }
    } else {
        let (i, o) = (baud_to_value(t.ispeed()), baud_to_value(t.ospeed()));
        if fancy {
            w.wrapf(&format!("ispeed {i} baud; ospeed {o} baud;"));
        } else {
            w.wrapf(&format!("{i} {o}\n"));
        }
    }
    if !fancy {
        w.col = 0;
    }
}

/// Window-size query outcome: `Unsupported` is GNU's EINVAL branch (no
/// size for this device), `Failed` any other errno.
#[derive(Clone, Debug)]
enum SizeError {
    Unsupported,
    Failed(String),
}

fn display_window_size(
    fancy: bool,
    size: Result<(u16, u16), SizeError>,
    device: &str,
    w: &mut Wrap,
) -> Result<(), Die> {
    match size {
        Ok((rows, cols)) => {
            if fancy {
                w.wrapf(&format!("rows {rows}; columns {cols};"));
            } else {
                w.wrapf(&format!("{rows} {cols}\n"));
                w.col = 0;
            }
            Ok(())
        }
        Err(SizeError::Failed(reason)) => Err(die(format!("{}: {reason}", fsutil::quotef(device)))),
        Err(SizeError::Unsupported) if fancy => Ok(()),
        Err(SizeError::Unsupported) => Err(die(format!(
            "{}: no size information for this device",
            fsutil::quotef(device)
        ))),
    }
}

fn display_all(
    t: &Termios,
    size: Result<(u16, u16), SizeError>,
    device: &str,
    w: &mut Wrap,
) -> Result<(), Die> {
    display_speed(t, true, w);
    display_window_size(true, size, device, w)?;
    w.wrapf(&format!("line = {};", t.line));
    w.newline();
    for c in CONTROL_INFO.iter().take_while(|c| c.name != "min") {
        if c.name == "flush" {
            continue;
        }
        w.wrapf(&format!("{} = {};", c.name, visible(t.cc[c.offset])));
    }
    w.wrapf(&format!("min = {}; time = {};", t.cc[VMIN], t.cc[VTIME]));
    if w.col != 0 {
        w.out.push('\n');
    }
    w.col = 0;
    let mut prev = ModeType::Control;
    for m in MODE_INFO {
        if m.flags & OMIT != 0 {
            continue;
        }
        if m.ty != prev {
            w.newline();
            prev = m.ty;
        }
        let mask = if m.mask != 0 { m.mask } else { m.bits };
        if t.flags(m.ty) & mask == m.bits {
            w.wrapf(m.name);
        } else if m.flags & REV != 0 {
            w.wrapf(&format!("-{}", m.name));
        }
    }
    w.newline();
    Ok(())
}

fn display_changed(t: &Termios, w: &mut Wrap) {
    display_speed(t, true, w);
    w.wrapf(&format!("line = {};", t.line));
    w.newline();
    let mut empty_line = true;
    for c in CONTROL_INFO.iter().take_while(|c| c.name != "min") {
        if t.cc[c.offset] == c.saneval || c.name == "flush" {
            continue;
        }
        empty_line = false;
        w.wrapf(&format!("{} = {};", c.name, visible(t.cc[c.offset])));
    }
    if t.lflag & ICANON == 0 {
        w.wrapf(&format!("min = {}; time = {};\n", t.cc[VMIN], t.cc[VTIME]));
    } else if !empty_line {
        w.out.push('\n');
    }
    w.col = 0;
    let mut empty_line = true;
    let mut prev = ModeType::Control;
    for m in MODE_INFO {
        if m.flags & OMIT != 0 {
            continue;
        }
        if m.ty != prev {
            if !empty_line {
                w.newline();
                empty_line = true;
            }
            prev = m.ty;
        }
        let mask = if m.mask != 0 { m.mask } else { m.bits };
        if t.flags(m.ty) & mask == m.bits {
            if m.flags & SANE_UNSET != 0 {
                w.wrapf(m.name);
                empty_line = false;
            }
        } else if m.flags & (SANE_SET | REV) == SANE_SET | REV {
            w.wrapf(&format!("-{}", m.name));
            empty_line = false;
        }
    }
    if !empty_line {
        w.out.push('\n');
    }
    w.col = 0;
}

fn display_recoverable(t: &Termios) -> String {
    let mut s = format!("{:x}:{:x}:{:x}:{:x}", t.iflag, t.oflag, t.cflag, t.lflag);
    for c in t.cc {
        s.push_str(&format!(":{c:x}"));
    }
    s.push('\n');
    s
}

// ---------------------------------------------------------------------------
// Device abstraction.
// ---------------------------------------------------------------------------

/// What stty needs from a terminal device.
trait Device {
    /// tcgetattr; `Err(reason)` (e.g. "Inappropriate ioctl for device").
    fn get(&mut self) -> Result<Termios, String>;
    /// tcsetattr.
    fn set(&mut self, t: &Termios) -> Result<(), String>;
    /// TIOCGWINSZ: (rows, cols).
    fn size(&mut self) -> Result<(u16, u16), SizeError>;
    /// TIOCSWINSZ.
    fn set_size(&mut self, rows: u16, cols: u16) -> Result<(), String>;
}

/// `screen_columns`: the stdout terminal width, else `$COLUMNS` in
/// [1, INT_MAX], else 80.
fn screen_columns(ctx: &Ctx, stdout_cols: Option<u16>) -> usize {
    if let Some(c) = stdout_cols.filter(|&c| c > 0) {
        return usize::from(c);
    }
    ctx.env
        .get("COLUMNS")
        .and_then(|v| v.to_str().and_then(parse_c_long))
        .filter(|&n| n > 0 && n <= i64::from(i32::MAX))
        .map_or(80, |n| n as usize)
}

/// xstrtol base 0 without suffixes (the `$COLUMNS` reader).
fn parse_c_long(s: &str) -> Option<i64> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if body.len() > 1 && body.starts_with('0') {
        i64::from_str_radix(&body[1..], 8).ok()?
    } else {
        body.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

// ---------------------------------------------------------------------------
// Option scan (getopt_long "-agF:" with opterr = 0) and the settings pass.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Scan {
    all: bool,
    save: bool,
    file: Option<String>,
    noargs: bool,
    settings: Vec<String>,
}

enum ScanEnd {
    Help,
    Version,
}

fn scan_options(args: &[String]) -> Result<Result<Scan, ScanEnd>, Die> {
    const LONGOPTS: [&str; 6] = ["all", "save", "file", "-debug", "help", "version"];
    let mut s = Scan {
        noargs: true,
        ..Scan::default()
    };
    fn set_file(s: &mut Scan, value: &str) -> Result<(), Die> {
        if s.file.is_some() {
            return Err(die("only one device may be specified".to_string()));
        }
        s.file = Some(value.to_string());
        Ok(())
    }
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let mut setting = false;
        if arg == "--" {
            // getopt stops here; the rest stays in argv for the settings
            // pass but never counts as a setting for `noargs`.
            s.settings.extend(args[i..].iter().cloned());
            break;
        } else if let Some(body) = arg.strip_prefix("--") {
            let (name, value) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (body, None),
            };
            let exact = LONGOPTS.iter().find(|o| **o == name);
            let mut prefixed = LONGOPTS.iter().filter(|o| o.starts_with(name));
            let hit = exact.or_else(|| {
                let first = prefixed.next();
                if prefixed.next().is_some() {
                    None
                } else {
                    first
                }
            });
            match (hit.copied(), value) {
                (Some("all"), None) => s.all = true,
                (Some("save"), None) => s.save = true,
                (Some("-debug"), None) => {}
                (Some("help"), None) => return Ok(Err(ScanEnd::Help)),
                (Some("version"), None) => return Ok(Err(ScanEnd::Version)),
                (Some("file"), Some(v)) => set_file(&mut s, v)?,
                (Some("file"), None) if i + 1 < args.len() => {
                    i += 1;
                    let v = args[i].clone();
                    set_file(&mut s, &v)?;
                }
                _ => setting = true,
            }
        } else if arg.len() > 1 && arg.starts_with('-') {
            let chars: Vec<char> = arg[1..].chars().collect();
            let mut k = 0usize;
            while k < chars.len() {
                match chars[k] {
                    'a' => s.all = true,
                    'g' => s.save = true,
                    'F' => {
                        let rest: String = chars[k + 1..].iter().collect();
                        if !rest.is_empty() {
                            set_file(&mut s, &rest)?;
                        } else if i + 1 < args.len() {
                            i += 1;
                            let v = args[i].clone();
                            set_file(&mut s, &v)?;
                        } else {
                            setting = true;
                        }
                        break;
                    }
                    _ => {
                        setting = true;
                        break;
                    }
                }
                k += 1;
            }
        } else {
            setting = true;
        }
        if setting {
            if arg != "-drain" && arg != "drain" {
                s.noargs = false;
            }
            s.settings.push(arg.clone());
        }
        i += 1;
    }
    Ok(Ok(s))
}

/// Mutable state of one settings pass (stty.c's file-scope statics).
struct Pass {
    require_set_attr: bool,
    last_ibaud: Option<u32>,
    last_obaud: Option<u32>,
}

/// stty.c `check_argument`: the operand after setting `k`.
fn operand_after<'a>(settings: &'a [String], k: usize, name: &str) -> Result<&'a str, Die> {
    settings
        .get(k + 1)
        .map(String::as_str)
        .ok_or_else(|| usage_die(format!("missing argument to {}", quote(name))))
}

/// stty.c `apply_settings`. With `dev == None` this is the checking pass
/// (validation only, no device interaction).
fn apply_settings(
    settings: &[String],
    t: &mut Termios,
    pass: &mut Pass,
    mut dev: Option<&mut dyn Device>,
    device_name: &str,
    max_col: usize,
    out: &mut String,
) -> Result<(), Die> {
    let checking = dev.is_none();
    let mut k = 0usize;
    while k < settings.len() {
        let full = settings[k].as_str();
        let (arg, reversed) = match full.strip_prefix('-') {
            Some(rest) => (rest, true),
            None => (full, false),
        };
        if arg == "drain" {
            k += 1;
            continue;
        }
        let mut matched = false;
        if let Some(info) = MODE_INFO.iter().find(|m| m.name == arg) {
            matched = set_mode(info, reversed, t);
            pass.require_set_attr = true;
        }
        if !matched && reversed {
            return Err(usage_die(format!("invalid argument {}", quote(full))));
        }
        if !matched {
            if let Some(info) = CONTROL_INFO.iter().find(|c| c.name == arg) {
                let value = operand_after(settings, k, arg)?;
                set_control_char(info, value, t)?;
                pass.require_set_attr = true;
                k += 2;
                continue;
            }
            match arg {
                "ispeed" | "ospeed" => {
                    let value = operand_after(settings, k, arg)?;
                    let Some(baud) = string_to_baud(value) else {
                        return Err(usage_die(format!("invalid {arg} {}", quote(value))));
                    };
                    if arg == "ispeed" {
                        pass.last_ibaud = Some(baud);
                        t.set_ispeed(baud);
                    } else {
                        pass.last_obaud = Some(baud);
                        t.set_ospeed(baud);
                    }
                    if !checking {
                        pass.require_set_attr = true;
                    }
                    k += 2;
                    continue;
                }
                "rows" | "cols" | "columns" => {
                    let value = operand_after(settings, k, arg)?;
                    if let Some(d) = dev.as_deref_mut() {
                        let n = integer_arg(value, i32::MAX as u64)? as u16;
                        let (mut rows, mut cols) = match d.size() {
                            Ok(rc) => rc,
                            Err(SizeError::Unsupported) => (0, 0),
                            Err(SizeError::Failed(reason)) => {
                                return Err(die(format!(
                                    "{}: {reason}",
                                    fsutil::quotef(device_name)
                                )));
                            }
                        };
                        if arg == "rows" {
                            rows = n;
                        } else {
                            cols = n;
                        }
                        d.set_size(rows, cols).map_err(|reason| {
                            die(format!("{}: {reason}", fsutil::quotef(device_name)))
                        })?;
                    }
                    k += 2;
                    continue;
                }
                "size" => {
                    if let Some(d) = dev.as_deref_mut() {
                        let mut w = Wrap::new(max_col);
                        display_window_size(false, d.size(), device_name, &mut w)?;
                        out.push_str(&w.out);
                    }
                }
                "line" => {
                    let value = operand_after(settings, k, arg)?;
                    let v = integer_arg(value, u64::MAX)?;
                    t.line = v as u8;
                    pass.require_set_attr = true;
                    k += 2;
                    continue;
                }
                "speed" => {
                    if !checking {
                        let mut w = Wrap::new(max_col);
                        display_speed(t, false, &mut w);
                        out.push_str(&w.out);
                    }
                }
                _ => {
                    if let Some(baud) = string_to_baud(arg) {
                        pass.last_ibaud = Some(baud);
                        pass.last_obaud = Some(baud);
                        t.set_ispeed(baud);
                        t.set_ospeed(baud);
                        if !checking {
                            pass.require_set_attr = true;
                        }
                    } else if recover_mode(arg, t) {
                        pass.require_set_attr = true;
                    } else {
                        return Err(usage_die(format!("invalid argument {}", quote(arg))));
                    }
                }
            }
        }
        k += 1;
    }
    if checking {
        // check_speed: asymmetric speeds are not representable.
        if let (Some(i), Some(o)) = (pass.last_ibaud, pass.last_obaud) {
            if t.ispeed() != i || t.ospeed() != o {
                return Err(die(format!(
                    "asymmetric input ({}), output ({}) speeds not supported",
                    baud_to_value(i),
                    baud_to_value(o)
                )));
            }
        }
    }
    Ok(())
}

/// Opens the device: stdin when `None`, the `-F` operand otherwise; the
/// error is the strerror-style reason.
type DeviceOpener<'a> = dyn FnMut(Option<&str>) -> Result<Box<dyn Device>, String> + 'a;

/// Context the real console backend supplies on top of the device.
struct Host<'a> {
    open: &'a mut DeviceOpener<'a>,
    stdout_cols: Option<u16>,
}

fn run(args: &[String], io: &mut Io, ctx: &Ctx, host: &mut Host<'_>) -> Result<u32, Die> {
    let scan = match scan_options(args)? {
        Ok(scan) => scan,
        Err(ScanEnd::Help) => {
            let _ = write!(io.stdout, "{HELP}");
            return Ok(0);
        }
        Err(ScanEnd::Version) => {
            let _ = write!(
                io.stdout,
                "{}",
                gnuhelp::coreutils_version("stty", "David MacKenzie")
            );
            return Ok(0);
        }
    };
    if scan.all && scan.save {
        return Err(die(
            "the options for verbose and stty-readable output styles are\nmutually exclusive"
                .to_string(),
        ));
    }
    if !scan.noargs && (scan.all || scan.save) {
        return Err(die(
            "when specifying an output style, modes may not be set".to_string()
        ));
    }
    let device_name = scan
        .file
        .clone()
        .unwrap_or_else(|| "standard input".to_string());
    let max_col = screen_columns(ctx, host.stdout_cols);

    if !scan.noargs && !scan.all && !scan.save {
        let mut check = Termios::ZERO;
        let mut pass = Pass {
            require_set_attr: false,
            last_ibaud: None,
            last_obaud: None,
        };
        let mut sink = String::new();
        apply_settings(
            &scan.settings,
            &mut check,
            &mut pass,
            None,
            &device_name,
            max_col,
            &mut sink,
        )?;
    }

    let mut dev = (host.open)(scan.file.as_deref())
        .map_err(|reason| die(format!("{}: {reason}", fsutil::quotef(&device_name))))?;
    let mut mode = dev
        .get()
        .map_err(|reason| die(format!("{}: {reason}", fsutil::quotef(&device_name))))?;

    if scan.all || scan.save || scan.noargs {
        let mut w = Wrap::new(max_col);
        if scan.save {
            w.out = display_recoverable(&mode);
        } else if scan.all {
            let size = dev.size();
            display_all(&mode, size, &device_name, &mut w)?;
        } else {
            display_changed(&mode, &mut w);
        }
        let _ = io.stdout.write_all(w.out.as_bytes());
        return Ok(0);
    }

    let mut pass = Pass {
        require_set_attr: false,
        last_ibaud: None,
        last_obaud: None,
    };
    let mut out = String::new();
    let result = apply_settings(
        &scan.settings,
        &mut mode,
        &mut pass,
        Some(dev.as_mut()),
        &device_name,
        max_col,
        &mut out,
    );
    let _ = io.stdout.write_all(out.as_bytes());
    result?;

    if pass.require_set_attr {
        dev.set(&mode)
            .map_err(|reason| die(format!("{}: {reason}", fsutil::quotef(&device_name))))?;
        let new_mode = dev
            .get()
            .map_err(|reason| die(format!("{}: {reason}", fsutil::quotef(&device_name))))?;
        if new_mode != mode {
            return Err(die(format!(
                "{}: unable to perform all requested operations",
                fsutil::quotef(&device_name)
            )));
        }
    }
    Ok(0)
}

fn finish(result: Result<u32, Die>, io: &mut Io) -> CmdResult {
    match result {
        Ok(rc) => Ok(rc),
        Err(d) => {
            let _ = writeln!(io.stderr, "stty: {}", d.msg);
            if d.try_help {
                let _ = writeln!(io.stderr, "Try 'stty --help' for more information.");
            }
            Ok(1)
        }
    }
}

pub fn stty_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut open = |file: Option<&str>| console::open(ctx, file);
    let mut host = Host {
        open: &mut open,
        stdout_cols: console::stdout_columns(),
    };
    let result = run(&args, io, ctx, &mut host);
    finish(result, io)
}

// ---------------------------------------------------------------------------
// Windows console backend.
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod console {
    use super::{Device, SizeError, Termios, ECHO, IBAUD0, ICANON, ISIG};
    use crate::fsutil;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use winux_core::Ctx;

    const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    const ENABLE_LINE_INPUT: u32 = 0x0002;
    const ENABLE_ECHO_INPUT: u32 = 0x0004;

    const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    const OPEN_EXISTING: u32 = 3;
    const INVALID_HANDLE: isize = -1;

    /// Console alias store: per-console, lives as long as the console.
    const STORE_EXE: &str = "winuxcmd-stty";
    const STORE_KEY: &str = "termios";

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        max_window: Coord,
    }

    // Other modules declare these kernel32 entry points with pointer-typed
    // handles; the ABI is identical, so the redeclaration lint is noise.
    #[allow(clashing_extern_declarations)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(n: u32) -> isize;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const u8,
            disposition: u32,
            flags: u32,
            template: isize,
        ) -> isize;
        fn CloseHandle(h: isize) -> i32;
        fn GetConsoleMode(h: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: isize, mode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(h: isize, info: *mut ScreenBufferInfo) -> i32;
        fn SetConsoleScreenBufferSize(h: isize, size: Coord) -> i32;
        fn SetConsoleWindowInfo(h: isize, absolute: i32, window: *const SmallRect) -> i32;
        fn AddConsoleAliasW(source: *const u16, target: *const u16, exe: *const u16) -> i32;
        fn GetConsoleAliasW(source: *mut u16, target: *mut u16, len: u32, exe: *mut u16) -> u32;
        fn GetLastError() -> u32;
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn last_error_reason() -> String {
        crate::fs_win::win32_reason(unsafe { GetLastError() }).to_string()
    }

    struct Handle {
        raw: isize,
        owned: bool,
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            if self.owned && self.raw != 0 && self.raw != INVALID_HANDLE {
                unsafe {
                    CloseHandle(self.raw);
                }
            }
        }
    }

    fn open_raw(path: &str) -> Result<Handle, u32> {
        let w = wide(path);
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if h == INVALID_HANDLE || h == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(Handle {
                raw: h,
                owned: true,
            })
        }
    }

    fn console_mode(h: isize) -> Option<u32> {
        let mut mode = 0u32;
        (unsafe { GetConsoleMode(h, &mut mode) } != 0).then_some(mode)
    }

    fn screen_info(h: isize) -> Option<ScreenBufferInfo> {
        let mut info = ScreenBufferInfo::default();
        (unsafe { GetConsoleScreenBufferInfo(h, &mut info) } != 0).then_some(info)
    }

    /// The width of the stdout console window, when stdout is one.
    pub fn stdout_columns() -> Option<u16> {
        let h = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        let info = screen_info(h)?;
        Some((info.window.right - info.window.left + 1).max(0) as u16)
    }

    fn store_load() -> Option<Termios> {
        let mut key = wide(STORE_KEY);
        let mut exe = wide(STORE_EXE);
        let mut buf = vec![0u16; 1024];
        let n = unsafe {
            GetConsoleAliasW(
                key.as_mut_ptr(),
                buf.as_mut_ptr(),
                (buf.len() * 2) as u32,
                exe.as_mut_ptr(),
            )
        };
        if n == 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..end]);
        let (line, rest) = text.split_once(';')?;
        let mut t = Termios::sane_console();
        if !super::recover_mode(rest, &mut t) {
            return None;
        }
        t.line = line.parse().ok()?;
        Some(t)
    }

    fn store_save(t: &Termios) -> bool {
        let g = super::display_recoverable(t);
        let text = format!("{};{}", t.line, g.trim_end());
        let (key, value, exe) = (wide(STORE_KEY), wide(&text), wide(STORE_EXE));
        unsafe { AddConsoleAliasW(key.as_ptr(), value.as_ptr(), exe.as_ptr()) != 0 }
    }

    pub struct Console {
        input: Handle,
        /// `Some(reason)` when the operand opened but is not a terminal
        /// (GNU: open succeeds, tcgetattr fails with ENOTTY).
        not_tty: bool,
    }

    const ENOTTY: &str = "Inappropriate ioctl for device";

    impl Console {
        fn output(&self) -> Option<Handle> {
            open_raw("CONOUT$").ok()
        }
    }

    impl Device for Console {
        fn get(&mut self) -> Result<Termios, String> {
            if self.not_tty {
                return Err(ENOTTY.to_string());
            }
            let mode = console_mode(self.input.raw).ok_or_else(|| ENOTTY.to_string())?;
            let mut t = store_load().unwrap_or_else(Termios::sane_console);
            let line_mode = mode & ENABLE_LINE_INPUT != 0;
            t.lflag &= !(ISIG | ICANON);
            if mode & ENABLE_PROCESSED_INPUT != 0 {
                t.lflag |= ISIG;
            }
            if line_mode {
                t.lflag |= ICANON;
                // The console echoes only in line mode; outside it the
                // remembered echo setting stands.
                t.lflag &= !ECHO;
                if mode & ENABLE_ECHO_INPUT != 0 {
                    t.lflag |= ECHO;
                }
            }
            Ok(t)
        }

        fn set(&mut self, t: &Termios) -> Result<(), String> {
            if self.not_tty {
                return Err(ENOTTY.to_string());
            }
            let cur = console_mode(self.input.raw).ok_or_else(|| ENOTTY.to_string())?;
            let mut mode = cur & !(ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT);
            if t.lflag & ISIG != 0 {
                mode |= ENABLE_PROCESSED_INPUT;
            }
            if t.lflag & ICANON != 0 {
                mode |= ENABLE_LINE_INPUT;
                if t.lflag & ECHO != 0 {
                    mode |= ENABLE_ECHO_INPUT;
                }
            }
            if mode != cur && unsafe { SetConsoleMode(self.input.raw, mode) } == 0 {
                return Err(last_error_reason());
            }
            // glibc tcsetattr never hands IBAUD0 to the device.
            let mut stored = *t;
            stored.iflag &= !IBAUD0;
            store_save(&stored);
            Ok(())
        }

        fn size(&mut self) -> Result<(u16, u16), SizeError> {
            if self.not_tty {
                return Err(SizeError::Failed(ENOTTY.to_string()));
            }
            let out = self.output().ok_or(SizeError::Unsupported)?;
            let info = screen_info(out.raw).ok_or(SizeError::Unsupported)?;
            let rows = (info.window.bottom - info.window.top + 1).max(0) as u16;
            let cols = (info.window.right - info.window.left + 1).max(0) as u16;
            Ok((rows, cols))
        }

        fn set_size(&mut self, rows: u16, cols: u16) -> Result<(), String> {
            let out = self.output().ok_or_else(|| ENOTTY.to_string())?;
            let info = screen_info(out.raw).ok_or_else(|| ENOTTY.to_string())?;
            let (rows, cols) = (rows as i32, cols as i32);
            if rows < 1 || cols < 1 || rows > i16::MAX as i32 || cols > i16::MAX as i32 {
                return Err("Invalid argument".to_string());
            }
            // Grow the buffer first so the window always fits inside it.
            let buffer = Coord {
                x: info.size.x.max(cols as i16),
                y: info.size.y.max(rows as i16),
            };
            if (buffer.x, buffer.y) != (info.size.x, info.size.y)
                && unsafe { SetConsoleScreenBufferSize(out.raw, buffer) } == 0
            {
                return Err(last_error_reason());
            }
            let left = (info.window.left as i32).min(buffer.x as i32 - cols).max(0);
            let top = (info.window.top as i32).min(buffer.y as i32 - rows).max(0);
            let window = SmallRect {
                left: left as i16,
                top: top as i16,
                right: (left + cols - 1) as i16,
                bottom: (top + rows - 1) as i16,
            };
            if unsafe { SetConsoleWindowInfo(out.raw, 1, &window) } == 0 {
                return Err(last_error_reason());
            }
            Ok(())
        }
    }

    /// Open the device: stdin, or the `-F` operand. Console device names
    /// (`CON`, `CONIN$`, `/dev/tty`) reach the console input buffer; a
    /// directory opens but is not a terminal, like GNU's O_RDONLY open.
    pub fn open(ctx: &Ctx, file: Option<&str>) -> Result<Box<dyn Device>, String> {
        let Some(file) = file else {
            let raw = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
            return Ok(Box::new(Console {
                input: Handle { raw, owned: false },
                not_tty: false,
            }));
        };
        let lower = file.to_ascii_lowercase();
        let path = if matches!(
            lower.as_str(),
            "con" | "conin$" | "/dev/tty" | "/dev/console"
        ) {
            "CONIN$".to_string()
        } else {
            let resolved = fsutil::resolve(ctx, file);
            match std::fs::metadata(&resolved) {
                Ok(m) if m.is_dir() => {
                    return Ok(Box::new(Console {
                        input: Handle {
                            raw: INVALID_HANDLE,
                            owned: false,
                        },
                        not_tty: true,
                    }));
                }
                Ok(_) => resolved.to_string_lossy().into_owned(),
                Err(e) => return Err(fsutil::reason(&e).to_string()),
            }
        };
        match open_raw(&path) {
            Ok(input) => Ok(Box::new(Console {
                input,
                not_tty: false,
            })),
            Err(code) => Err(crate::fs_win::win32_reason(code).to_string()),
        }
    }
}

#[cfg(not(windows))]
mod console {
    use super::Device;
    use winux_core::Ctx;

    pub fn stdout_columns() -> Option<u16> {
        None
    }

    pub fn open(_ctx: &Ctx, _file: Option<&str>) -> Result<Box<dyn Device>, String> {
        Err("Inappropriate ioctl for device".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    /// The WSL oracle's fresh pty (`script` with no parent terminal).
    fn pty_default() -> Termios {
        let mut t = Termios::ZERO;
        assert!(recover_mode(
            "500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0",
            &mut t
        ));
        t
    }

    fn all_text(t: &Termios, size: (u16, u16), cols: usize) -> String {
        let mut w = Wrap::new(cols);
        display_all(t, Ok(size), "standard input", &mut w).unwrap();
        w.out
    }

    fn changed_text(t: &Termios, cols: usize) -> String {
        let mut w = Wrap::new(cols);
        display_changed(t, &mut w);
        w.out
    }

    fn applied(t: &Termios, settings: &[&str]) -> Termios {
        let mut t = *t;
        let mut pass = Pass {
            require_set_attr: false,
            last_ibaud: None,
            last_obaud: None,
        };
        let s: Vec<String> = settings.iter().map(|s| s.to_string()).collect();
        let mut dev = MemDevice::new(t);
        let mut out = String::new();
        let dev_ref: &mut dyn Device = &mut dev;
        if apply_settings(
            &s,
            &mut t,
            &mut pass,
            Some(dev_ref),
            "standard input",
            80,
            &mut out,
        )
        .is_err()
        {
            panic!("apply failed: {settings:?}");
        }
        t
    }

    const PTY_ALL_80: &str = "\
speed 38400 baud; rows 0; columns 0; line = 0;
intr = ^C; quit = ^\\; erase = ^?; kill = ^U; eof = ^D; eol = <undef>;
eol2 = <undef>; swtch = <undef>; start = ^Q; stop = ^S; susp = ^Z; rprnt = ^R;
werase = ^W; lnext = ^V; discard = ^O; min = 1; time = 0;
-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts
-ignbrk -brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr icrnl ixon -ixoff
-iuclc -ixany -imaxbel -iutf8
opost -olcuc -ocrnl onlcr -onocr -onlret -ofill -ofdel nl0 cr0 tab0 bs0 vt0 ff0
isig icanon iexten echo echoe echok -echonl -noflsh -xcase -tostop -echoprt
echoctl echoke -flusho -extproc
";

    #[test]
    fn recoverable_matches_gnu_format() {
        // #1985 item 1: no line field, no trailing speeds, VSTART 0x11,
        // disabled slots 0 — the WSL oracle's own -g string round-trips.
        let t = pty_default();
        assert_eq!(
            display_recoverable(&t),
            "500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0\n"
        );
        assert_eq!(
            display_recoverable(&Termios::sane_console()),
            "2502:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0\n"
        );
        let mut bad = Termios::ZERO;
        assert!(!recover_mode("500:5", &mut bad));
        assert!(!recover_mode(
            "500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:100",
            &mut bad
        ));
        assert!(!recover_mode(
            "500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0",
            &mut bad
        ));
    }

    #[test]
    fn all_listing_matches_the_oracle() {
        // #1985 item 2: the full GNU template, speed line first.
        assert_eq!(all_text(&pty_default(), (0, 0), 80), PTY_ALL_80);
        let raw = applied(&pty_default(), &["raw"]);
        assert_eq!(
            display_recoverable(&raw),
            "0:4:bf:8a38:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0\n"
        );
        let raw_all = all_text(&raw, (0, 0), 80);
        assert!(raw_all.contains(
            "-ignbrk -brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr -icrnl -ixon -ixoff\n"
        ));
        assert!(raw_all.contains(
            "\n-isig -icanon iexten echo echoe echok -echonl -noflsh -xcase -tostop -echoprt\n"
        ));
    }

    #[test]
    fn all_listing_wraps_at_the_screen_width() {
        let t40 = all_text(&pty_default(), (0, 0), 40);
        assert_eq!(
            t40,
            "speed 38400 baud; rows 0; columns 0;\nline = 0;\nintr = ^C; quit = ^\\; erase = ^?;\n\
             kill = ^U; eof = ^D; eol = <undef>;\neol2 = <undef>; swtch = <undef>;\n\
             start = ^Q; stop = ^S; susp = ^Z;\nrprnt = ^R; werase = ^W; lnext = ^V;\n\
             discard = ^O; min = 1; time = 0;\n-parenb -parodd -cmspar cs8 -hupcl\n\
             -cstopb cread -clocal -crtscts\n-ignbrk -brkint -ignpar -parmrk -inpck\n\
             -istrip -inlcr -igncr icrnl ixon -ixoff\n-iuclc -ixany -imaxbel -iutf8\n\
             opost -olcuc -ocrnl onlcr -onocr -onlret\n-ofill -ofdel nl0 cr0 tab0 bs0 vt0 ff0\n\
             isig icanon iexten echo echoe echok\n-echonl -noflsh -xcase -tostop -echoprt\n\
             echoctl echoke -flusho -extproc\n"
        );
        let t50 = all_text(&pty_default(), (0, 50), 50);
        assert!(t50.starts_with(
            "speed 38400 baud; rows 0; columns 50; line = 0;\n\
             intr = ^C; quit = ^\\; erase = ^?; kill = ^U;\n\
             eof = ^D; eol = <undef>; eol2 = <undef>;\n"
        ));
        assert!(t50.ends_with("-noflsh -xcase -tostop -echoprt echoctl echoke\n-flusho -extproc\n"));
    }

    #[test]
    fn noargs_shows_only_deviations_from_sane() {
        // #1985 item 3: two lines on the oracle's pty, unlike -a.
        assert_eq!(
            changed_text(&pty_default(), 80),
            "speed 38400 baud; line = 0;\n-brkint -imaxbel\n"
        );
        assert_eq!(
            changed_text(&Termios::sane_console(), 80),
            "speed 38400 baud; line = 0;\n"
        );
        let raw = applied(&pty_default(), &["raw"]);
        assert_eq!(
            changed_text(&raw, 80),
            "speed 38400 baud; line = 0;\nmin = 1; time = 0;\n-brkint -icrnl -imaxbel\n-opost\n-isig -icanon\n"
        );
        let cooked = applied(&raw, &["cooked"]);
        assert_eq!(
            display_recoverable(&cooked),
            "526:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0\n"
        );
        assert_eq!(
            changed_text(&cooked, 80),
            "speed 38400 baud; line = 0;\n-imaxbel\n"
        );
        let ctl = applied(&pty_default(), &["intr", "^X", "eof", "undef"]);
        assert_eq!(
            changed_text(&ctl, 80),
            "speed 38400 baud; line = 0;\nintr = ^X; eof = <undef>;\n-brkint -imaxbel\n"
        );
        let mt = applied(&pty_default(), &["min", "5", "time", "3"]);
        assert_eq!(
            changed_text(&mt, 80),
            "speed 38400 baud; line = 0;\n-brkint -imaxbel\n"
        );
        let mt = applied(&mt, &["-icanon"]);
        assert_eq!(
            changed_text(&mt, 80),
            "speed 38400 baud; line = 0;\nmin = 5; time = 3;\n-brkint -imaxbel\n-icanon\n"
        );
        let flush = applied(&pty_default(), &["flush", "^X"]);
        assert_eq!(
            changed_text(&flush, 80),
            "speed 38400 baud; line = 0;\ndiscard = ^X;\n-brkint -imaxbel\n"
        );
        let slow = applied(&pty_default(), &["9600"]);
        assert_eq!(
            changed_text(&slow, 80),
            "speed 9600 baud; line = 0;\n-brkint -imaxbel\n"
        );
        assert!(display_recoverable(&slow).starts_with("500:5:bd:8a3b:"));
        let line = applied(&pty_default(), &["line", "3"]);
        assert_eq!(
            changed_text(&line, 80),
            "speed 38400 baud; line = 3;\n-brkint -imaxbel\n"
        );
    }

    #[test]
    fn control_characters_render_like_cat_v() {
        let t = applied(
            &pty_default(),
            &[
                "intr", "0x81", "quit", "0xa0", "erase", "0xff", "kill", "0x7f", "eof", "200",
            ],
        );
        assert!(all_text(&t, (0, 0), 80).contains(
            "intr = M-^A; quit = M- ; erase = M-^?; kill = ^?; eof = M-H; eol = <undef>;\n"
        ));
        let sane = applied(&pty_default(), &["sane"]);
        assert_eq!(sane, Termios::sane_console());
        let e = applied(&pty_default(), &["-echo"]);
        assert_eq!(e.lflag, 0x8a33);
    }

    /// In-memory terminal: stores whatever is set, like a pty.
    struct MemDevice {
        t: Termios,
        size: (u16, u16),
        /// lflag bits the "device" cannot hold (forced back on read).
        sticky: u32,
    }

    impl MemDevice {
        fn new(t: Termios) -> Self {
            MemDevice {
                t,
                size: (24, 80),
                sticky: 0,
            }
        }
    }

    impl Device for MemDevice {
        fn get(&mut self) -> Result<Termios, String> {
            let mut t = self.t;
            t.lflag |= self.sticky;
            Ok(t)
        }
        fn set(&mut self, t: &Termios) -> Result<(), String> {
            self.t = *t;
            self.t.iflag &= !IBAUD0;
            Ok(())
        }
        fn size(&mut self) -> Result<(u16, u16), SizeError> {
            Ok(self.size)
        }
        fn set_size(&mut self, rows: u16, cols: u16) -> Result<(), String> {
            self.size = (rows, cols);
            Ok(())
        }
    }

    enum Fake {
        Tty(Termios, u32),
        NotTty,
        Missing,
    }

    fn run_fake(
        args: &[&str],
        fake: Fake,
        env: &[(&str, &str)],
    ) -> (u32, String, String, Option<Termios>) {
        let mut sc = ScratchCtx::new("stty-fake");
        for (k, v) in env {
            sc.env.set(k, v);
        }
        let ctx = sc.ctx();
        let shared = std::rc::Rc::new(std::cell::RefCell::new(None::<Termios>));
        let seen = shared.clone();
        let mut open = move |_file: Option<&str>| -> Result<Box<dyn Device>, String> {
            match &fake {
                Fake::Tty(t, sticky) => {
                    let dev = Recorder {
                        inner: MemDevice {
                            t: *t,
                            size: (24, 80),
                            sticky: *sticky,
                        },
                        seen: seen.clone(),
                    };
                    Ok(Box::new(dev))
                }
                Fake::NotTty => Ok(Box::new(NotTty)),
                Fake::Missing => Err("No such file or directory".to_string()),
            }
        };
        let mut host = Host {
            open: &mut open,
            stdout_cols: None,
        };
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut io = MemIo::new("");
        let result = {
            let mut sio = io.split();
            run(&args, &mut sio, &ctx, &mut host)
        };
        let rc = {
            let mut sio = io.split();
            finish(result, &mut sio).unwrap()
        };
        let last = *shared.borrow();
        (rc, io.out(), io.err(), last)
    }

    struct Recorder {
        inner: MemDevice,
        seen: std::rc::Rc<std::cell::RefCell<Option<Termios>>>,
    }

    impl Device for Recorder {
        fn get(&mut self) -> Result<Termios, String> {
            self.inner.get()
        }
        fn set(&mut self, t: &Termios) -> Result<(), String> {
            *self.seen.borrow_mut() = Some(*t);
            self.inner.set(t)
        }
        fn size(&mut self) -> Result<(u16, u16), SizeError> {
            self.inner.size()
        }
        fn set_size(&mut self, rows: u16, cols: u16) -> Result<(), String> {
            self.inner.set_size(rows, cols)
        }
    }

    struct NotTty;

    impl Device for NotTty {
        fn get(&mut self) -> Result<Termios, String> {
            Err("Inappropriate ioctl for device".to_string())
        }
        fn set(&mut self, _t: &Termios) -> Result<(), String> {
            Err("Inappropriate ioctl for device".to_string())
        }
        fn size(&mut self) -> Result<(u16, u16), SizeError> {
            Err(SizeError::Failed(
                "Inappropriate ioctl for device".to_string(),
            ))
        }
        fn set_size(&mut self, _r: u16, _c: u16) -> Result<(), String> {
            Err("Inappropriate ioctl for device".to_string())
        }
    }

    #[test]
    fn display_entry_points() {
        let (rc, out, _, _) = run_fake(&["-g"], Fake::Tty(pty_default(), 0), &[]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:"));
        let (rc, out, _, _) =
            run_fake(&["--al"], Fake::Tty(pty_default(), 0), &[("COLUMNS", "80")]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("speed 38400 baud; rows 24; columns 80; line = 0;\n"));
        let (rc, out, _, _) = run_fake(&[], Fake::Tty(pty_default(), 0), &[]);
        assert_eq!(rc, 0);
        assert_eq!(out, "speed 38400 baud; line = 0;\n-brkint -imaxbel\n");
        // `--` ends the scan before any setting: still the display path.
        let (rc, out, _, set) = run_fake(&["--", "-echo"], Fake::Tty(pty_default(), 0), &[]);
        assert_eq!(rc, 0);
        assert_eq!(out, "speed 38400 baud; line = 0;\n-brkint -imaxbel\n");
        assert!(set.is_none());
        let (rc, out, _, _) = run_fake(&["size"], Fake::Tty(pty_default(), 0), &[]);
        assert_eq!((rc, out.as_str()), (0, "24 80\n"));
        let (rc, out, _, _) = run_fake(&["9600", "speed"], Fake::Tty(pty_default(), 0), &[]);
        assert_eq!((rc, out.as_str()), (0, "9600\n"));
    }

    #[test]
    fn settings_reach_the_device_and_are_visible() {
        // #1985 item 5: -echo lands in lflag; rows/cols land in the size.
        let (rc, _, err, set) = run_fake(&["-echo"], Fake::Tty(pty_default(), 0), &[]);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(set.unwrap().lflag, 0x8a33);
        let (rc, out, err, _) = run_fake(
            &["rows", "24", "cols", "100", "size"],
            Fake::Tty(pty_default(), 0),
            &[],
        );
        assert_eq!(rc, 0, "{err}");
        assert_eq!(out, "24 100\n");
    }

    #[test]
    fn partial_failure_is_reported() {
        // A device that cannot clear echo: GNU's post-tcsetattr compare.
        let (rc, _, err, _) = run_fake(&["-echo"], Fake::Tty(pty_default(), ECHO), &[]);
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "stty: 'standard input': unable to perform all requested operations\n"
        );
        let (rc, _, err, _) = run_fake(&["ispeed", "0"], Fake::Tty(pty_default(), 0), &[]);
        assert_eq!(rc, 1, "glibc never stores IBAUD0");
        assert!(err.ends_with("unable to perform all requested operations\n"));
    }

    #[test]
    fn device_diagnostics_quote_like_quotef() {
        // #1985 items 6/7.
        let (rc, _, err, _) = run_fake(&[], Fake::NotTty, &[]);
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "stty: 'standard input': Inappropriate ioctl for device\n"
        );
        let (rc, _, err, _) = run_fake(&["-F", "tmp", "-g"], Fake::NotTty, &[]);
        assert_eq!(rc, 1);
        assert_eq!(err, "stty: tmp: Inappropriate ioctl for device\n");
        let (rc, _, err, _) = run_fake(&["--file=nope"], Fake::Missing, &[]);
        assert_eq!(rc, 1);
        assert_eq!(err, "stty: nope: No such file or directory\n");
        // Settings are validated before the device is opened.
        let (rc, _, err, _) = run_fake(&["foo"], Fake::NotTty, &[]);
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "stty: invalid argument 'foo'\nTry 'stty --help' for more information.\n"
        );
        let (rc, _, err, _) = run_fake(&["echo"], Fake::NotTty, &[]);
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "stty: 'standard input': Inappropriate ioctl for device\n"
        );
    }

    #[test]
    fn argument_errors_match_gnu() {
        let cases: &[(&[&str], &str)] = &[
            (&["-foo"], "stty: invalid argument '-foo'\nTry 'stty --help' for more information.\n"),
            (&["-cs8"], "stty: invalid argument '-cs8'\nTry 'stty --help' for more information.\n"),
            (&["rows"], "stty: missing argument to 'rows'\nTry 'stty --help' for more information.\n"),
            (&["-rows", "5"], "stty: invalid argument '-rows'\nTry 'stty --help' for more information.\n"),
            (&["min", "300"], "stty: invalid integer argument: '300': Numerical result out of range\n"),
            (&["intr"], "stty: missing argument to 'intr'\nTry 'stty --help' for more information.\n"),
            (&["intr", "abc"], "stty: invalid integer argument: 'abc'\n"),
            (&["ispeed", "x"], "stty: invalid ispeed 'x'\nTry 'stty --help' for more information.\n"),
            (&["ospeed", "9600", "ispeed", "38400"], "stty: asymmetric input (38400), output (9600) speeds not supported\n"),
            (&["12345"], "stty: invalid argument '12345'\nTry 'stty --help' for more information.\n"),
            (&["-a", "-g"], "stty: the options for verbose and stty-readable output styles are\nmutually exclusive\n"),
            (&["-ag"], "stty: the options for verbose and stty-readable output styles are\nmutually exclusive\n"),
            (&["-a", "echo"], "stty: when specifying an output style, modes may not be set\n"),
            (&["-g", "size"], "stty: when specifying an output style, modes may not be set\n"),
            (&["--bogus"], "stty: invalid argument '--bogus'\nTry 'stty --help' for more information.\n"),
            (&["-F"], "stty: invalid argument '-F'\nTry 'stty --help' for more information.\n"),
            (&["-F", "a", "-F", "b"], "stty: only one device may be specified\n"),
            (&["0:0:0"], "stty: invalid argument '0:0:0'\nTry 'stty --help' for more information.\n"),
            (&["line", "abc"], "stty: invalid integer argument: 'abc'\n"),
            (&["-line", "5"], "stty: invalid argument '-line'\nTry 'stty --help' for more information.\n"),
            (&["cols"], "stty: missing argument to 'cols'\nTry 'stty --help' for more information.\n"),
            (&["-h"], "stty: invalid argument '-h'\nTry 'stty --help' for more information.\n"),
            (&["echo", "--", "x"], "stty: invalid argument '--'\nTry 'stty --help' for more information.\n"),
        ];
        for (args, want) in cases {
            let (rc, out, err, _) = run_fake(args, Fake::NotTty, &[]);
            assert_eq!(rc, 1, "{args:?}");
            assert_eq!(out, "", "{args:?}");
            assert_eq!(&err, want, "{args:?}");
        }
        // Accepted spellings fall through to the (non-tty) device.
        for args in [
            &["cs8"][..],
            &["rows", "abc"],
            &["min", "255"],
            &["intr", "^C"],
            &["9600"],
            &["--sa"],
            &["---debug"],
            &["drain"],
            &["-drain", "echo"],
            &["columns", "80"],
            &["500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0"],
        ] {
            let (rc, _, err, _) = run_fake(args, Fake::NotTty, &[]);
            assert_eq!(rc, 1, "{args:?}");
            assert_eq!(err, "stty: 'standard input': Inappropriate ioctl for device\n", "{args:?}");
        }
    }

    #[test]
    fn help_and_version_are_gnus() {
        // #1985 item 9: the command owns --help/--version.
        let (rc, out, _, _) = run_fake(&["--help", "echo"], Fake::NotTty, &[]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("Usage: stty [-F DEVICE | --file=DEVICE] [SETTING]...\n"));
        assert!(out.ends_with("or available locally via: info '(coreutils) stty invocation'\n"));
        let (rc, out, _, _) = run_fake(&["--vers"], Fake::NotTty, &[]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("stty (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by David MacKenzie.\n"));
    }

    #[test]
    fn integer_arguments_follow_xnumtoumax() {
        assert_eq!(integer_arg("24", 100).ok(), Some(24));
        assert_eq!(integer_arg("0x10", 100).ok(), Some(16));
        assert_eq!(integer_arg("010", 100).ok(), Some(8));
        assert_eq!(integer_arg("0", 100).ok(), Some(0));
        assert_eq!(integer_arg("1b", 1000).ok(), Some(512));
        assert!(integer_arg("-1", 100).is_err());
        assert!(integer_arg("5x", 100).is_err());
        assert!(integer_arg("", 100).is_err());
    }
}
