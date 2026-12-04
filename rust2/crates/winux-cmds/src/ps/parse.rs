//! procps-ng 4.0.4 `ps` option parser (parser.c), personality setup
//! (global.c), sort/format digestion (sortformat.c) and the selection-bit
//! table (select.c select_bits_setup).
//!
//! The parser is the upstream one: SysV (`-ef`), BSD (`aux`) and GNU
//! (`--sort`) options mix freely; trailing operands are PIDs, `-PGRP`s and
//! `+SID`s; when a first, SysV-preferring pass fails, the whole command
//! line is re-parsed with BSD semantics (so `ps -aux` works) and only a
//! second failure is reported, as `error: <first error>` plus the usage.
//!
//! WinuxCmd extension: `-W`/`--windows` (niubash#993 S5) selects every
//! process and, without an explicit format, prints the Cygwin/Git-Bash
//! listing face.

use super::format::{
    self, do_one_spec, fmt_add_after, fmt_delete, format_parse, long_sort_parse, short_sort_parse,
    verify_short_sort, FmtNode, SfArg, SfCode, SortNode, CF_PRINT_EVERY_TIME, OUTBUF_SIZE,
};

// selection list types (common.h SEL_*)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelKind {
    Ruid,
    Euid,
    Rgid,
    Egid,
    Pgrp,
    Pid,
    PidQuick,
    Ppid,
    Tty,
    Sess,
    Comm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelVal {
    Num(u32),
    Cmd(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelNode {
    pub kind: SelKind,
    pub items: Vec<SelVal>,
}

// thread_flags (common.h TF_*)
pub const TF_B_H: u32 = 0x0001;
pub const TF_B_M: u32 = 0x0002;
pub const TF_U_M: u32 = 0x0004;
pub const TF_U_T: u32 = 0x0008;
pub const TF_U_L: u32 = 0x0010;
pub const TF_SHOW_PROC: u32 = 0x0100;
pub const TF_SHOW_TASK: u32 = 0x0200;
pub const TF_SHOW_BOTH: u32 = 0x0400;
pub const TF_LOOSE_TASKS: u32 = 0x0800;
pub const TF_NO_SORT: u32 = 0x1000;
pub const TF_MUST_USE: u32 = 0x4000;

// personality flags (common.h PER_*)
const PER_BSD_H: u32 = 0x0002;
const PER_BSD_M: u32 = 0x0004;
const PER_IRIX_L: u32 = 0x0008;
const PER_FORCE_BSD: u32 = 0x0010;
const PER_GOOD_O: u32 = 0x0020;
const PER_OLD_M: u32 = 0x0040;
const PER_NO_DEFAULT_G: u32 = 0x0080;
const PER_ZAP_ADDR: u32 = 0x0100;
const PER_SANE_USER: u32 = 0x0200;
const PER_HPUX_X: u32 = 0x0400;
const PER_SVR4_X: u32 = 0x0800;

// simple selections (SS_*)
pub const SS_B_X: u32 = 0x01;
pub const SS_B_G: u32 = 0x02;
pub const SS_U_D: u32 = 0x04;
pub const SS_U_A: u32 = 0x08;
pub const SS_B_A: u32 = 0x10;

// format flags (FF_*)
const FF_UF: u32 = 0x0001;
const FF_UJ: u32 = 0x0002;
const FF_UL: u32 = 0x0004;
const FF_BJ: u32 = 0x0008;
const FF_BL: u32 = 0x0010;
const FF_BS: u32 = 0x0020;
const FF_BU: u32 = 0x0040;
const FF_BV: u32 = 0x0080;
const FF_LX: u32 = 0x0100;
const FF_LM: u32 = 0x0200;
const FF_FC: u32 = 0x0400;

// format modifiers (FM_*)
const FM_C: u32 = 0x0001;
const FM_J: u32 = 0x0002;
const FM_Y: u32 = 0x0004;
const FM_P: u32 = 0x0010;
const FM_M: u32 = 0x0020;
const FM_F: u32 = 0x0080;

pub const HEAD_SINGLE: u8 = 0;
pub const HEAD_NONE: u8 = 1;
pub const HEAD_MULTI: u8 = 2;

/// Name resolution the parser needs (getpwnam/getgrnam/tty device lookup),
/// injected so the parser stays pure.
pub struct Resolver<'a> {
    pub user: &'a dyn Fn(&str) -> Option<u32>,
    pub group: &'a dyn Fn(&str) -> Option<u32>,
    pub tty: &'a dyn Fn(&str) -> Option<u32>,
}

/// Everything the output stage needs.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub all_processes: bool,
    pub bsd_c: bool,
    pub bsd_e: bool,
    pub forest_type: u8,
    pub format_list: Vec<FmtNode>,
    pub header_type: u8,
    pub lstart_format: Option<String>,
    pub negate: bool,
    pub running_only: bool,
    pub screen_cols: usize,
    pub screen_rows: usize,
    pub selection: Vec<SelNode>,
    pub simple_select: u32,
    pub select_bits: u32,
    pub sort_list: Vec<SortNode>,
    pub thread_flags: u32,
    pub unix_f: bool,
    pub user_is_number: bool,
    pub wchan_is_number: bool,
    pub signal_names: bool,
    pub windows_listing: bool,
    /// `-W` without a format option: print the Cygwin listing face.
    pub cygwin_face: bool,
}

/// Help sections (help.c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Simple,
    List,
    Output,
    Threads,
    Misc,
    All,
    Default,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Run(Box<PlanBox>),
    Help(Section),
    Version,
    ListFormats,
    Info(String),
    /// `error: <msg>` + usage on stderr, exit 1.
    Error(String),
    /// A bare message on stderr, exit 1 (arg_check_conflicts).
    Conflict(String),
}

/// `Plan` plus the non-fatal warnings parsing produced.
#[derive(Clone, Debug, Default)]
pub struct PlanBox {
    pub plan: Plan,
    pub warnings: Vec<String>,
}

impl PartialEq for PlanBox {
    fn eq(&self, other: &Self) -> bool {
        self.warnings == other.warnings
    }
}

#[derive(Clone)]
struct St {
    all_processes: bool,
    bsd_c: bool,
    bsd_e: bool,
    forest_type: u8,
    format_flags: u32,
    format_modifiers: u32,
    header_type: u8,
    lstart_format: Option<String>,
    negate: bool,
    running_only: bool,
    prefer_bsd_defaults: bool,
    screen_cols: usize,
    screen_rows: usize,
    selection: Vec<SelNode>,
    simple_select: u32,
    thread_flags: u32,
    unix_f: bool,
    user_is_number: bool,
    wchan_is_number: bool,
    signal_names: bool,
    sf_list: Vec<SfArg>,
    have_gnu_sort: bool,
    w_count: u32,
    windows_listing: bool,
    personality: u32,
    bsd_j: &'static str,
    bsd_l: &'static str,
    bsd_s: &'static str,
    bsd_u: &'static str,
    bsd_v: &'static str,
    sysv_f: Option<&'static str>,
    sysv_fl: Option<&'static str>,
    sysv_j: Option<&'static str>,
    sysv_l: Option<&'static str>,
    format_list: Vec<FmtNode>,
    sort_list: Vec<SortNode>,
    select_bits: u32,
    warnings: Vec<String>,
}

/// Inputs from the environment (global.c set_screen_size/set_personality).
pub struct Env<'a> {
    pub get: &'a dyn Fn(&str) -> Option<String>,
    pub stdout_is_tty: bool,
}

fn strtol_base0(s: &str) -> Option<i64> {
    let (neg, digits) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let v = strtoul_digits(digits)?;
    let v = i64::try_from(v).ok()?;
    Some(if neg { -v } else { v })
}

/// Digits of a base-0 strtoul (0x hex, 0 octal, decimal); None unless the
/// whole text is consumed.
fn strtoul_digits(s: &str) -> Option<u64> {
    let (radix, body) = if let Some(r) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        (16, r)
    } else if s.len() > 1 && s.starts_with('0') {
        (8, &s[1..])
    } else {
        (10, s)
    };
    if body.is_empty() {
        return if radix == 8 { Some(0) } else { None };
    }
    let mut v: u64 = 0;
    for c in body.chars() {
        let d = c.to_digit(radix)? as u64;
        v = v.saturating_mul(radix as u64).saturating_add(d);
    }
    Some(v)
}

/// strtoul(str, &endp, 0) with *endp == '\0' required: leading blanks and
/// a sign are accepted like the C library ("-1" wraps to ULONG_MAX).
fn strtoul_full(s: &str) -> Option<u64> {
    let t = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (neg, digits) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let v = strtoul_digits(digits)?;
    Some(if neg { v.wrapping_neg() } else { v })
}

fn parse_pid(s: &str) -> Result<u32, &'static str> {
    let Some(n) = strtoul_full(s) else {
        return Err("process ID list syntax error");
    };
    if !(1..=0x7fff_ffff).contains(&n) {
        return Err("process ID out of range");
    }
    Ok(n as u32)
}

impl St {
    fn new(env: &Env) -> St {
        let mut st = St {
            all_processes: false,
            bsd_c: false,
            bsd_e: false,
            forest_type: 0,
            format_flags: 0,
            format_modifiers: 0,
            header_type: HEAD_SINGLE,
            lstart_format: None,
            negate: false,
            running_only: false,
            prefer_bsd_defaults: false,
            screen_cols: 80,
            screen_rows: 24,
            selection: Vec::new(),
            simple_select: 0,
            thread_flags: 0,
            unix_f: false,
            user_is_number: false,
            wchan_is_number: false,
            signal_names: false,
            sf_list: Vec::new(),
            have_gnu_sort: false,
            w_count: 0,
            windows_listing: false,
            personality: 0,
            bsd_j: "OL_j",
            bsd_l: "OL_l",
            bsd_s: "OL_s",
            bsd_u: "OL_u",
            bsd_v: "OL_v",
            sysv_f: None,
            sysv_fl: None,
            sysv_j: None,
            sysv_l: None,
            format_list: Vec::new(),
            sort_list: Vec::new(),
            select_bits: 0,
            warnings: Vec::new(),
        };
        st.set_screen_size(env);
        st.set_personality(env);
        st
    }

    /// global.c set_screen_size(): no terminal size is known to the
    /// library (its stdout is a buffer the host drains), so a non-tty
    /// stdout means the unlimited width, then COLUMNS/LINES override.
    fn set_screen_size(&mut self, env: &Env) {
        self.screen_cols = 80;
        self.screen_rows = 24;
        if !env.stdout_is_tty {
            self.screen_cols = OUTBUF_SIZE;
        }
        let parse = |name: &str| -> Option<usize> {
            let v = (env.get)(name)?;
            if v.is_empty() {
                return None;
            }
            let t = strtol_base0(&v)?;
            if t > 0 && (t as usize) < OUTBUF_SIZE {
                Some(t as usize)
            } else {
                None
            }
        };
        if let Some(c) = parse("COLUMNS") {
            self.screen_cols = c;
        }
        if let Some(r) = parse("LINES") {
            self.screen_rows = r;
        }
        if self.screen_cols < 9 || self.screen_rows < 2 {
            self.warnings.push(format!(
                "your {}x{} screen size is bogus. expect trouble",
                self.screen_cols, self.screen_rows
            ));
        }
    }

    /// global.c set_personality(): PS_PERSONALITY, then CMD_ENV;
    /// I_WANT_A_BROKEN_PS forces "old". An unknown name keeps the defaults.
    fn set_personality(&mut self, env: &Env) {
        let mut name = (env.get)("PS_PERSONALITY").filter(|s| !s.is_empty());
        if name.is_none() {
            name = (env.get)("CMD_ENV").filter(|s| !s.is_empty());
        }
        let mut name = name.unwrap_or_else(|| "unknown".into());
        if (env.get)("I_WANT_A_BROKEN_PS").is_some() {
            name = "old".into();
        }
        if name.len() > 15 {
            return;
        }
        match name.to_ascii_lowercase().as_str() {
            "bsd" => {
                self.personality = PER_FORCE_BSD | PER_BSD_H | PER_BSD_M;
                self.prefer_bsd_defaults = true;
                self.bsd_j = "FB_j";
                self.bsd_l = "FB_l";
                self.bsd_u = "FB_u";
                self.bsd_v = "FB_v";
            }
            "old" => {
                self.personality = PER_FORCE_BSD | PER_OLD_M;
                self.prefer_bsd_defaults = true;
            }
            "debian" | "gnu" => {
                self.personality = PER_GOOD_O | PER_OLD_M;
                self.prefer_bsd_defaults = true;
                self.sysv_f = Some("RD_f");
                self.sysv_j = Some("RD_j");
                self.sysv_l = Some("RD_l");
            }
            "linux" => self.personality = PER_GOOD_O | PER_ZAP_ADDR | PER_SANE_USER,
            "aix" => {
                self.bsd_j = "FB_j";
                self.bsd_l = "FB_l";
                self.bsd_u = "FB_u";
                self.bsd_v = "FB_v";
            }
            "tru64" | "compaq" | "digital" => {
                self.personality = PER_GOOD_O | PER_BSD_H;
                self.prefer_bsd_defaults = true;
                self.sysv_f = Some("F5FMT");
                self.sysv_fl = Some("FL5FMT");
                self.sysv_j = Some("JFMT");
                self.sysv_l = Some("L5FMT");
                self.bsd_j = "JFMT";
                self.bsd_l = "LFMT";
                self.bsd_s = "SFMT";
                self.bsd_u = "UFMT";
                self.bsd_v = "VFMT";
            }
            "sunos4" => {
                self.personality = PER_NO_DEFAULT_G;
                self.prefer_bsd_defaults = true;
                self.bsd_j = "FB_j";
                self.bsd_l = "FB_l";
                self.bsd_u = "FB_u";
                self.bsd_v = "FB_v";
            }
            "irix" | "sgi" => {
                let xpg = (env.get)("_XPG").unwrap_or_default();
                let digit = xpg.chars().next().is_some_and(|c| ('1'..='9').contains(&c));
                if !digit {
                    self.personality = PER_IRIX_L;
                }
            }
            "os390" | "s390" | "390" => self.sysv_j = Some("J390"),
            "hp" | "hpux" => self.personality = PER_HPUX_X,
            "svr4" | "sysv" | "sco" => self.personality = PER_SVR4_X,
            _ => {}
        }
    }
}

/// The argv walker (parser.c globals ps_argv/thisarg/flagptr).
struct Parser<'a> {
    argv: &'a [String],
    thisarg: usize,
    force_bsd: bool,
    st: St,
    res: &'a Resolver<'a>,
}

enum Stop {
    Err(String),
    Exit(Outcome),
}

impl From<&str> for Stop {
    fn from(s: &str) -> Self {
        Stop::Err(s.to_string())
    }
}

impl From<String> for Stop {
    fn from(s: String) -> Self {
        Stop::Err(s)
    }
}

type R = Result<(), Stop>;

const ARG_GNU: u8 = 0;
const ARG_END: u8 = 1;
const ARG_PGRP: u8 = 2;
const ARG_SYSV: u8 = 3;
const ARG_PID: u8 = 4;
const ARG_BSD: u8 = 5;
const ARG_FAIL: u8 = 6;
const ARG_SESS: u8 = 7;

fn arg_type(s: &str) -> u8 {
    let b = s.as_bytes();
    let c0 = b.first().copied().unwrap_or(0);
    if c0.is_ascii_alphabetic() {
        return ARG_BSD;
    }
    if c0.is_ascii_digit() {
        return ARG_PID;
    }
    if c0 == b'+' {
        return ARG_SESS;
    }
    if c0 != b'-' {
        return ARG_FAIL;
    }
    let c1 = b.get(1).copied().unwrap_or(0);
    if c1.is_ascii_alphabetic() {
        return ARG_SYSV;
    }
    if c1.is_ascii_digit() {
        return ARG_PGRP;
    }
    if c1 != b'-' {
        return ARG_FAIL;
    }
    let c2 = b.get(2).copied().unwrap_or(0);
    if c2.is_ascii_alphabetic() {
        return ARG_GNU;
    }
    if c2 == 0 {
        return ARG_END;
    }
    ARG_FAIL
}

impl<'a> Parser<'a> {
    /// get_opt_arg(): the rest of the cluster, else the next non-empty argv.
    fn opt_arg(&mut self, rest: &str) -> Option<String> {
        if !rest.is_empty() {
            return Some(rest.to_string());
        }
        let next = self.argv.get(self.thisarg + 1)?;
        if next.is_empty() {
            return None;
        }
        self.thisarg += 1;
        Some(next.clone())
    }

    /// exclusive(x): the option must be the whole command line.
    fn exclusive(&self, x: &str) -> R {
        if self.argv.len() != 1 || self.argv[0] != x {
            return Err(Stop::Err(format!("the option is exclusive: {x}")));
        }
        Ok(())
    }

    /// parse_list(): " ,\t" separated, no empty items, no trailing separator.
    fn parse_list<F>(&mut self, arg: &str, kind: SelKind, f: F) -> R
    where
        F: Fn(&Self, &str) -> Result<SelVal, String>,
    {
        let is_sep = |c: char| matches!(c, ' ' | ',' | '\t');
        if arg.is_empty() || arg.starts_with(is_sep) || arg.ends_with(is_sep) {
            return Err("improper list".into());
        }
        let parts: Vec<&str> = arg.split(is_sep).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return Err("improper list".into());
        }
        let mut items = Vec::with_capacity(parts.len());
        for p in parts {
            items.push(f(self, p)?);
        }
        self.st.selection.insert(0, SelNode { kind, items });
        Ok(())
    }

    fn sel_pid(_: &Self, s: &str) -> Result<SelVal, String> {
        parse_pid(s).map(SelVal::Num).map_err(str::to_string)
    }

    fn sel_uid(p: &Self, s: &str) -> Result<SelVal, String> {
        let num = match strtoul_full(s) {
            Some(n) => n,
            None => match (p.res.user)(s) {
                Some(u) => u64::from(u),
                None => {
                    if !p.st.negate {
                        return Err("user name does not exist".into());
                    }
                    u64::from(u32::MAX)
                }
            },
        };
        if !p.st.negate && num > 0xffff_fffe {
            return Err("user ID out of range".into());
        }
        Ok(SelVal::Num(num as u32))
    }

    fn sel_gid(p: &Self, s: &str) -> Result<SelVal, String> {
        let num = match strtoul_full(s) {
            Some(n) => n,
            None => match (p.res.group)(s) {
                Some(g) => u64::from(g),
                None => {
                    if !p.st.negate {
                        return Err("group name does not exist".into());
                    }
                    u64::from(u32::MAX)
                }
            },
        };
        if !p.st.negate && num > 0xffff_fffe {
            return Err("group ID out of range".into());
        }
        Ok(SelVal::Num(num as u32))
    }

    fn sel_cmd(_: &Self, s: &str) -> Result<SelVal, String> {
        Ok(SelVal::Cmd(s.chars().take(63).collect()))
    }

    fn sel_tty(p: &Self, s: &str) -> Result<SelVal, String> {
        match (p.res.tty)(s) {
            Some(t) => Ok(SelVal::Num(t)),
            None => Err("TTY could not be found".into()),
        }
    }

    fn defer_sf(&mut self, text: &str, code: SfCode) {
        self.st.sf_list.push(SfArg {
            text: text.to_string(),
            code,
        });
        if code == SfCode::GSort {
            self.st.have_gnu_sort = true;
        }
    }

    fn push_tty_self(&mut self, tty: u32) {
        self.st.selection.insert(
            0,
            SelNode {
                kind: SelKind::Tty,
                items: vec![SelVal::Num(tty)],
            },
        );
    }

    // ---------------------------------------------------------------- SysV
    fn parse_sysv(&mut self) -> R {
        let arg = self.argv[self.thisarg].clone();
        let chars: Vec<char> = arg.chars().collect();
        let mut i = 1;
        while i < chars.len() {
            let c = chars[i];
            let rest: String = chars[i + 1..].iter().collect();
            match c {
                'A' => self.st.all_processes = true,
                'C' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of command names must follow -C")?;
                    self.parse_list(&a, SelKind::Comm, Self::sel_cmd)?;
                    return Ok(());
                }
                'D' => {
                    // Upstream keeps scanning the cluster after an attached
                    // value (get_opt_arg does not advance flagptr), so the
                    // value's characters are then read as options.
                    let attached = !rest.is_empty();
                    let a = self.opt_arg(&rest).ok_or("date format must follow -D")?;
                    self.st.lstart_format = Some(a);
                    if !attached {
                        return Ok(());
                    }
                }
                'F' => {
                    self.st.format_modifiers |= FM_F;
                    self.st.format_flags |= FF_UF;
                    self.st.unix_f = true;
                }
                'G' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of real groups must follow -G")?;
                    self.parse_list(&a, SelKind::Rgid, Self::sel_gid)?;
                    return Ok(());
                }
                'H' => self.st.forest_type = b'u',
                'L' => self.st.thread_flags |= TF_U_L,
                'M' | 'Z' => self.st.format_modifiers |= FM_M,
                'N' => self.st.negate = true,
                'O' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("format or sort specification must follow -O")?;
                    self.defer_sf(&a, SfCode::UO);
                    return Ok(());
                }
                'P' => self.st.format_modifiers |= FM_P,
                'T' => self.st.thread_flags |= TF_U_T,
                'U' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of real users must follow -U")?;
                    self.parse_list(&a, SelKind::Ruid, Self::sel_uid)?;
                    return Ok(());
                }
                'V' => {
                    self.exclusive("-V")?;
                    return Err(Stop::Exit(Outcome::Version));
                }
                // WinuxCmd extension (niubash#993 S5): the Windows process
                // listing; upstream rejects -W. It lists every process
                // unless a selection list narrows it (want_this_proc).
                'W' => self.st.windows_listing = true,
                'a' => self.st.simple_select |= SS_U_A,
                'c' => self.st.format_modifiers |= FM_C,
                'd' => self.st.simple_select |= SS_U_D,
                'e' => self.st.all_processes = true,
                'f' => {
                    self.st.format_flags |= FF_UF;
                    self.st.unix_f = true;
                }
                'g' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of session leaders OR effective group names must follow -g")?;
                    if self.parse_list(&a, SelKind::Sess, Self::sel_pid).is_ok() {
                        return Ok(());
                    }
                    if self.parse_list(&a, SelKind::Egid, Self::sel_gid).is_ok() {
                        return Ok(());
                    }
                    return Err("list of session leaders OR effective group IDs was invalid".into());
                }
                'j' => {
                    if self.st.sysv_j.is_some() {
                        self.st.format_flags |= FF_UJ;
                    } else {
                        self.st.format_modifiers |= FM_J;
                    }
                }
                'l' => self.st.format_flags |= FF_UL,
                'm' => self.st.thread_flags |= TF_U_M,
                'o' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("format specification must follow -o")?;
                    self.defer_sf(&a, SfCode::Uo);
                    return Ok(());
                }
                'p' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of process IDs must follow -p")?;
                    self.parse_list(&a, SelKind::Pid, Self::sel_pid)?;
                    return Ok(());
                }
                'q' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("List of process IDs must follow -q.")?;
                    self.parse_list(&a, SelKind::PidQuick, Self::sel_pid)?;
                    return Ok(());
                }
                's' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of session IDs must follow -s")?;
                    self.parse_list(&a, SelKind::Sess, Self::sel_pid)?;
                    return Ok(());
                }
                't' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of terminals (pty, tty...) must follow -t")?;
                    self.parse_list(&a, SelKind::Tty, Self::sel_tty)?;
                    return Ok(());
                }
                'u' => {
                    let a = self.opt_arg(&rest).ok_or("list of users must follow -u")?;
                    self.parse_list(&a, SelKind::Euid, Self::sel_uid)?;
                    return Ok(());
                }
                'w' => self.st.w_count += 1,
                'x' => {
                    if self.st.personality & PER_SVR4_X != 0 {
                        self.st.format_modifiers |= FM_Y;
                    } else if self.st.personality & PER_HPUX_X != 0 {
                        self.st.w_count += 2;
                        self.st.unix_f = true;
                    } else {
                        return Err("must set personality to get -x option".into());
                    }
                }
                'y' => self.st.format_modifiers |= FM_Y,
                '-' => return Err("embedded '-' among SysV options makes no sense".into()),
                _ => return Err("unsupported SysV option".into()),
            }
            i += 1;
        }
        Ok(())
    }

    // ----------------------------------------------------------------- BSD
    fn parse_bsd(&mut self, self_tty: u32) -> R {
        let arg = self.argv[self.thisarg].clone();
        let chars: Vec<char> = arg.chars().collect();
        let mut i = 0;
        if chars.first() == Some(&'-') {
            if !self.force_bsd {
                return Err("cannot happen - problem #1".into());
            }
            i = 1;
        } else if self.st.personality & PER_FORCE_BSD != 0 {
            if !self.force_bsd {
                return Err("cannot happen - problem #2".into());
            }
        } else if self.force_bsd {
            return Err("second chance parse failed, not BSD or SysV".into());
        }
        while i < chars.len() {
            let c = chars[i];
            let rest: String = chars[i + 1..].iter().collect();
            match c {
                '0'..='9' => {
                    let a: String = chars[i..].iter().collect();
                    self.parse_list(&a, SelKind::Pid, Self::sel_pid)?;
                    return Ok(());
                }
                'H' => self.st.thread_flags |= TF_B_H,
                'L' => {
                    self.exclusive("L")?;
                    return Err(Stop::Exit(Outcome::ListFormats));
                }
                'M' => self.st.thread_flags |= TF_B_M,
                'O' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("format or sort specification must follow O")?;
                    self.defer_sf(&a, SfCode::BO);
                    return Ok(());
                }
                // "include dead children": Windows keeps no per-process
                // CPU totals of reaped children, so S has nothing to add.
                'S' => {}
                'T' => self.push_tty_self(self_tty),
                'U' => {
                    let a = self.opt_arg(&rest).ok_or("list of users must follow U")?;
                    self.parse_list(&a, SelKind::Euid, Self::sel_uid)?;
                    return Ok(());
                }
                'V' => {
                    self.exclusive("V")?;
                    return Err(Stop::Exit(Outcome::Version));
                }
                'W' => return Err("obsolete W option not supported (you have a /dev/drum?)".into()),
                'X' => self.st.format_flags |= FF_LX,
                'Z' => self.st.format_modifiers |= FM_M,
                'a' => self.st.simple_select |= SS_B_A,
                'c' => self.st.bsd_c = true,
                'e' => self.st.bsd_e = true,
                'f' => self.st.forest_type = b'b',
                'g' => self.st.simple_select |= SS_B_G,
                'h' => {
                    if self.st.header_type != HEAD_SINGLE {
                        return Err("only one heading option may be specified".into());
                    }
                    self.st.header_type = if self.st.personality & PER_BSD_H != 0 {
                        HEAD_MULTI
                    } else {
                        HEAD_NONE
                    };
                }
                'j' => self.st.format_flags |= FF_BJ,
                'k' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("long sort specification must follow 'k'")?;
                    self.defer_sf(&a, SfCode::GSort);
                    return Ok(());
                }
                'l' => self.st.format_flags |= FF_BL,
                'm' => {
                    if self.st.personality & PER_OLD_M != 0 {
                        self.st.format_flags |= FF_LM;
                    } else if self.st.personality & PER_BSD_M != 0 {
                        self.defer_sf("pmem", SfCode::Bm);
                    } else {
                        self.st.thread_flags |= TF_B_M;
                    }
                }
                'n' => {
                    self.st.wchan_is_number = true;
                    self.st.user_is_number = true;
                }
                'o' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("format specification must follow o")?;
                    self.defer_sf(&a, SfCode::Bo);
                    return Ok(());
                }
                'p' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("list of process IDs must follow p")?;
                    self.parse_list(&a, SelKind::Pid, Self::sel_pid)?;
                    return Ok(());
                }
                'q' => {
                    let a = self
                        .opt_arg(&rest)
                        .ok_or("List of process IDs must follow q.")?;
                    self.parse_list(&a, SelKind::PidQuick, Self::sel_pid)?;
                    return Ok(());
                }
                'r' => self.st.running_only = true,
                's' => self.st.format_flags |= FF_BS,
                't' => {
                    match self.opt_arg(&rest) {
                        None => self.push_tty_self(self_tty),
                        Some(a) => self.parse_list(&a, SelKind::Tty, Self::sel_tty)?,
                    }
                    return Ok(());
                }
                'u' => self.st.format_flags |= FF_BU,
                'v' => self.st.format_flags |= FF_BV,
                'w' => self.st.w_count += 1,
                'x' => self.st.simple_select |= SS_B_X,
                '-' => return Err("embedded '-' among BSD options makes no sense".into()),
                _ => return Err("unsupported option (BSD syntax)".into()),
            }
            i += 1;
        }
        Ok(())
    }

    // ----------------------------------------------------------------- GNU
    /// grab_gnu_arg(): after ':' or '=', else the next non-empty argv.
    fn gnu_arg(&mut self, tail: &str) -> Option<String> {
        if let Some(v) = tail.strip_prefix('=').or_else(|| tail.strip_prefix(':')) {
            return if v.is_empty() {
                None
            } else {
                Some(v.to_string())
            };
        }
        if !tail.is_empty() {
            return None;
        }
        let next = self.argv.get(self.thisarg + 1)?;
        if next.is_empty() {
            return None;
        }
        self.thisarg += 1;
        Some(next.clone())
    }

    fn parse_gnu(&mut self) -> R {
        let arg = self.argv[self.thisarg].clone();
        let s = &arg[2..];
        let sl = s.find([':', '=']).unwrap_or(s.len());
        if sl > 15 {
            return Err("unknown gnu long option".into());
        }
        let name = &s[..sl];
        let tail = &s[sl..];
        let no_arg = |what: &str| -> R {
            if tail.is_empty() {
                Ok(())
            } else {
                Err(Stop::Err(format!(
                    "option --{what} does not take an argument"
                )))
            }
        };
        match name {
            "Group" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("list of real groups must follow --Group")?;
                self.parse_list(&a, SelKind::Rgid, Self::sel_gid)
            }
            "User" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("list of real users must follow --User")?;
                self.parse_list(&a, SelKind::Ruid, Self::sel_uid)
            }
            "cols" | "width" | "columns" => {
                if let Some(a) = self.gnu_arg(tail) {
                    if let Some(t) = strtol_base0(&a) {
                        if t > 0 && t < 2_000_000_000 {
                            self.st.screen_cols = t as usize;
                            return Ok(());
                        }
                    }
                }
                Err("number of columns must follow --cols, --width, or --columns".into())
            }
            "cumulative" => {
                // Accepted like S: no dead-children CPU totals on Windows.
                no_arg("cumulative")?;
                Ok(())
            }
            "date-format" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("date format must follow --date-format")?;
                self.st.lstart_format = Some(a);
                Ok(())
            }
            "deselect" => {
                no_arg("deselect")?;
                self.st.negate = true;
                Ok(())
            }
            "no-header" | "no-headers" | "no-heading" | "no-headings" | "noheader"
            | "noheaders" | "noheading" | "noheadings" => {
                no_arg("no-heading")?;
                if self.st.header_type != HEAD_SINGLE {
                    return Err("only one heading option may be specified".into());
                }
                self.st.header_type = HEAD_NONE;
                Ok(())
            }
            "header" | "headers" | "heading" | "headings" => {
                no_arg("heading")?;
                if self.st.header_type != HEAD_SINGLE {
                    return Err("only one heading option may be specified".into());
                }
                self.st.header_type = HEAD_MULTI;
                Ok(())
            }
            "forest" => {
                no_arg("forest")?;
                self.st.forest_type = b'g';
                Ok(())
            }
            "format" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("format specification must follow --format")?;
                self.defer_sf(&a, SfCode::GFormat);
                Ok(())
            }
            "group" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("list of effective groups must follow --group")?;
                self.parse_list(&a, SelKind::Egid, Self::sel_gid)
            }
            "help" => {
                let a = self.gnu_arg(tail);
                Err(Stop::Exit(Outcome::Help(help_section(a.as_deref()))))
            }
            "info" => {
                self.exclusive("--info")?;
                Err(Stop::Exit(Outcome::Info(String::new())))
            }
            "pid" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("list of process IDs must follow --pid")?;
                self.parse_list(&a, SelKind::Pid, Self::sel_pid)
            }
            "quick-pid" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("List of process IDs must follow --quick-pid.")?;
                self.parse_list(&a, SelKind::PidQuick, Self::sel_pid)
            }
            "ppid" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("list of process IDs must follow --ppid")?;
                self.parse_list(&a, SelKind::Ppid, Self::sel_pid)
            }
            "rows" | "lines" => {
                if let Some(a) = self.gnu_arg(tail) {
                    if let Some(t) = strtol_base0(&a) {
                        if t > 0 && t < 2_000_000_000 {
                            self.st.screen_rows = t as usize;
                            return Ok(());
                        }
                    }
                }
                Err("number of rows must follow --rows or --lines".into())
            }
            "sid" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("some sid thing(s) must follow --sid")?;
                self.parse_list(&a, SelKind::Sess, Self::sel_pid)
            }
            "signames" => {
                self.st.signal_names = true;
                Ok(())
            }
            "sort" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("long sort specification must follow --sort")?;
                self.defer_sf(&a, SfCode::GSort);
                Ok(())
            }
            "tty" => {
                let a = self.gnu_arg(tail).ok_or("list of ttys must follow --tty")?;
                self.parse_list(&a, SelKind::Tty, Self::sel_tty)
            }
            "user" => {
                let a = self
                    .gnu_arg(tail)
                    .ok_or("list of effective users must follow --user")?;
                self.parse_list(&a, SelKind::Euid, Self::sel_uid)
            }
            "version" => {
                self.exclusive("--version")?;
                Err(Stop::Exit(Outcome::Version))
            }
            "context" => {
                self.st.format_flags |= FF_FC;
                Ok(())
            }
            // WinuxCmd extension (niubash#993 S5), see -W.
            "windows" => {
                no_arg("windows")?;
                self.st.windows_listing = true;
                Ok(())
            }
            _ => Err("unknown gnu long option".into()),
        }
    }

    /// parse_trailing_pids(): a run of PID, -PGRP or +SID operands.
    ///
    /// procps parses options with getopt, which permutes them around
    /// operands, so `ps 1234 --no-headers` still sees the long option.
    /// Consume only the contiguous PID run and let `parse_all` handle the
    /// following tokens; treating them all as PIDs failed with "process ID
    /// list syntax error" (ps_bsd_pid_operand).
    fn parse_trailing(&mut self) -> R {
        let mut pids = Vec::new();
        let mut pgrps = Vec::new();
        let mut sids = Vec::new();
        let start = self.thisarg;
        while self.thisarg < self.argv.len() {
            let data = &self.argv[self.thisarg];
            match arg_type(data) {
                ARG_PID => pids.push(SelVal::Num(parse_pid(data)?)),
                ARG_PGRP => pgrps.push(SelVal::Num(parse_pid(&data[1..])?)),
                ARG_SESS => sids.push(SelVal::Num(parse_pid(&data[1..])?)),
                _ => break,
            }
            self.thisarg += 1;
        }
        if self.thisarg > start {
            // parse_all increments once after the call.
            self.thisarg -= 1;
        }
        if !pids.is_empty() {
            self.st.selection.insert(
                0,
                SelNode {
                    kind: SelKind::Pid,
                    items: pids,
                },
            );
        }
        if !pgrps.is_empty() {
            self.st.selection.insert(
                0,
                SelNode {
                    kind: SelKind::Pgrp,
                    items: pgrps,
                },
            );
        }
        if !sids.is_empty() {
            self.st.selection.insert(
                0,
                SelNode {
                    kind: SelKind::Sess,
                    items: sids,
                },
            );
        }
        Ok(())
    }

    fn parse_all(&mut self, self_tty: u32) -> R {
        self.thisarg = 0;
        while self.thisarg < self.argv.len() {
            let at = arg_type(&self.argv[self.thisarg]);
            match at {
                ARG_GNU => self.parse_gnu()?,
                ARG_SYSV if !self.force_bsd => self.parse_sysv()?,
                // parser.c jumps into the middle of the SysV case for a BSD
                // argument: on the forced second pass without the bsd
                // personality that is "way bad" (so `ps aux -x` fails).
                ARG_BSD if self.force_bsd && self.st.personality & PER_FORCE_BSD == 0 => {
                    return Err("way bad".into());
                }
                ARG_SYSV | ARG_BSD => {
                    self.st.prefer_bsd_defaults = true;
                    self.parse_bsd(self_tty)?
                }
                ARG_PGRP | ARG_SESS | ARG_PID => {
                    self.st.prefer_bsd_defaults = true;
                    self.parse_trailing()?
                }
                _ => return Err("garbage option".into()),
            }
            self.thisarg += 1;
        }
        Ok(())
    }

    fn thread_option_check(&mut self) -> R {
        let tf = &mut self.st.thread_flags;
        if *tf == 0 {
            *tf = TF_SHOW_PROC;
            return Ok(());
        }
        if self.st.forest_type != 0 {
            return Err("thread display conflicts with forest display".into());
        }
        if *tf & TF_B_H != 0 && *tf & (TF_B_M | TF_U_M) != 0 {
            return Err("thread flags conflict; can't use H with m or -m".into());
        }
        if *tf & TF_B_M != 0 && *tf & TF_U_M != 0 {
            return Err("thread flags conflict; can't use both m and -m".into());
        }
        if *tf & TF_U_L != 0 && *tf & TF_U_T != 0 {
            return Err("thread flags conflict; can't use both -L and -T".into());
        }
        if *tf & TF_B_H != 0 {
            *tf |= TF_SHOW_PROC | TF_LOOSE_TASKS;
        }
        if *tf & (TF_B_M | TF_U_M) != 0 {
            *tf |= TF_SHOW_PROC | TF_SHOW_TASK | TF_SHOW_BOTH;
        }
        if *tf & (TF_U_T | TF_U_L) != 0 {
            if *tf & (TF_B_M | TF_U_M | TF_B_H) != 0 {
                *tf |= TF_MUST_USE;
            } else {
                *tf |= TF_SHOW_TASK;
            }
        }
        Ok(())
    }

    /// select_bits_setup().
    fn select_bits_setup(&mut self) -> R {
        let st = &mut self.st;
        if st.simple_select == 0 && !st.prefer_bsd_defaults {
            st.select_bits = 0xaa00;
            return Ok(());
        }
        let switch_val = if st.personality & PER_NO_DEFAULT_G == 0
            && st.simple_select & (SS_U_A | SS_U_D) == 0
        {
            st.simple_select | SS_B_G
        } else {
            st.simple_select
        };
        st.select_bits = match switch_val {
            v if v == SS_U_A | SS_U_D => 0x3f3f,
            SS_U_A => 0x0303,
            SS_U_D => 0x3333,
            0 => 0x0202,
            SS_B_A => 0x0303,
            SS_B_X => 0x2222,
            v if v == SS_B_X | SS_B_A => 0x3333,
            SS_B_G => 0x0a0a,
            v if v == SS_B_G | SS_B_A => 0x0f0f,
            v if v == SS_B_G | SS_B_X => 0xaaaa,
            v if v == SS_B_G | SS_B_X | SS_B_A => {
                st.all_processes = true;
                st.simple_select = 0;
                st.select_bits
            }
            _ => return Err("process selection options conflict".into()),
        };
        Ok(())
    }

    fn choose_dimensions(&mut self) {
        if self.st.w_count > 0 && self.st.screen_cols < 132 {
            self.st.screen_cols = 132;
        }
        if self.st.w_count > 1 {
            self.st.screen_cols = OUTBUF_SIZE;
        }
    }
}

fn help_section(word: Option<&str>) -> Section {
    match word {
        Some("simple") | Some("s") => Section::Simple,
        Some("list") | Some("l") => Section::List,
        Some("output") | Some("o") => Section::Output,
        Some("threads") | Some("t") => Section::Threads,
        Some("misc") | Some("m") => Section::Misc,
        Some("all") | Some("a") => Section::All,
        _ => Section::Default,
    }
}

// ------------------------------------------------- sortformat.c digestion

/// defer_sf_option()'s Unix98 check is advisory upstream (the return value
/// is ignored), so only the -o/-O/o/O/--sort bookkeeping matters here.
fn process_sf_options(st: &mut St, env: &Env) -> Result<(), String> {
    let mut already_sort = false;
    let mut already_format = false;
    let mut fmt_by_arg: Vec<Vec<FmtNode>> = Vec::new();
    let mut sort_by_arg: Vec<Vec<SortNode>> = Vec::new();
    for sf in st.sf_list.clone() {
        let mut f: Vec<FmtNode> = Vec::new();
        let mut srt: Vec<SortNode> = Vec::new();
        match sf.code {
            SfCode::Bo | SfCode::GFormat | SfCode::Uo => {
                f = format_parse(&sf.text)?;
                already_format = true;
            }
            SfCode::UO => {
                if already_format {
                    return Err("option -O can not follow other format options".into());
                }
                f = format_parse(&sf.text)?;
                already_format = true;
                o_wrap(&mut f, 'u');
            }
            SfCode::BO => {
                let err = if st.have_gnu_sort || already_sort {
                    Err("multiple sort options".to_string())
                } else {
                    verify_short_sort(&sf.text, st.forest_type != 0)
                };
                match err {
                    Ok(()) => {
                        srt = short_sort_parse(&sf.text)?;
                        already_sort = true;
                    }
                    Err(e) => {
                        if already_format {
                            return Err("option O is neither first format nor sort order".into());
                        }
                        match format_parse(&sf.text) {
                            Ok(mut nodes) => {
                                already_format = true;
                                o_wrap(&mut nodes, 'b');
                                f = nodes;
                            }
                            Err(_) => return Err(e),
                        }
                    }
                }
            }
            SfCode::GSort | SfCode::Bm => {
                if already_sort {
                    return Err("multiple sort options".into());
                }
                srt = long_sort_parse(&sf.text)?;
                already_sort = true;
            }
        }
        fmt_by_arg.push(f);
        sort_by_arg.push(srt);
    }
    st.format_list = fmt_by_arg.into_iter().flatten().collect();
    // sort_list: the later option's keys are applied first upstream, i.e.
    // the earlier option is more significant; within one option, its
    // first key is the most significant.
    st.sort_list = sort_by_arg.into_iter().flatten().collect();

    if !st.sort_list.is_empty() && st.thread_flags & TF_NO_SORT != 0 {
        return Err("tell <procps@freelists.org> what you expected".into());
    }

    if st.format_flags == 0 && st.format_modifiers == 0 && st.format_list.is_empty() {
        if let Some(tmp) = (env.get)("PS_FORMAT").filter(|s| !s.is_empty()) {
            if st.thread_flags & TF_MUST_USE != 0 {
                return Err(
                    "tell <procps@freelists.org> what you want (-L/-T, -m/m/H, and $PS_FORMAT)"
                        .into(),
                );
            }
            match format_parse(&tmp) {
                Ok(nodes) => {
                    st.format_list = nodes;
                    return Ok(());
                }
                Err(e) => st
                    .warnings
                    .push(format!("warning: $PS_FORMAT ignored. ({e})")),
            }
        }
    }

    if !st.format_list.is_empty() {
        if st.format_flags != 0 {
            return Err("conflicting format options".into());
        }
        if st.format_modifiers != 0 {
            return Err("can not use output modifiers with user-defined output".into());
        }
        if st.thread_flags & TF_MUST_USE != 0 {
            return Err("-L/-T with H/m/-m and -o/-O/o/O is nonsense".into());
        }
        return Ok(());
    }

    let spec: Option<&str> = match st.format_flags {
        0 => None,
        v if v == FF_UF | FF_UL => st.sysv_fl,
        FF_UF => st.sysv_f,
        FF_UL => st.sysv_l,
        FF_UJ => st.sysv_j,
        v if v == FF_UJ | FF_UL => Some("RD_lj"),
        v if v == FF_UJ | FF_UF => Some("RD_fj"),
        FF_BJ => Some(st.bsd_j),
        FF_BL => Some(st.bsd_l),
        FF_BS => Some(st.bsd_s),
        FF_BU => Some(st.bsd_u),
        FF_BV => Some(st.bsd_v),
        FF_LX => Some("OL_X"),
        FF_LM => Some("OL_m"),
        FF_FC => Some("FLASK_context"),
        _ => return Err("conflicting format options".into()),
    };
    match spec {
        None => return generate_sysv_list(st),
        Some(sp) => st.format_list = do_one_spec(sp, None).unwrap_or_default(),
    }

    if st.format_modifiers & FM_J != 0 {
        let pg = do_one_spec("pgid", None).unwrap_or_default();
        if !fmt_add_after(&mut st.format_list, "PPID", pg.clone())
            && !fmt_add_after(&mut st.format_list, "PID", pg)
        {
            return Err("internal error: no PID or PPID for -j option".into());
        }
        let sid = do_one_spec("sid", None).unwrap_or_default();
        if !fmt_add_after(&mut st.format_list, "PGID", sid) {
            return Err("lost my PGID".into());
        }
    }
    if st.format_modifiers & FM_Y != 0 {
        fmt_delete(&mut st.format_list, "F");
        let rss = do_one_spec("rss", None).unwrap_or_default();
        if fmt_add_after(&mut st.format_list, "ADDR", rss) {
            fmt_delete(&mut st.format_list, "ADDR");
        }
    }
    if st.format_modifiers & FM_C != 0 {
        for h in ["%CPU", "CPU", "CP", "C", "NI"] {
            fmt_delete(&mut st.format_list, h);
        }
        let class = do_one_spec("class", None).unwrap_or_default();
        if !fmt_add_after(&mut st.format_list, "PRI", class) {
            return Err("internal error: no PRI for -c option".into());
        }
        fmt_delete(&mut st.format_list, "PRI");
        let pri = do_one_spec("pri", None).unwrap_or_default();
        if !fmt_add_after(&mut st.format_list, "CLS", pri) {
            return Err("lost my CLS".into());
        }
    }
    if st.thread_flags & TF_U_T != 0 {
        let spid = do_one_spec("spid", None).unwrap_or_default();
        if !fmt_add_after(&mut st.format_list, "PID", spid) && st.thread_flags & TF_MUST_USE != 0 {
            return Err("-T with H/-m/m but no PID for SPID to follow".into());
        }
    }
    if st.thread_flags & TF_U_L != 0 {
        let lwp = do_one_spec("lwp", None).unwrap_or_default();
        let mut done = false;
        for after in ["SID", "SESS", "PGID", "PGRP", "PPID", "PID"] {
            if fmt_add_after(&mut st.format_list, after, lwp.clone()) {
                done = true;
                break;
            }
        }
        if !done && st.thread_flags & TF_MUST_USE != 0 {
            return Err("-L with H/-m/m but no PID/PGID/SID/SESS for NLWP to follow".into());
        }
        let nlwp = do_one_spec("nlwp", None).unwrap_or_default();
        fmt_add_after(&mut st.format_list, "%CPU", nlwp);
    }
    if st.format_modifiers & FM_M != 0 {
        let mut label = do_one_spec("label", None).unwrap_or_default();
        label.append(&mut st.format_list);
        st.format_list = label;
    }
    if st.personality & PER_ZAP_ADDR != 0 && st.format_flags & FF_UL != 0 {
        let p = do_one_spec("sgi_p", None).unwrap_or_default();
        if fmt_add_after(&mut st.format_list, "ADDR", p) {
            fmt_delete(&mut st.format_list, "ADDR");
        }
    }
    if st.personality & PER_SANE_USER != 0 && st.format_flags & FF_UF != 0 {
        let u = do_one_spec("user", None).unwrap_or_default();
        if fmt_add_after(&mut st.format_list, "UID", u) {
            fmt_delete(&mut st.format_list, "UID");
        }
    }
    Ok(())
}

/// O_wrap(): -O/O user columns go between "pid" and the default trailer.
fn o_wrap(list: &mut Vec<FmtNode>, otype: char) {
    let trailer = if otype == 'b' { "END_BSD" } else { "END_SYS5" };
    let mut out = do_one_spec("pid", None).unwrap_or_default();
    out.append(list);
    out.extend(do_one_spec(trailer, None).unwrap_or_default());
    *list = out;
}

/// generate_sysv_list(): the default SysV/BSD column sets.
fn generate_sysv_list(st: &mut St) -> Result<(), String> {
    let ff = st.format_flags;
    let fm = st.format_modifiers;
    if fm & FM_Y != 0 && ff & FF_UL == 0 {
        return Err("modifier -y without format -l makes no sense".into());
    }
    // upstream PUSHes onto the list head; collect then reverse.
    let mut push: Vec<&str> = Vec::new();
    let mut fillers: Vec<usize> = Vec::new();
    if st.prefer_bsd_defaults {
        push.push(if ff != 0 { "cmd" } else { "args" });
        push.push("bsdtime");
        if ff & FF_UL == 0 {
            push.push("stat");
        }
    } else {
        push.push(if ff & FF_UF != 0 { "cmd" } else { "ucmd" });
        push.push("time");
    }
    push.push("tname");
    if ff & FF_UF != 0 {
        push.push("stime");
    }
    if fm & FM_F != 0 {
        if fm & FM_P == 0 {
            push.push("psr");
        }
        if !(ff & FF_UL != 0 && fm & FM_Y != 0) {
            push.push("rss");
        }
    }
    if ff & FF_UL != 0 {
        push.push("wchan");
    }
    if ff & FF_UL != 0 && fm & FM_Y == 0 && st.personality & PER_IRIX_L != 0 {
        push.push("sgi_rss");
        fillers.push(push.len());
        push.push(":");
    }
    if fm & FM_F != 0 || ff & FF_UL != 0 {
        push.push("sz");
    }
    if ff & FF_UL != 0 {
        if fm & FM_Y != 0 {
            push.push("rss");
        } else if st.personality & (PER_ZAP_ADDR | PER_IRIX_L) != 0 {
            push.push("sgi_p");
        } else {
            push.push("addr_1");
        }
    }
    if fm & FM_C != 0 {
        push.push("pri");
        push.push("class");
    } else if ff & FF_UL != 0 {
        push.push("ni");
        if st.personality & PER_IRIX_L != 0 {
            push.push("priority");
        } else {
            push.push("opri");
        }
    }
    if st.thread_flags & TF_U_L != 0 && ff & FF_UF != 0 {
        push.push("nlwp");
    }
    if ff & (FF_UF | FF_UL) != 0 && fm & FM_C == 0 {
        push.push("c");
    }
    if fm & FM_P != 0 {
        push.push("psr");
    }
    if st.thread_flags & TF_U_L != 0 {
        push.push("lwp");
    }
    if fm & FM_J != 0 {
        push.push("sid");
        push.push("pgid");
    }
    if ff & (FF_UF | FF_UL) != 0 {
        push.push("ppid");
    }
    if st.thread_flags & TF_U_T != 0 {
        push.push("spid");
    }
    push.push("pid");
    if ff & FF_UF != 0 {
        push.push(if st.personality & PER_SANE_USER != 0 {
            "user"
        } else {
            "uid_hack"
        });
    } else if ff & FF_UL != 0 {
        push.push("uid");
    }
    if ff & FF_UL != 0 {
        push.push("s");
        if fm & FM_Y == 0 {
            push.push("f");
        }
    }
    if fm & FM_M != 0 {
        push.push("label");
    }
    let mut list = Vec::new();
    for (i, spec) in push.iter().enumerate().rev() {
        if fillers.contains(&i) {
            list.push(FmtNode {
                name: (*spec).to_string(),
                kind: format::Kind::Nop,
                width: 1,
                vendor: format::AIX,
                flags: CF_PRINT_EVERY_TIME,
                filler: true,
                nop: false,
            });
        } else {
            list.extend(do_one_spec(spec, None).unwrap_or_default());
        }
    }
    st.format_list = list;
    Ok(())
}

/// display.c arg_check_conflicts().
fn arg_check_conflicts(st: &St) -> Option<String> {
    let quick = st
        .selection
        .iter()
        .filter(|n| n.kind == SelKind::PidQuick)
        .count();
    if quick > 1 {
        return Some("q/-q/--quick-pid can only be used once.".into());
    }
    if quick > 0 && st.selection.len() > quick {
        return Some("q/-q/--quick-pid cannot be combined with other selection options.".into());
    }
    if quick > 0 && st.forest_type != 0 {
        return Some("q/-q/--quick-pid cannot be used together with forest type listings.".into());
    }
    if quick > 0 && !st.sort_list.is_empty() {
        return Some("q/-q,--quick-pid cannot be used together with sort options.".into());
    }
    if quick > 0 && st.negate {
        return Some("q/-q/--quick-pid cannot be used together with negation switches.".into());
    }
    None
}

/// arg_parse(): the two-pass parse. `argv` excludes argv[0].
pub fn arg_parse(argv: &[String], env: &Env, res: &Resolver, self_tty: u32) -> Outcome {
    let base = St::new(env);
    let force_bsd_personality = base.personality & PER_FORCE_BSD != 0;

    let run_pass = |force_bsd: bool, st: St| -> Result<St, Stop> {
        let mut p = Parser {
            argv,
            thisarg: 0,
            force_bsd,
            st,
            res,
        };
        if force_bsd {
            p.st.prefer_bsd_defaults = true;
            if p.st.personality & (PER_OLD_M | PER_BSD_M) == 0 {
                p.st.personality |= PER_OLD_M;
            }
        }
        p.parse_all(self_tty)?;
        p.thread_option_check()?;
        process_sf_options(&mut p.st, env).map_err(Stop::Err)?;
        p.select_bits_setup()?;
        p.choose_dimensions();
        Ok(p.st)
    };

    let first = if force_bsd_personality {
        Err(Stop::Err(String::new()))
    } else {
        run_pass(false, base.clone())
    };
    let st = match first {
        Ok(st) => st,
        Err(Stop::Exit(o)) => return o,
        Err(Stop::Err(err1)) => match run_pass(true, St::new(env)) {
            Ok(st) => st,
            Err(Stop::Exit(o)) => return o,
            Err(Stop::Err(err2)) => {
                return Outcome::Error(if force_bsd_personality { err2 } else { err1 });
            }
        },
    };
    if let Some(msg) = arg_check_conflicts(&st) {
        return Outcome::Conflict(msg);
    }
    let cygwin_face = st.windows_listing
        && st.format_flags == 0
        && st.format_modifiers == 0
        && st
            .sf_list
            .iter()
            .all(|s| matches!(s.code, SfCode::GSort | SfCode::Bm))
        && (env.get)("PS_FORMAT").is_none_or(|s| s.is_empty());
    let plan = Plan {
        all_processes: st.all_processes,
        bsd_c: st.bsd_c,
        bsd_e: st.bsd_e,
        forest_type: st.forest_type,
        format_list: st.format_list.clone(),
        header_type: st.header_type,
        lstart_format: st.lstart_format.clone(),
        negate: st.negate,
        running_only: st.running_only,
        screen_cols: st.screen_cols,
        screen_rows: st.screen_rows,
        selection: st.selection.clone(),
        simple_select: st.simple_select,
        select_bits: st.select_bits,
        sort_list: st.sort_list.clone(),
        thread_flags: st.thread_flags,
        unix_f: st.unix_f,
        user_is_number: st.user_is_number,
        wchan_is_number: st.wchan_is_number,
        signal_names: st.signal_names,
        windows_listing: st.windows_listing,
        cygwin_face,
    };
    Outcome::Run(Box::new(PlanBox {
        plan,
        warnings: st.warnings,
    }))
}

/// The ps --info dump (global.c self_info), Windows-honest subset.
pub fn self_info(env: &Env) -> String {
    let st = St::new(env);
    let mut out = String::new();
    out.push_str(&format!(
        "BSD j    {}\nBSD l    {}\nBSD s    {}\nBSD u    {}\nBSD v    {}\n",
        st.bsd_j, st.bsd_l, st.bsd_s, st.bsd_u, st.bsd_v
    ));
    out.push_str(&format!(
        "SysV -f  {}\nSysV -fl {}\nSysV -j  {}\nSysV -l  {}\n\n",
        st.sysv_f.unwrap_or("(none)"),
        st.sysv_fl.unwrap_or("(none)"),
        st.sysv_j.unwrap_or("(none)"),
        st.sysv_l.unwrap_or("(none)")
    ));
    out.push_str("procps-ng version 4.0.4\n\n");
    out.push_str(&format!(
        "header_gap=-1 lines_to_next_header=1\nscreen_cols={} screen_rows={}\n\n",
        st.screen_cols, st.screen_rows
    ));
    out.push_str(&format!("personality=0x{:08x}\n", st.personality));
    out
}
