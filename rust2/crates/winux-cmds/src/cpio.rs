//! `cpio` — copy files to and from archives (#1488, compat #1959).
//!
//! GNU cpio 2.15 semantics (src/main.c, copyin.c, copyout.c, copypass.c,
//! util.c), `std`-only, explicit `Io`/`Ctx`, zero globals. The wired
//! dispatcher hands the whole argv to this body (`all_args_are_positionals`,
//! the sed/find precedent), so the library owns cpio's argp grammar: options
//! are taken in argv order up to the first operand (ARGP_IN_ORDER), parse
//! errors exit 64 (argp_err_exit_status) with argp's "Try 'cpio --help' or
//! 'cpio --usage'" line, and `--help`/`-?`, `--usage`, `--version` print the
//! oracle text.
//!
//! * Modes: `-o`/`-i`/`-p` are exclusive ("Mode already defined"), `-t` on
//!   its own is copy-in, and process_args()'s CHECK_USAGE table rejects the
//!   modifiers that are meaningless in the selected mode. Usage errors exit
//!   2 (PAXEXIT_FAILURE), as do the run-time errors of the ERROR class
//!   ("Cannot stat", "Cannot open", ...), reported at the end of the run.
//! * Formats: copy-out writes bin (default or -H bin; little-endian 070707),
//!   odc (`-c`, `-H odc`/`hpodc`), newc and crc (uppercase hex like
//!   to_ascii()); `-H`/`-c` may be given once ("Archive format multiply
//!   defined"), never in copy-pass mode. Copy-in detects newc/odc/crc/bin
//!   (either byte order), skips junk ("warning: skipped N bytes of junk"),
//!   and stops with "premature end of archive" when fewer than six bytes
//!   are left before the first header, "premature end of file" inside a
//!   member (both exit 2).
//! * I/O block size: `-B` (5120), `--block-size=N` (N*512) and `-C N`
//!   (N bytes) apply in argv order, the last one wins; archives are padded
//!   to whole blocks and the "N block(s)" report counts them (copy-pass
//!   reports the copied bytes the same way).
//! * `-tv` prints long_format() lines: local time with the six-month rule,
//!   `maj, min` instead of the size for character and block devices.
//! * Copy-in: fnmatch(3) patterns (flags 0) with `-f`/`-E`, `-r` and
//!   `--rename-batch-file`, `-b`/`-s`/`-S` swapping, `--to-stdout`,
//!   `--only-verify-crc`, `--no-absolute-filenames` ("Removing leading
//!   `PREFIX' from member names", delayed symlinks), `-d`/`-m`/`-u`, and
//!   the newc/crc hard-link deferral.
//! * Copy-out: `-0` name lists ("blank line ignored" otherwise), leading
//!   "./" stripped, `-L` (stat instead of lstat), `-a` (restore the source
//!   times after reading), `-R [USER][:.][GROUP]` (header uid/gid),
//!   `--renumber-inodes`/`--ignore-devno`/`--ignore-dirnlink`/
//!   `--device-independent`, `-A`, `-O`.
//! * Copy-pass: `-l` hard links, `-L`, `-a`, `-d`, `-m`, `-u`; "." and "./"
//!   entries are skipped.
//!
//! Windows subset (documented deviations):
//! * tar/ustar archives are neither written nor read (refused by name);
//!   hpodc/hpbin are written like odc/bin (there are no device files to
//!   remap).
//! * inode, device and link-count fields are 0, 0 and 1 (directories 2)
//!   unless inodes are renumbered: NTFS file ids are not archive identities.
//! * owners are numeric (no passwd database: `-tv` prints what `-tvn`
//!   prints, and `-R` names resolve through LookupAccountNameW with the
//!   stat/id RID formula). Only explicit -R identities are applied on extraction.
//! * modes map to the read-only attribute; devices and FIFOs cannot be
//!   created ("Cannot mknod");
//!   `-M` changes media on a named Windows tape device. Archive
//!   names are local, without remote-shell support.
//! * `-r` prompts on the console (CONIN$/CONOUT$) instead of /dev/tty.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::find::fnm::fnmatch;
use crate::{argopt, fs_win, fsutil};
use winux_core::{i18n, tr, CmdResult, Ctx, Io};

/// PAXEXIT_FAILURE (paxlib): usage errors and ERROR-class diagnostics.
const PAXEXIT_FAILURE: u32 = 2;
/// argp_err_exit_status (EX_USAGE) for option-parse errors.
const ARGP_ERR_EXIT: u32 = 64;

const CP_IFMT: u64 = 0o170000;
const CP_IFREG: u64 = 0o100000;
const CP_IFDIR: u64 = 0o040000;
const CP_IFLNK: u64 = 0o120000;
const CP_IFCHR: u64 = 0o020000;
const CP_IFBLK: u64 = 0o060000;
const CP_IFIFO: u64 = 0o010000;
const CP_IFSOCK: u64 = 0o140000;

const TRAILER_NAME: &str = "TRAILER!!!";
const WARN_TRUNCATE: u32 = 0x01;
const WARN_INTERDIR: u32 = 0x02;
const WARN_ALL: u32 = u32::MAX;

/// `cpio --help` (argp) as GNU cpio 2.15 prints it.
const CPIO_HELP: &str = r#"Usage: cpio [OPTION...] [destination-directory]
GNU `cpio' copies files to and from archives

Examples:
  # Copy files named in name-list to the archive
  cpio -o < name-list [> archive]
  # Extract files from the archive
  cpio -i [< archive]
  # Copy files named in name-list to destination-directory
  cpio -p destination-directory < name-list

 Main operation mode:
  -i, --extract              Extract files from an archive (run in copy-in
                             mode)
  -o, --create               Create the archive (run in copy-out mode)
  -p, --pass-through         Run in copy-pass mode
  -t, --list                 Print a table of contents of the input

 Operation modifiers valid in any mode:

      --block-size=BLOCK-SIZE   Set the I/O block size to BLOCK-SIZE * 512
                             bytes
  -B                         Set the I/O block size to 5120 bytes
  -c                         Use the old portable (ASCII) archive format
  -C, --io-size=NUMBER       Set the I/O block size to the given NUMBER of
                             bytes
  -D, --directory=DIR        Change to directory DIR
      --force-local          Archive file is local, even if its name contains
                             colons
  -H, --format=FORMAT        Use given archive FORMAT
      --quiet                Do not print the number of blocks copied
  -R, --owner=[USER][:.][GROUP]   Set the ownership of all files created to the
                             specified USER and/or GROUP
  -v, --verbose              Verbosely list the files processed
  -V, --dot                  Print a "." for each file processed
  -W, --warning=FLAG         Control warning display. Currently FLAG is one of
                             'none', 'truncate', 'all'. Multiple options
                             accumulate.

 Operation modifiers valid in copy-in and copy-out modes

  -F, --file=[[USER@]HOST:]FILE-NAME
                             Use this FILE-NAME instead of standard input or
                             output. Optional USER and HOST specify the user
                             and host names in case of a remote archive
  -M, --message=STRING       Print STRING when the end of a volume of the
                             backup media is reached
      --rsh-command=COMMAND  Use COMMAND instead of rsh

 Operation modifiers valid only in copy-in mode:

  -b, --swap                 Swap both halfwords of words and bytes of
                             halfwords in the data. Equivalent to -sS
  -f, --nonmatching          Only copy files that do not match any of the given
                             patterns
  -I [[USER@]HOST:]FILE-NAME Archive filename to use instead of standard input.
                             Optional USER and HOST specify the user and host
                             names in case of a remote archive
  -n, --numeric-uid-gid      In the verbose table of contents listing, show
                             numeric UID and GID
  -r, --rename               Interactively rename files
  -s, --swap-bytes           Swap the bytes of each halfword in the files
  -S, --swap-halfwords       Swap the halfwords of each word (4 bytes) in the
                             files
      --to-stdout            Extract files to standard output

  -E, --pattern-file=FILE    Read additional patterns specifying filenames to
                             extract or list from FILE
      --only-verify-crc      When reading a CRC format archive, only verify the
                             CRC's of each file in the archive, don't actually
                             extract the files

 Operation modifiers valid only in copy-out mode:

  -A, --append               Append to an existing archive.
      --device-independent, --reproducible
                             Create device-independent (reproducible) archives
      --ignore-devno         Don't store device numbers
      --ignore-dirnlink      ignore number of links of a directory; always
                             assume 2
  -O [[USER@]HOST:]FILE-NAME Archive filename to use instead of standard
                             output. Optional USER and HOST specify the user
                             and host names in case of a remote archive
      --renumber-inodes      Renumber inodes

 Operation modifiers valid only in copy-pass mode:

  -l, --link                 Link files instead of copying them, when
                             possible

 Operation modifiers valid in copy-in and copy-out modes:

      --absolute-filenames   Do not strip file system prefix components from
                             the file names
      --no-absolute-filenames   Create all files relative to the current
                             directory

 Operation modifiers valid in copy-out and copy-pass modes:

  -0, --null                 Filenames in the list are delimited by null
                             characters instead of newlines
  -a, --reset-access-time    Reset the access times of files after reading
                             them
  -L, --dereference          Dereference  symbolic  links  (copy  the files
                             that they point to instead of copying the links).

 Operation modifiers valid in copy-in and copy-pass modes:

  -d, --make-directories     Create leading directories where needed
  -m, --preserve-modification-time
                             Retain previous file modification times when
                             creating files
      --no-preserve-owner    Do not change the ownership of the files
      --sparse               Write files with large blocks of zeros as sparse
                             files
  -u, --unconditional        Replace all files unconditionally

  -?, --help                 give this help list
      --usage                give a short usage message
      --version              print program version

Mandatory or optional arguments to long options are also mandatory or optional
for any corresponding short options.

Report bugs to <bug-cpio@gnu.org>.
"#;

/// `cpio --usage` (argp) as GNU cpio 2.15 prints it.
const CPIO_USAGE: &str = r#"Usage: cpio [-ioptBcvVbfnrsSAl0aLdmu?] [-C NUMBER] [-D DIR] [-H FORMAT]
            [-R [USER][:.][GROUP]] [-W FLAG] [-F [[USER@]HOST:]FILE-NAME]
            [-M STRING] [-I [[USER@]HOST:]FILE-NAME] [-E FILE]
            [-O [[USER@]HOST:]FILE-NAME] [--extract] [--create]
            [--pass-through] [--list] [--block-size=BLOCK-SIZE]
            [--io-size=NUMBER] [--directory=DIR] [--force-local]
            [--format=FORMAT] [--quiet] [--owner=[USER][:.][GROUP]] [--verbose]
            [--dot] [--warning=FLAG] [--file=[[USER@]HOST:]FILE-NAME]
            [--message=STRING] [--rsh-command=COMMAND] [--swap] [--nonmatching]
            [--numeric-uid-gid] [--rename] [--swap-bytes] [--swap-halfwords]
            [--to-stdout] [--pattern-file=FILE] [--only-verify-crc] [--append]
            [--device-independent] [--reproducible] [--ignore-devno]
            [--ignore-dirnlink] [--renumber-inodes] [--link]
            [--absolute-filenames] [--no-absolute-filenames] [--null]
            [--reset-access-time] [--dereference] [--make-directories]
            [--preserve-modification-time] [--no-preserve-owner] [--sparse]
            [--unconditional] [--help] [--usage] [--version]
            [destination-directory]
"#;

const CPIO_VERSION: &str = "cpio (GNU cpio) 2.15
Copyright (C) 2024 Free Software Foundation, Inc.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Phil Nelson, David MacKenzie, John Oleynick,
and Sergey Poznyakoff.
";

// ---------------------------------------------------------------------------
// argp option table and an ARGP_IN_ORDER getopt_long run
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HasArg {
    No,
    Required,
    Optional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Short(u8),
    BlockSize,
    ForceLocal,
    Quiet,
    RshCommand,
    OnlyVerifyCrc,
    RenameBatchFile,
    ToStdout,
    RenumberInodes,
    IgnoreDevno,
    IgnoreDirnlink,
    DeviceIndependent,
    AbsoluteFilenames,
    NoAbsoluteFilenames,
    NoPreserveOwner,
    Sparse,
    Usage,
    Version,
    ProgramName,
    Hang,
}

struct LongOpt {
    name: &'static str,
    has_arg: HasArg,
    key: Key,
}

const fn lo(name: &'static str, has_arg: HasArg, key: Key) -> LongOpt {
    LongOpt { name, has_arg, key }
}

/// The short options of main.c's argp table (plus argp's `-?`).
const SHORTOPTS: &[(u8, HasArg)] = &[
    (b'o', HasArg::No),
    (b'i', HasArg::No),
    (b'p', HasArg::No),
    (b't', HasArg::No),
    (b'D', HasArg::Required),
    (b'H', HasArg::Required),
    (b'B', HasArg::No),
    (b'c', HasArg::No),
    (b'V', HasArg::No),
    (b'C', HasArg::Required),
    (b'v', HasArg::No),
    (b'W', HasArg::Required),
    (b'R', HasArg::Required),
    (b'F', HasArg::Required),
    (b'M', HasArg::Required),
    (b'f', HasArg::No),
    (b'n', HasArg::No),
    (b'E', HasArg::Required),
    (b'r', HasArg::No),
    (b'b', HasArg::No),
    (b's', HasArg::No),
    (b'S', HasArg::No),
    (b'I', HasArg::Required),
    (b'A', HasArg::No),
    (b'O', HasArg::Required),
    (b'l', HasArg::No),
    (b'0', HasArg::No),
    (b'L', HasArg::No),
    (b'a', HasArg::No),
    (b'm', HasArg::No),
    (b'd', HasArg::No),
    (b'u', HasArg::No),
    (b'?', HasArg::No),
];

/// main.c:95-255 long options in table order, then argp's default and
/// version options (the order getopt_long lists ambiguous matches in).
const LONGOPTS: &[LongOpt] = &[
    lo("create", HasArg::No, Key::Short(b'o')),
    lo("extract", HasArg::No, Key::Short(b'i')),
    lo("pass-through", HasArg::No, Key::Short(b'p')),
    lo("list", HasArg::No, Key::Short(b't')),
    lo("directory", HasArg::Required, Key::Short(b'D')),
    lo("force-local", HasArg::No, Key::ForceLocal),
    lo("format", HasArg::Required, Key::Short(b'H')),
    lo("block-size", HasArg::Required, Key::BlockSize),
    lo("dot", HasArg::No, Key::Short(b'V')),
    lo("io-size", HasArg::Required, Key::Short(b'C')),
    lo("quiet", HasArg::No, Key::Quiet),
    lo("verbose", HasArg::No, Key::Short(b'v')),
    lo("warning", HasArg::Required, Key::Short(b'W')),
    lo("owner", HasArg::Required, Key::Short(b'R')),
    lo("file", HasArg::Required, Key::Short(b'F')),
    lo("message", HasArg::Required, Key::Short(b'M')),
    lo("rsh-command", HasArg::Required, Key::RshCommand),
    lo("nonmatching", HasArg::No, Key::Short(b'f')),
    lo("numeric-uid-gid", HasArg::No, Key::Short(b'n')),
    lo("pattern-file", HasArg::Required, Key::Short(b'E')),
    lo("only-verify-crc", HasArg::No, Key::OnlyVerifyCrc),
    lo("rename", HasArg::No, Key::Short(b'r')),
    lo("rename-batch-file", HasArg::Required, Key::RenameBatchFile),
    lo("swap", HasArg::No, Key::Short(b'b')),
    lo("swap-bytes", HasArg::No, Key::Short(b's')),
    lo("swap-halfwords", HasArg::No, Key::Short(b'S')),
    lo("to-stdout", HasArg::No, Key::ToStdout),
    lo("append", HasArg::No, Key::Short(b'A')),
    lo("renumber-inodes", HasArg::No, Key::RenumberInodes),
    lo("ignore-devno", HasArg::No, Key::IgnoreDevno),
    lo("ignore-dirnlink", HasArg::No, Key::IgnoreDirnlink),
    lo("device-independent", HasArg::No, Key::DeviceIndependent),
    lo("reproducible", HasArg::No, Key::DeviceIndependent),
    lo("link", HasArg::No, Key::Short(b'l')),
    lo("absolute-filenames", HasArg::No, Key::AbsoluteFilenames),
    lo(
        "no-absolute-filenames",
        HasArg::No,
        Key::NoAbsoluteFilenames,
    ),
    lo("null", HasArg::No, Key::Short(b'0')),
    lo("dereference", HasArg::No, Key::Short(b'L')),
    lo("reset-access-time", HasArg::No, Key::Short(b'a')),
    lo("preserve-modification-time", HasArg::No, Key::Short(b'm')),
    lo("make-directories", HasArg::No, Key::Short(b'd')),
    lo("no-preserve-owner", HasArg::No, Key::NoPreserveOwner),
    lo("unconditional", HasArg::No, Key::Short(b'u')),
    lo("sparse", HasArg::No, Key::Sparse),
    lo("help", HasArg::No, Key::Short(b'?')),
    lo("usage", HasArg::No, Key::Usage),
    lo("program-name", HasArg::Required, Key::ProgramName),
    lo("HANG", HasArg::Optional, Key::Hang),
    lo("version", HasArg::No, Key::Version),
];

#[derive(Debug)]
enum GetoptError {
    InvalidShort(char),
    ShortNeedsArg(char),
    Unrecognized(String),
    Ambiguous(String, Vec<&'static str>),
    NoArgAllowed(&'static str),
    NeedsArg(&'static str),
}

type OptItem = Result<(Key, Option<String>), GetoptError>;

/// getopt_long as argp drives it with ARGP_IN_ORDER: options in argv order
/// until the first operand (main.c's parser rejects ARGP_KEY_ARG, so argp
/// stops there and everything from that operand on is left to the mode).
struct Getopt<'a> {
    args: &'a [String],
    next: usize,
    cluster: Option<(usize, usize)>,
    operands: Vec<String>,
    stopped: bool,
}

impl<'a> Getopt<'a> {
    fn new(args: &'a [String]) -> Self {
        Getopt {
            args,
            next: 0,
            cluster: None,
            operands: Vec::new(),
            stopped: false,
        }
    }

    fn next_opt(&mut self) -> Option<OptItem> {
        if let Some((ai, off)) = self.cluster {
            return Some(self.short_at(ai, off));
        }
        let args = self.args;
        if self.stopped || self.next >= args.len() {
            return None;
        }
        let i = self.next;
        let a = &args[i];
        if a == "--" {
            self.operands.extend(args[i + 1..].iter().cloned());
            self.next = args.len();
            self.stopped = true;
            return None;
        }
        if let Some(body) = a.strip_prefix("--") {
            self.next += 1;
            return Some(self.long(body));
        }
        if a.len() > 1 && a.starts_with('-') {
            self.next += 1;
            return Some(self.short_at(i, 1));
        }
        self.operands.extend(args[i..].iter().cloned());
        self.next = args.len();
        self.stopped = true;
        None
    }

    fn short_at(&mut self, ai: usize, off: usize) -> OptItem {
        let args = self.args;
        let a = &args[ai];
        let c = a[off..].chars().next().unwrap_or('-');
        let after = off + c.len_utf8();
        let rest = &a[after..];
        self.cluster = if rest.is_empty() {
            None
        } else {
            Some((ai, after))
        };
        let spec = SHORTOPTS
            .iter()
            .find(|(b, _)| c.is_ascii() && *b == c as u8)
            .copied();
        let Some((b, has_arg)) = spec else {
            self.cluster = None;
            return Err(GetoptError::InvalidShort(c));
        };
        match has_arg {
            HasArg::No => Ok((Key::Short(b), None)),
            HasArg::Required => {
                self.cluster = None;
                if !rest.is_empty() {
                    Ok((Key::Short(b), Some(rest.to_string())))
                } else if self.next < args.len() {
                    let v = args[self.next].clone();
                    self.next += 1;
                    Ok((Key::Short(b), Some(v)))
                } else {
                    Err(GetoptError::ShortNeedsArg(c))
                }
            }
            HasArg::Optional => {
                self.cluster = None;
                Ok((Key::Short(b), (!rest.is_empty()).then(|| rest.to_string())))
            }
        }
    }

    fn long(&mut self, body: &str) -> OptItem {
        let (name, inline) = match body.find('=') {
            Some(eq) => (&body[..eq], Some(body[eq + 1..].to_string())),
            None => (body, None),
        };
        let opt = match LONGOPTS.iter().find(|o| o.name == name) {
            Some(o) => o,
            None => {
                let cands: Vec<&LongOpt> = LONGOPTS
                    .iter()
                    .filter(|o| o.name.starts_with(name))
                    .collect();
                if cands.is_empty() {
                    return Err(GetoptError::Unrecognized(format!("--{body}")));
                }
                // glibc: prefixes of several names for the same option
                // (--reproducible is an alias) are not ambiguous.
                let first = cands[0];
                if cands
                    .iter()
                    .all(|c| c.key == first.key && c.has_arg == first.has_arg)
                {
                    first
                } else {
                    return Err(GetoptError::Ambiguous(
                        format!("--{body}"),
                        cands.iter().map(|o| o.name).collect(),
                    ));
                }
            }
        };
        match opt.has_arg {
            HasArg::No => match inline {
                Some(_) => Err(GetoptError::NoArgAllowed(opt.name)),
                None => Ok((opt.key, None)),
            },
            HasArg::Required => match inline {
                Some(v) => Ok((opt.key, Some(v))),
                None => {
                    let args = self.args;
                    if self.next < args.len() {
                        let v = args[self.next].clone();
                        self.next += 1;
                        Ok((opt.key, Some(v)))
                    } else {
                        Err(GetoptError::NeedsArg(opt.name))
                    }
                }
            },
            HasArg::Optional => Ok((opt.key, inline)),
        }
    }
}

fn getopt_message(ctx: &Ctx, e: &GetoptError) -> String {
    match e {
        GetoptError::InvalidShort(c) => argopt::invalid_option(ctx, &c.to_string()),
        GetoptError::ShortNeedsArg(c) => {
            argopt::short_option_requires_argument(ctx, &c.to_string())
        }
        GetoptError::Unrecognized(tok) => argopt::unrecognized_option(ctx, tok),
        GetoptError::Ambiguous(tok, cands) => {
            let list: Vec<String> = cands.iter().map(|n| format!("'--{n}'")).collect();
            argopt::ambiguous_option(ctx, tok, &list.join(" "))
        }
        GetoptError::NoArgAllowed(name) => argopt::option_no_argument(ctx, &format!("--{name}")),
        GetoptError::NeedsArg(name) => argopt::option_requires_argument(ctx, &format!("--{name}")),
    }
}

/// argp_state_help(ARGP_HELP_STD_ERR)'s hint line.
fn argp_try(ctx: &Ctx) -> String {
    tr!(
        ctx,
        "command.cpio.try_help",
        "Try 'cpio --help' or 'cpio --usage' for more information."
    )
}

// ---------------------------------------------------------------------------
// Options (main.c parse_opt) and process_args() validation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fmt {
    Bin,
    Odc,
    Newc,
    Crc,
    Tar,
    Ustar,
    HpOdc,
    HpBin,
}

impl Fmt {
    fn newc_like(self) -> bool {
        matches!(self, Fmt::Newc | Fmt::Crc)
    }
    fn bin_like(self) -> bool {
        matches!(self, Fmt::Bin | Fmt::HpBin)
    }
    fn tar_like(self) -> bool {
        matches!(self, Fmt::Tar | Fmt::Ustar)
    }
    fn name(self) -> &'static str {
        match self {
            Fmt::Bin => "bin",
            Fmt::Odc => "odc",
            Fmt::Newc => "newc",
            Fmt::Crc => "crc",
            Fmt::Tar => "tar",
            Fmt::Ustar => "ustar",
            Fmt::HpOdc => "hpodc",
            Fmt::HpBin => "hpbin",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    In,
    Out,
    Pass,
}

struct Opts {
    mode: Option<Mode>,
    table: bool,
    format: Option<Fmt>,
    io_block: u64,
    create_dir: bool,
    retain_time: bool,
    unconditional: bool,
    verbose: bool,
    dot: bool,
    quiet: bool,
    media_message: Option<String>,
    archive_name: Option<String>,
    input_archive: Option<String>,
    output_archive: Option<String>,
    append: bool,
    no_abs_paths: bool,
    /// `--absolute-filenames` given: member targets are taken literally
    /// (the #1422 rule for POSIX-rooted names) instead of through the
    /// operand boundary.
    abs_explicit: bool,
    deref: bool,
    reset_time: bool,
    directory: Option<String>,
    copy_matching: bool,
    pattern_file: Option<String>,
    numeric_uid: bool,
    only_verify_crc: bool,
    rename: bool,
    rename_batch: Option<String>,
    swap_bytes: bool,
    swap_halfwords: bool,
    to_stdout: bool,
    renumber_inodes: bool,
    ignore_devno: bool,
    ignore_dirnlink: bool,
    link: bool,
    name_end: u8,
    no_chown: bool,
    owner_sid: Option<Vec<u8>>,
    group_sid: Option<Vec<u8>>,
    set_owner: Option<u64>,
    set_group: Option<u64>,
    sparse: bool,
    warn: u32,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            mode: None,
            table: false,
            format: None,
            io_block: 512,
            create_dir: false,
            retain_time: false,
            unconditional: false,
            verbose: false,
            dot: false,
            quiet: false,
            media_message: None,
            archive_name: None,
            input_archive: None,
            output_archive: None,
            append: false,
            no_abs_paths: false,
            abs_explicit: false,
            deref: false,
            reset_time: false,
            directory: None,
            copy_matching: true,
            pattern_file: None,
            numeric_uid: false,
            only_verify_crc: false,
            rename: false,
            rename_batch: None,
            swap_bytes: false,
            swap_halfwords: false,
            to_stdout: false,
            renumber_inodes: false,
            ignore_devno: false,
            ignore_dirnlink: false,
            link: false,
            name_end: b'\n',
            no_chown: false,
            owner_sid: None,
            group_sid: None,
            set_owner: None,
            set_group: None,
            sparse: false,
            warn: 0,
        }
    }
}

/// What stops option processing early.
enum OptStop {
    /// USAGE_ERROR: the message, then argp's hint; exit 2.
    Usage(String),
    /// --help / --usage / --version text on stdout; exit 0.
    Print(String),
}

/// C atoi(): (int) strtol(s, NULL, 10).
fn c_atoi(s: &str) -> i64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut v: i64 = 0;
    let mut overflow = false;
    while i < b.len() && b[i].is_ascii_digit() {
        match v
            .checked_mul(10)
            .and_then(|x| x.checked_add(i64::from(b[i] - b'0')))
        {
            Some(x) => v = x,
            None => overflow = true,
        }
        i += 1;
    }
    let long = if overflow {
        if neg {
            i64::MIN
        } else {
            i64::MAX
        }
    } else if neg {
        -v
    } else {
        v
    };
    i64::from(long as i32)
}

/// SID bytes -> the numeric id every rust2 command reports for an account
/// (0x30000+RID for NT domain/machine accounts, 0x60000+RID for mandatory
/// labels, else the RID; the 1.x win32_account_id_from_sid formula).
fn sid_to_id(sid: &[u8]) -> Option<u64> {
    if sid.len() < 8 {
        return None;
    }
    let count = sid[1] as usize;
    if count == 0 || sid.len() < 8 + 4 * count {
        return None;
    }
    let authority = sid[2..8]
        .iter()
        .fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
    let sub = |k: usize| {
        u32::from_le_bytes([
            sid[8 + 4 * k],
            sid[9 + 4 * k],
            sid[10 + 4 * k],
            sid[11 + 4 * k],
        ])
    };
    let rid = u64::from(sub(count - 1));
    if authority == 5 && sub(0) == 21 && count >= 5 {
        return Some(0x30000 + rid);
    }
    if authority == 16 {
        return Some(0x60000 + rid);
    }
    Some(rid)
}

/// gnulib xstrtoul(s, 10, "") for an id: optional blanks and '+', digits.
fn parse_id_number(s: &str) -> Option<u64> {
    let t = s.trim_start_matches([' ', '\t']);
    let t = t.strip_prefix('+').unwrap_or(t);
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v: u64 = t.parse().ok()?;
    (v < u64::from(u32::MAX)).then_some(v)
}

/// getpwnam()/getgrnam() over the Windows account database.
fn account_id(name: &str) -> Option<(u64, Vec<u8>)> {
    if name.starts_with('+') {
        return None;
    }
    let (sid, _) = crate::chown::lookup_account(name)?;
    Some((sid_to_id(&sid)?, sid))
}

#[derive(Default)]
struct OwnerSpec {
    uid: Option<u64>,
    gid: Option<u64>,
    owner: Option<Vec<u8>>,
    group: Option<Vec<u8>>,
}

/// gnulib parse_with_separator() behind cpio's -R: (uid, gid) on success,
/// else the userspec message.
fn parse_with_separator(ctx: &Ctx, spec: &str, sep: Option<usize>) -> Result<OwnerSpec, String> {
    let (u, g) = match sep {
        None => ((!spec.is_empty()).then_some(spec), None),
        Some(i) => {
            let u = &spec[..i];
            let g = &spec[i + 1..];
            ((!u.is_empty()).then_some(u), (!g.is_empty()).then_some(g))
        }
    };
    let mut result = OwnerSpec::default();
    let mut uid = None;
    let mut gid = None;
    if let Some(u) = u {
        match account_id(u) {
            Some((id, sid)) => {
                uid = Some(id);
                result.owner = Some(sid.clone());
                if g.is_none() && sep.is_some() {
                    // The login group: Windows accounts have no pw_gid; the
                    // primary group of a local/domain account is RID 513.
                    let is_nt = sid.len() >= 12 && sid[1] >= 5 && sid[2..8] == [0, 0, 0, 0, 0, 5];
                    gid = Some(if is_nt { 0x30000 + 513 } else { id });
                    let mut primary = sid.clone();
                    if is_nt {
                        let last = primary.len() - 4;
                        primary[last..].copy_from_slice(&513u32.to_le_bytes());
                    }
                    result.group = Some(primary);
                }
            }
            None => {
                if sep.is_some() && g.is_none() {
                    return Err(tr!(
                        ctx,
                        "command.cpio.error.owner_login_group",
                        "cannot get the login group of a numeric UID"
                    ));
                }
                match parse_id_number(u) {
                    Some(n) => uid = Some(n),
                    None => {
                        return Err(tr!(ctx, "command.cpio.error.invalid_user", "invalid user"))
                    }
                }
            }
        }
    }
    if let Some(g) = g {
        match account_id(g) {
            Some((id, sid)) => {
                gid = Some(id);
                result.group = Some(sid);
            }
            None => match parse_id_number(g) {
                Some(n) => gid = Some(n),
                None => {
                    return Err(tr!(
                        ctx,
                        "command.cpio.error.invalid_group",
                        "invalid group"
                    ))
                }
            },
        }
    }
    result.uid = uid;
    result.gid = gid;
    Ok(result)
}

/// gnulib parse_user_spec(): ':' first; without one, a failed whole-word
/// lookup retries with '.' as the separator.
fn parse_user_spec(ctx: &Ctx, spec: &str) -> Result<OwnerSpec, String> {
    let colon = spec.find(':');
    let first = parse_with_separator(ctx, spec, colon);
    if colon.is_none() && first.is_err() {
        if let Some(dot) = spec.find('.') {
            return parse_with_separator(ctx, spec, Some(dot));
        }
    }
    first
}

/// main.c warn_control().
fn warn_control(o: &mut Opts, arg: &str) -> bool {
    if arg == "none" {
        o.warn = 0;
        return true;
    }
    let (negate, name) = match arg.strip_prefix("no-") {
        Some(rest) if arg.len() > 2 => (true, rest),
        _ => (false, arg),
    };
    let flag = match name {
        "none" | "all" => WARN_ALL,
        "truncate" => WARN_TRUNCATE,
        "interdir" => WARN_INTERDIR,
        _ => return false,
    };
    if negate {
        o.warn &= !flag;
    } else {
        o.warn |= flag;
    }
    true
}

/// main.c parse_opt() for one option, in argv order.
fn apply_option(ctx: &Ctx, o: &mut Opts, key: Key, arg: Option<String>) -> Result<(), OptStop> {
    let arg = arg.unwrap_or_default();
    let set_mode = |o: &mut Opts, m: Mode| {
        if o.mode.is_some() {
            return Err(OptStop::Usage(tr!(
                ctx,
                "command.cpio.error.mode_defined",
                "Mode already defined"
            )));
        }
        o.mode = Some(m);
        Ok(())
    };
    let multiply = || {
        OptStop::Usage(tr!(
            ctx,
            "command.cpio.error.format_multiply_defined",
            "Archive format multiply defined"
        ))
    };
    let bad_block = || {
        OptStop::Usage(tr!(
            ctx,
            "command.cpio.error.invalid_block_size",
            "invalid block size"
        ))
    };
    match key {
        Key::Short(b'0') => o.name_end = 0,
        Key::Short(b'a') => o.reset_time = true,
        Key::Short(b'A') => o.append = true,
        Key::Short(b'b') => {
            o.swap_bytes = true;
            o.swap_halfwords = true;
        }
        Key::Short(b'B') => o.io_block = 5120,
        Key::BlockSize => {
            let v = c_atoi(&arg);
            if v < 1 || v > i64::from(i32::MAX / 512) {
                return Err(bad_block());
            }
            o.io_block = v as u64 * 512;
        }
        Key::Short(b'c') => {
            if o.format.is_some() {
                return Err(multiply());
            }
            o.format = Some(Fmt::Odc);
        }
        Key::Short(b'C') => {
            let v = c_atoi(&arg);
            if v < 1 {
                return Err(bad_block());
            }
            o.io_block = v as u64;
        }
        Key::Short(b'd') => o.create_dir = true,
        Key::Short(b'D') => o.directory = Some(arg),
        Key::Short(b'f') => o.copy_matching = false,
        Key::Short(b'E') => o.pattern_file = Some(arg),
        Key::Short(b'F') => o.archive_name = Some(arg),
        Key::Short(b'H') => {
            if o.format.is_some() {
                return Err(multiply());
            }
            let f = match arg.to_ascii_lowercase().as_str() {
                "crc" => Fmt::Crc,
                "newc" => Fmt::Newc,
                "odc" => Fmt::Odc,
                "bin" => Fmt::Bin,
                "ustar" => Fmt::Ustar,
                "tar" => Fmt::Tar,
                "hpodc" => Fmt::HpOdc,
                "hpbin" => Fmt::HpBin,
                _ => {
                    return Err(OptStop::Usage(tr!(
                        ctx,
                        "command.cpio.error.invalid_format",
                        "invalid archive format `{format}'; valid formats are:\ncrc newc odc bin ustar tar (all-caps also recognized)",
                        format = arg
                    )))
                }
            };
            o.format = Some(f);
        }
        Key::Short(b'i') => set_mode(o, Mode::In)?,
        Key::Short(b'I') => o.input_archive = Some(arg),
        Key::Short(b'l') => o.link = true,
        Key::Short(b'L') => o.deref = true,
        Key::Short(b'm') => o.retain_time = true,
        Key::Short(b'M') => o.media_message = Some(arg),
        Key::Short(b'n') => o.numeric_uid = true,
        Key::NoAbsoluteFilenames => {
            o.no_abs_paths = true;
            o.abs_explicit = false;
        }
        Key::AbsoluteFilenames => {
            o.no_abs_paths = false;
            o.abs_explicit = true;
        }
        Key::NoPreserveOwner => {
            if o.set_owner.is_some() || o.set_group.is_some() {
                return Err(OptStop::Usage(tr!(
                    ctx,
                    "command.cpio.error.no_preserve_owner_with_owner",
                    "--no-preserve-owner cannot be used with --owner"
                )));
            }
            o.no_chown = true;
        }
        Key::Short(b'o') => set_mode(o, Mode::Out)?,
        Key::Short(b'O') => o.output_archive = Some(arg),
        Key::OnlyVerifyCrc => o.only_verify_crc = true,
        Key::Short(b'p') => set_mode(o, Mode::Pass)?,
        Key::IgnoreDevno => o.ignore_devno = true,
        Key::RenumberInodes => o.renumber_inodes = true,
        Key::IgnoreDirnlink => o.ignore_dirnlink = true,
        Key::DeviceIndependent => {
            o.ignore_devno = true;
            o.renumber_inodes = true;
            o.ignore_dirnlink = true;
        }
        Key::RshCommand | Key::ForceLocal | Key::ProgramName | Key::Hang => {}
        Key::Short(b'r') => o.rename = true,
        Key::RenameBatchFile => o.rename_batch = Some(arg),
        Key::Quiet => o.quiet = true,
        Key::Short(b'R') => {
            if o.no_chown {
                return Err(OptStop::Usage(tr!(
                    ctx,
                    "command.cpio.error.owner_with_no_preserve_owner",
                    "--owner cannot be used with --no-preserve-owner"
                )));
            }
            match parse_user_spec(ctx, &arg) {
                Ok(spec) => {
                    if spec.uid.is_some() {
                        o.set_owner = spec.uid;
                        o.owner_sid = spec.owner;
                    }
                    if spec.gid.is_some() {
                        o.set_group = spec.gid;
                        o.group_sid = spec.group;
                    }
                }
                Err(e) => return Err(OptStop::Usage(format!("{arg}: {e}"))),
            }
        }
        Key::Short(b's') => o.swap_bytes = true,
        Key::Short(b'S') => o.swap_halfwords = true,
        Key::Short(b't') => o.table = true,
        Key::Short(b'u') => o.unconditional = true,
        Key::Short(b'v') => o.verbose = true,
        Key::Short(b'V') => o.dot = true,
        Key::Short(b'W') => {
            if !warn_control(o, &arg) {
                return Err(OptStop::Usage(tr!(
                    ctx,
                    "command.cpio.error.invalid_warning",
                    "Invalid value for --warning option: {flag}",
                    flag = arg
                )));
            }
        }
        Key::Sparse => o.sparse = true,
        Key::ToStdout => o.to_stdout = true,
        Key::Short(b'?') => {
            return Err(OptStop::Print(i18n::text(
                ctx,
                "command.cpio.help",
                CPIO_HELP,
            )))
        }
        Key::Usage => return Err(OptStop::Print(CPIO_USAGE.to_string())),
        Key::Version => return Err(OptStop::Print(CPIO_VERSION.to_string())),
        Key::Short(_) => {}
    }
    Ok(())
}

fn meaningless(ctx: &Ctx, opt: &str, mode_opt: &str) -> String {
    tr!(
        ctx,
        "command.cpio.error.meaningless",
        "{option} is meaningless with {mode}",
        option = opt,
        mode = mode_opt
    )
}

/// process_args() after argp_parse: mode defaults and CHECK_USAGE, in
/// main.c's order (the first failing check is the one reported).
fn check_usage(ctx: &Ctx, o: &mut Opts, operands: &[String]) -> Result<(), String> {
    let mode = match o.mode {
        Some(m) => m,
        None if o.table => Mode::In,
        None => {
            return Err(tr!(
                ctx,
                "command.cpio.error.no_mode",
                "You must specify one of -oipt options."
            ))
        }
    };
    o.mode = Some(mode);
    let check = |cond: bool, opt: &str, mode_opt: &str| {
        if cond {
            Err(meaningless(ctx, opt, mode_opt))
        } else {
            Ok(())
        }
    };
    match mode {
        Mode::In => {
            check(o.link, "--link", "--extract")?;
            check(o.reset_time, "--reset", "--extract")?;
            check(o.deref, "--dereference", "--extract")?;
            check(o.append, "--append", "--extract")?;
            check(o.output_archive.is_some(), "-O", "--extract")?;
            check(o.renumber_inodes, "--renumber-inodes", "--extract")?;
            check(o.ignore_devno, "--ignore-devno", "--extract")?;
            if o.to_stdout {
                check(o.create_dir, "--make-directories", "--to-stdout")?;
                check(o.rename, "--rename", "--to-stdout")?;
                check(o.no_chown, "--no-preserve-owner", "--to-stdout")?;
                check(
                    o.set_owner.is_some() || o.set_group.is_some(),
                    "--owner",
                    "--to-stdout",
                )?;
                check(o.retain_time, "--preserve-modification-time", "--to-stdout")?;
            }
            if o.archive_name.is_some() && o.input_archive.is_some() {
                return Err(tr!(
                    ctx,
                    "command.cpio.error.both_i_and_f",
                    "Both -I and -F are used in copy-in mode"
                ));
            }
            if let Some(name) = o.input_archive.take() {
                o.archive_name = Some(name);
            }
        }
        Mode::Out => {
            if !operands.is_empty() {
                return Err(tr!(
                    ctx,
                    "command.cpio.error.too_many_arguments",
                    "Too many arguments"
                ));
            }
            check(o.create_dir, "--make-directories", "--create")?;
            check(o.rename, "--rename", "--create")?;
            check(o.table, "--list", "--create")?;
            check(o.unconditional, "--unconditional", "--create")?;
            check(o.link, "--link", "--create")?;
            check(o.sparse, "--sparse", "--create")?;
            check(o.retain_time, "--preserve-modification-time", "--create")?;
            check(o.no_chown, "--no-preserve-owner", "--create")?;
            check(o.swap_bytes, "--swap-bytes (--swap)", "--create")?;
            check(o.swap_halfwords, "--swap-halfwords (--swap)", "--create")?;
            check(o.to_stdout, "--to-stdout", "--create")?;
            if o.append && o.archive_name.is_none() && o.output_archive.is_none() {
                return Err(tr!(
                    ctx,
                    "command.cpio.error.append_without_archive",
                    "--append is used but no archive file name is given (use -F or -O options)"
                ));
            }
            check(o.rename_batch.is_some(), "--rename-batch-file", "--create")?;
            check(o.input_archive.is_some(), "-I", "--create")?;
            if o.archive_name.is_some() && o.output_archive.is_some() {
                return Err(tr!(
                    ctx,
                    "command.cpio.error.both_o_and_f",
                    "Both -O and -F are used in copy-out mode"
                ));
            }
            if o.format.is_none() {
                o.format = Some(Fmt::Bin);
            }
            if let Some(name) = o.output_archive.take() {
                o.archive_name = Some(name);
            }
            if o.format.is_some_and(Fmt::tar_like) {
                o.renumber_inodes = false;
                o.ignore_devno = false;
            }
        }
        Mode::Pass => {
            if operands.len() > 1 {
                return Err(tr!(
                    ctx,
                    "command.cpio.error.too_many_arguments",
                    "Too many arguments"
                ));
            }
            if operands.is_empty() {
                return Err(tr!(
                    ctx,
                    "command.cpio.error.not_enough_arguments",
                    "Not enough arguments"
                ));
            }
            if o.format.is_some() {
                return Err(tr!(
                    ctx,
                    "command.cpio.error.format_in_pass",
                    "Archive format is not specified in copy-pass mode (use --format option)"
                ));
            }
            check(o.swap_bytes, "--swap-bytes (--swap)", "--pass-through")?;
            check(
                o.swap_halfwords,
                "--swap-halfwords (--swap)",
                "--pass-through",
            )?;
            check(o.table, "--list", "--pass-through")?;
            check(o.rename, "--rename", "--pass-through")?;
            check(o.append, "--append", "--pass-through")?;
            check(
                o.rename_batch.is_some(),
                "--rename-batch-file",
                "--pass-through",
            )?;
            // main.c spells this one "pathnames" and tests the same flag twice
            check(o.no_abs_paths, "--no-absolute-pathnames", "--pass-through")?;
            check(o.to_stdout, "--to-stdout", "--pass-through")?;
            check(o.renumber_inodes, "--renumber-inodes", "--pass-through")?;
            check(o.ignore_devno, "--ignore-devno", "--pass-through")?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Headers
// ---------------------------------------------------------------------------

#[derive(Clone, Default, Debug)]
struct Hdr {
    dev_maj: u64,
    dev_min: u64,
    ino: u64,
    mode: u64,
    uid: u64,
    gid: u64,
    nlink: u64,
    rdev_maj: u64,
    rdev_min: u64,
    mtime: u64,
    filesize: u64,
    chksum: u64,
    /// The stored name size (0 marks a malformed name: the member is
    /// skipped, read_name_from_file()).
    namesize: u64,
    name: String,
}

fn kind(mode: u64) -> u64 {
    mode & CP_IFMT
}

/// glibc makedev()/major()/minor() over a 64-bit dev_t.
fn makedev(maj: u64, min: u64) -> u64 {
    ((maj & 0x0000_0fff) << 8)
        | ((maj & 0xffff_f000) << 32)
        | (min & 0x0000_00ff)
        | ((min & 0xffff_ff00) << 12)
}
fn dev_major(dev: u64) -> u64 {
    ((dev & 0x0000_0000_000f_ff00) >> 8) | ((dev & 0xffff_f000_0000_0000) >> 32)
}
fn dev_minor(dev: u64) -> u64 {
    (dev & 0xff) | ((dev & 0x0000_0fff_fff0_0000) >> 12)
}

/// End of input inside a member: tape_fill_input_buffer()'s
/// "premature end of file".
struct Eof;

/// The archive being read (copy-in, and the -A pre-scan).
struct Reader {
    data: Vec<u8>,
    pos: usize,
    /// Furthest byte looked at: GNU reads whole I/O blocks, and the
    /// "N blocks" report counts what was read.
    furthest: usize,
}

impl Reader {
    fn new(data: Vec<u8>) -> Self {
        Reader {
            data,
            pos: 0,
            furthest: 0,
        }
    }

    fn peek(&mut self, n: usize) -> &[u8] {
        let end = (self.pos + n).min(self.data.len());
        self.furthest = self.furthest.max(end);
        &self.data[self.pos..end]
    }

    fn range(&mut self, n: u64) -> Result<(usize, usize), Eof> {
        let left = (self.data.len() - self.pos) as u64;
        if n > left {
            self.pos = self.data.len();
            self.furthest = self.data.len();
            return Err(Eof);
        }
        let start = self.pos;
        self.pos += n as usize;
        self.furthest = self.furthest.max(self.pos);
        Ok((start, self.pos))
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>, Eof> {
        let (s, e) = self.range(n as u64)?;
        Ok(self.data[s..e].to_vec())
    }

    fn toss(&mut self, n: u64) -> Result<(), Eof> {
        self.range(n).map(|_| ())
    }

    /// tape_skip_padding(): realign after `offset` bytes of a record.
    fn skip_padding(&mut self, fmt: Fmt, offset: u64) -> Result<(), Eof> {
        let pad = if fmt.newc_like() {
            (4 - offset % 4) % 4
        } else if fmt.bin_like() {
            (2 - offset % 2) % 2
        } else {
            0
        };
        self.toss(pad)
    }
}

/// copyin.c from_ascii(): leading blanks, then digits of the base; a bad
/// digit is "Malformed number" and ends the value.
fn from_ascii(field: &[u8], logbase: u32, warnings: &mut Vec<String>, ctx: &Ctx) -> u64 {
    let mut i = 0;
    while i < field.len() && field[i] == b' ' {
        i += 1;
    }
    if i == field.len() || field[i] == 0 {
        return 0;
    }
    let mut value: u64 = 0;
    loop {
        let c = field[i].to_ascii_uppercase();
        let d = match c {
            b'0'..=b'9' => u64::from(c - b'0'),
            b'A'..=b'F' => u64::from(c - b'A' + 10),
            _ => u64::MAX,
        };
        // GNU tests `(d >> logbase) > 1`, which lets 8/9 through an octal
        // field; kept as is.
        if d == u64::MAX || (d >> logbase) > 1 {
            warnings.push(tr!(
                ctx,
                "command.cpio.error.malformed_number",
                "Malformed number {number}",
                number = String::from_utf8_lossy(field)
            ));
            break;
        }
        value += d;
        i += 1;
        if i == field.len() || field[i] == 0 {
            break;
        }
        value <<= logbase;
    }
    value
}

/// to_ascii(): `digits` digits of `v` in base 2^logbase (uppercase hex);
/// returns true when the value did not fit.
fn to_ascii(out: &mut Vec<u8>, v: u64, digits: usize, logbase: u32) -> bool {
    const CODES: &[u8; 16] = b"0123456789ABCDEF";
    let mut buf = vec![b'0'; digits];
    let mut val = v;
    for slot in buf.iter_mut().rev() {
        *slot = CODES[(val & ((1 << logbase) - 1)) as usize];
        val >>= logbase;
    }
    out.extend_from_slice(&buf);
    val != 0
}

// Seek over zero blocks. On Windows the filesystem also needs the sparse
// attribute to avoid allocating the gaps. Unsupported volumes can still
// represent the same contents using an ordinary file.
fn write_member(path: &std::path::Path, data: &[u8], sparse: bool) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom};
    if !sparse {
        return fs::write(path, data);
    }
    let mut file = fs::File::create(path)?;
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::io::AsRawHandle;
        use std::ptr::null_mut;
        #[link(name = "kernel32")]
        extern "system" {
            fn DeviceIoControl(
                handle: *mut c_void,
                code: u32,
                input: *mut c_void,
                in_len: u32,
                output: *mut c_void,
                out_len: u32,
                returned: *mut u32,
                overlapped: *mut c_void,
            ) -> i32;
        }
        const FSCTL_SET_SPARSE: u32 = 0x900c4;
        let mut returned = 0;
        // SAFETY: synchronous call on a live writable file. SET_SPARSE
        // needs no input or output buffer when enabling sparse storage.
        unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_SPARSE,
                null_mut(),
                0,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            );
        }
    }
    let mut gap = 0;
    for block in data.chunks(4096) {
        if block.iter().all(|&byte| byte == 0) {
            gap += block.len() as i64;
        } else {
            if gap != 0 {
                file.seek(SeekFrom::Current(gap))?;
                gap = 0;
            }
            file.write_all(block)?;
        }
    }
    // Seeking alone does not extend a file ending in a hole.
    file.set_len(data.len() as u64)
}

fn checksum(data: &[u8]) -> u64 {
    data.iter()
        .fold(0u32, |acc, &b| acc.wrapping_add(u32::from(b)))
        .into()
}

/// The ls-style mode column (filemode.c mode_string()).
fn mode_string(mode: u64) -> String {
    let mut out = ['-'; 10];
    out[0] = match mode & CP_IFMT {
        CP_IFDIR => 'd',
        CP_IFLNK => 'l',
        CP_IFIFO => 'p',
        CP_IFSOCK => 's',
        CP_IFCHR => 'c',
        CP_IFBLK => 'b',
        CP_IFREG => '-',
        _ => '?',
    };
    const RWX: [char; 3] = ['r', 'w', 'x'];
    for i in 0..9 {
        if (mode & (0o400 >> i)) != 0 {
            out[1 + i] = RWX[i % 3];
        }
    }
    if (mode & 0o4000) != 0 {
        out[3] = if out[3] == 'x' { 's' } else { 'S' };
    }
    if (mode & 0o2000) != 0 {
        out[6] = if out[6] == 'x' { 's' } else { 'S' };
    }
    if (mode & 0o1000) != 0 {
        out[9] = if out[9] == 'x' { 't' } else { 'T' };
    }
    out.into_iter().collect()
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

/// Local broken-down time (year, month, day, hour, minute) of `secs`;
/// DST-aware through SystemTimeToTzSpecificLocalTime, UTC elsewhere.
fn local_fields(secs: i64) -> (i64, u32, u32, u32, u32) {
    let ft = fs_win::FileTime::from_epoch(secs, 0).as_u64() as i64;
    if let Some((st, _)) = fs_win::to_local(ft) {
        return (
            i64::from(st.year),
            u32::from(st.month),
            u32::from(st.day),
            u32::from(st.hour),
            u32::from(st.minute),
        );
    }
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// paxlib safer_name_suffix() + cpio_safer_name_suffix(): with
/// `strip_prefix` (--no-absolute-filenames) drop a drive, leading slashes
/// and every leading component up to the last "..", warning once per
/// distinct prefix; with `strip_dots` also drop leading "./".
fn safer_name(
    name: &str,
    strip_prefix: bool,
    strip_dots: bool,
    seen: &mut HashSet<String>,
    warnings: &mut Vec<String>,
    ctx: &Ctx,
) -> String {
    let b = name.as_bytes();
    let slash = |c: u8| c == b'/' || c == b'\\';
    let mut p = 0usize;
    if strip_prefix {
        let mut prefix_len = if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            2
        } else {
            0
        };
        let mut q = prefix_len;
        while q < b.len() {
            if b[q] == b'.'
                && b.get(q + 1) == Some(&b'.')
                && (b.get(q + 2).is_none_or(|&c| slash(c)))
            {
                prefix_len = q + 2;
            }
            loop {
                let c = b[q];
                q += 1;
                if slash(c) || q >= b.len() {
                    break;
                }
            }
        }
        p = prefix_len;
        while p < b.len() && slash(b[p]) {
            p += 1;
        }
        if p > 0 {
            let prefix = name[..p].to_string();
            if seen.insert(prefix.clone()) {
                warnings.push(tr!(
                    ctx,
                    "command.cpio.warning.removing_leading",
                    "Removing leading `{prefix}' from member names",
                    prefix = prefix
                ));
            }
        }
    }
    let mut rest = &name[p..];
    if rest.is_empty() {
        if p == 0 {
            warnings.push(tr!(
                ctx,
                "command.cpio.warning.empty_member_name",
                "Substituting `.' for empty member name"
            ));
        }
        rest = ".";
    }
    if strip_dots && rest != "./" {
        while rest.starts_with("./") {
            rest = rest[2..].trim_start_matches('/');
        }
    }
    rest.to_string()
}

/// A member name is rooted when it starts with a separator or carries a
/// drive qualifier; rooted names are unaffected by -D (util.c change_dir).
fn is_rooted_name(name: &str) -> bool {
    let b = name.as_bytes();
    if b.is_empty() {
        return false;
    }
    b[0] == b'/' || b[0] == b'\\' || (b.len() >= 2 && b[1] == b':')
}

/// --absolute-filenames: POSIX-absolute member names are taken literally
/// (a leading '/' is the current drive's root, #1422).
fn literal_member_path(ctx: &Ctx, name: &str) -> String {
    let path = name.replace('/', "\\");
    let pb = path.as_bytes();
    if pb.len() >= 2 && pb[0] == b'\\' && pb[1] != b'\\' {
        let cwd = ctx.cwd.to_string_lossy();
        let cb = cwd.as_bytes();
        let drive = if cb.len() >= 2 && cb[1] == b':' {
            cb[0] as char
        } else {
            'C'
        };
        return format!("{drive}:{path}");
    }
    path
}

fn swap_halfwords(data: &mut [u8]) {
    for w in data.chunks_exact_mut(4) {
        w.swap(0, 2);
        w.swap(1, 3);
    }
}

fn swap_bytes(data: &mut [u8]) {
    for h in data.chunks_exact_mut(2) {
        h.swap(0, 1);
    }
}

// ---------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------

enum Stop {
    Fatal(String),
    PrematureFile,
    Io(std::io::Error),
}

impl From<std::io::Error> for Stop {
    fn from(e: std::io::Error) -> Self {
        Stop::Io(e)
    }
}

impl From<Eof> for Stop {
    fn from(_: Eof) -> Self {
        Stop::PrematureFile
    }
}

/// Outcome of try_existing_file().
enum Existing {
    Absent,
    Dir,
    Skip,
}

struct Placeholder {
    target: String,
    link: String,
    mtime: u64,
}

struct Cpio {
    o: Opts,
    status: u32,
    fmt: Option<Fmt>,
    crc_i: bool,
    prefixes: HashSet<String>,
    /// link_to_maj_min_ino()'s table: (dev major, dev minor, inode) ->
    /// the target the data went to.
    inodes: HashMap<(u64, u64, u64), String>,
    /// newc/crc links whose data comes with a later member.
    defers: Vec<(Hdr, String)>,
    placeholders: Vec<Placeholder>,
    swap_warned: bool,
    now: i64,
    next_ino: u64,
    last_header_start: usize,
}

fn say(err: &mut dyn Write, msg: &str) -> std::io::Result<()> {
    writeln!(err, "cpio: {msg}")
}

fn win_reason(code: u32) -> &'static str {
    fs_win::win32_reason(code)
}

impl Cpio {
    fn new(o: Opts) -> Self {
        let crc_i = o.format == Some(Fmt::Crc);
        let fmt = o.format;
        Cpio {
            o,
            status: 0,
            fmt,
            crc_i,
            prefixes: HashSet::new(),
            inodes: HashMap::new(),
            defers: Vec::new(),
            placeholders: Vec::new(),
            swap_warned: false,
            now: now_secs(),
            next_ino: 0,
            last_header_start: 0,
        }
    }

    /// paxlib ERROR(): report and make the run exit 2.
    fn error(&mut self, err: &mut dyn Write, msg: &str) -> std::io::Result<()> {
        self.status = PAXEXIT_FAILURE;
        say(err, msg)
    }

    fn stat_error(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        name: &str,
        reason: &str,
    ) -> std::io::Result<()> {
        let msg = tr!(
            ctx,
            "command.cpio.error.cannot_stat",
            "{name}: Cannot stat: {reason}",
            name = name,
            reason = reason
        );
        self.error(err, &msg)
    }

    fn open_error(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        name: &str,
        reason: &str,
    ) -> std::io::Result<()> {
        let msg = tr!(
            ctx,
            "command.cpio.error.cannot_open",
            "{name}: Cannot open: {reason}",
            name = name,
            reason = reason
        );
        self.error(err, &msg)
    }

    /// Read side operand: -D joins relative names (the process cwd is never
    /// changed, so the archive and the name list keep resolving against
    /// the original directory, like main.c opening the archive first).
    fn src_operand(&self, name: &str) -> String {
        match &self.o.directory {
            Some(d) if !is_rooted_name(name) => format!("{d}/{name}"),
            _ => name.to_string(),
        }
    }

    /// Write side operand for a copy-in member.
    fn target_operand(&self, ctx: &Ctx, name: &str) -> String {
        if self.o.abs_explicit && !self.o.no_abs_paths {
            return literal_member_path(ctx, name);
        }
        self.src_operand(name)
    }

    /// util.c change_dir(): -D must name a directory; with -d a missing one
    /// is created.
    fn change_dir(&mut self, err: &mut dyn Write, ctx: &Ctx) -> Result<(), Stop> {
        let Some(dir) = self.o.directory.clone() else {
            return Ok(());
        };
        let path = fsutil::resolve(ctx, &dir);
        match fs::metadata(&path) {
            Ok(m) if m.is_dir() => Ok(()),
            Ok(_) => Err(Stop::Fatal(tr!(
                ctx,
                "command.cpio.error.cannot_chdir",
                "cannot change to directory `{dir}': {reason}",
                dir = dir,
                reason = "Not a directory"
            ))),
            Err(e) => {
                if e.kind() == std::io::ErrorKind::NotFound && self.o.create_dir {
                    if self.o.warn & WARN_INTERDIR != 0 {
                        let msg = tr!(
                            ctx,
                            "command.cpio.warning.creating_directory",
                            "Creating directory `{dir}'",
                            dir = dir
                        );
                        say(err, &msg)?;
                    }
                    if fs::create_dir_all(&path).is_ok() {
                        return Ok(());
                    }
                }
                Err(Stop::Fatal(tr!(
                    ctx,
                    "command.cpio.error.cannot_chdir",
                    "cannot change to directory `{dir}': {reason}",
                    dir = dir,
                    reason = fsutil::reason(&e)
                )))
            }
        }
    }

    /// create_all_directories(): the leading directories of `operand`.
    fn create_all_directories(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        operand: &str,
    ) -> std::io::Result<()> {
        let norm = operand.replace('\\', "/");
        let Some(slash) = norm.rfind('/') else {
            return Ok(());
        };
        let dir = &norm[..slash];
        if dir.is_empty() || dir == "." {
            return Ok(());
        }
        let mut built = String::new();
        for (i, comp) in dir.split('/').enumerate() {
            if i > 0 {
                built.push('/');
            }
            built.push_str(comp);
            if comp.is_empty() || comp.ends_with(':') {
                continue;
            }
            let path = fsutil::resolve(ctx, &built);
            if fs::metadata(&path).is_err()
                && fs::create_dir(&path).is_ok()
                && self.o.warn & WARN_INTERDIR != 0
            {
                let msg = tr!(
                    ctx,
                    "command.cpio.warning.creating_intermediate",
                    "Creating intermediate directory `{dir}'",
                    dir = built
                );
                say(err, &msg)?;
            }
        }
        Ok(())
    }

    /// read_name_list(): name records ended by '\n' (or NUL with -0).
    fn read_names(&self, input: &mut dyn Read) -> std::io::Result<Vec<String>> {
        let mut raw = Vec::new();
        input.read_to_end(&mut raw)?;
        let sep = self.o.name_end;
        let mut parts: Vec<&[u8]> = raw.split(|&b| b == sep).collect();
        if parts.last().is_some_and(|p| p.is_empty()) {
            parts.pop();
        }
        Ok(parts
            .into_iter()
            .map(|p| {
                let mut s = String::from_utf8_lossy(p).into_owned();
                if sep == b'\n' && s.ends_with('\r') {
                    s.pop();
                }
                s
            })
            .collect())
    }

    fn report_blocks(&self, err: &mut dyn Write, bytes: u64) -> std::io::Result<()> {
        if self.o.quiet {
            return Ok(());
        }
        let bs = self.o.io_block.max(1);
        let blocks = bytes.div_ceil(bs);
        if blocks == 1 {
            writeln!(err, "1 block")
        } else {
            writeln!(err, "{blocks} blocks")
        }
    }

    // ---------------- header writing (copyout.c) ----------------

    fn field_warning(
        &self,
        err: &mut dyn Write,
        ctx: &Ctx,
        name: &str,
        field: &str,
    ) -> std::io::Result<()> {
        if self.o.warn & WARN_TRUNCATE != 0 {
            let msg = tr!(
                ctx,
                "command.cpio.warning.truncating",
                "{name}: truncating {field}",
                name = name,
                field = field
            );
            say(err, &msg)?;
        }
        Ok(())
    }

    fn field_error(
        &self,
        err: &mut dyn Write,
        ctx: &Ctx,
        name: &str,
        field: &str,
        value: u64,
        max: u64,
    ) -> std::io::Result<()> {
        let msg = tr!(
            ctx,
            "command.cpio.error.value_out_of_range",
            "{name}: value {field} {value} out of allowed range 0..{max}",
            name = name,
            field = field,
            value = value,
            max = max
        );
        say(err, &msg)
    }

    /// write_out_header(); false when a field does not fit (the member is
    /// skipped, like copyout.c's `continue`).
    fn write_header(
        &mut self,
        out: &mut Vec<u8>,
        h: &Hdr,
        err: &mut dyn Write,
        ctx: &Ctx,
    ) -> std::io::Result<bool> {
        let fmt = self.fmt.unwrap_or(Fmt::Bin);
        let name = h.name.as_str();
        let namesize = h.name.len() as u64 + 1;
        match fmt {
            Fmt::Newc | Fmt::Crc => {
                let mut hdr = Vec::with_capacity(110);
                hdr.extend_from_slice(if fmt == Fmt::Crc {
                    b"070702"
                } else {
                    b"070701"
                });
                for (v, field) in [
                    (h.ino, "inode number"),
                    (h.mode, "file mode"),
                    (h.uid, "uid"),
                    (h.gid, "gid"),
                    (h.nlink, "number of links"),
                    (h.mtime, "modification time"),
                ] {
                    if to_ascii(&mut hdr, v, 8, 4) {
                        self.field_warning(err, ctx, name, field)?;
                    }
                }
                for (v, field) in [
                    (h.filesize, "file size"),
                    (h.dev_maj, "device major number"),
                    (h.dev_min, "device minor number"),
                    (h.rdev_maj, "rdev major"),
                    (h.rdev_min, "rdev minor"),
                    (namesize, "name size"),
                ] {
                    if to_ascii(&mut hdr, v, 8, 4) {
                        self.field_error(err, ctx, name, field, v, (1u64 << 24) - 1)?;
                        return Ok(false);
                    }
                }
                to_ascii(&mut hdr, h.chksum & 0xffff_ffff, 8, 4);
                out.extend_from_slice(&hdr);
                out.extend_from_slice(h.name.as_bytes());
                out.push(0);
                while (out.len() % 4) != 0 {
                    out.push(0);
                }
            }
            Fmt::Odc | Fmt::HpOdc => {
                let mut hdr = Vec::with_capacity(76);
                hdr.extend_from_slice(b"070707");
                let dev = makedev(h.dev_maj, h.dev_min);
                let rdev = makedev(h.rdev_maj, h.rdev_min);
                for (v, digits, field) in [
                    (dev, 6, "device number"),
                    (h.ino, 6, "inode number"),
                    (h.mode, 6, "file mode"),
                    (h.uid, 6, "uid"),
                    (h.gid, 6, "gid"),
                    (h.nlink, 6, "number of links"),
                    (rdev, 6, "rdev"),
                    (h.mtime, 11, "modification time"),
                ] {
                    if to_ascii(&mut hdr, v, digits, 3) {
                        self.field_warning(err, ctx, name, field)?;
                    }
                }
                for (v, digits, field) in
                    [(namesize, 6, "name size"), (h.filesize, 11, "file size")]
                {
                    if to_ascii(&mut hdr, v, digits, 3) {
                        self.field_error(err, ctx, name, field, v, (1u64 << (3 * digits)) - 1)?;
                        return Ok(false);
                    }
                }
                out.extend_from_slice(&hdr);
                out.extend_from_slice(h.name.as_bytes());
                out.push(0);
            }
            Fmt::Bin | Fmt::HpBin => {
                if self.o.warn & WARN_TRUNCATE != 0 && (h.ino >> 16) != 0 {
                    let msg = tr!(
                        ctx,
                        "command.cpio.warning.truncating_inode",
                        "{name}: truncating inode number",
                        name = name
                    );
                    say(err, &msg)?;
                }
                for (v, field) in [
                    (h.ino, "inode number"),
                    (h.mode, "file mode"),
                    (h.uid, "uid"),
                    (h.gid, "gid"),
                    (h.nlink, "number of links"),
                ] {
                    if v > 0xffff {
                        self.field_warning(err, ctx, name, field)?;
                    }
                }
                if namesize > 0xffff {
                    self.field_error(err, ctx, name, "name size", namesize, 0xffff)?;
                    return Ok(false);
                }
                if h.filesize > 0xffff_ffff {
                    // copyout.c prints c_namesize as the value here
                    self.field_error(err, ctx, name, "file size", namesize, 0xffff_ffff)?;
                    return Ok(false);
                }
                let words: [u64; 13] = [
                    0o70707,
                    makedev(h.dev_maj, h.dev_min),
                    h.ino,
                    h.mode,
                    h.uid,
                    h.gid,
                    h.nlink,
                    makedev(h.rdev_maj, h.rdev_min),
                    h.mtime >> 16,
                    h.mtime & 0xffff,
                    namesize,
                    h.filesize >> 16,
                    h.filesize & 0xffff,
                ];
                for w in words {
                    out.extend_from_slice(&((w & 0xffff) as u16).to_le_bytes());
                }
                out.extend_from_slice(h.name.as_bytes());
                out.push(0);
                if (out.len() % 2) != 0 {
                    out.push(0);
                }
            }
            Fmt::Tar | Fmt::Ustar => return Ok(false),
        }
        Ok(true)
    }

    fn pad_data(&self, out: &mut Vec<u8>) {
        match self.fmt.unwrap_or(Fmt::Bin) {
            Fmt::Newc | Fmt::Crc => {
                while (out.len() % 4) != 0 {
                    out.push(0);
                }
            }
            Fmt::Bin | Fmt::HpBin => {
                if (out.len() % 2) != 0 {
                    out.push(0);
                }
            }
            _ => {}
        }
    }

    // ---------------- header reading (copyin.c) ----------------

    fn junk_warning(&self, err: &mut dyn Write, ctx: &Ctx, skipped: u64) -> std::io::Result<()> {
        if skipped == 0 {
            return Ok(());
        }
        let msg = if skipped == 1 {
            tr!(
                ctx,
                "command.cpio.warning.skipped_junk_byte",
                "warning: skipped {count} byte of junk",
                count = skipped
            )
        } else {
            tr!(
                ctx,
                "command.cpio.warning.skipped_junk_bytes",
                "warning: skipped {count} bytes of junk",
                count = skipped
            )
        };
        say(err, &msg)
    }

    /// read_in_header(): detect the format on the first call, then find the
    /// next header of that format (counting junk) and decode it.
    fn read_header(
        &mut self,
        rd: &mut Reader,
        err: &mut dyn Write,
        ctx: &Ctx,
    ) -> Result<Hdr, Stop> {
        let mut skipped: u64 = 0;
        if self.fmt.is_none() {
            loop {
                let peek = rd.peek(512);
                if peek.len() < 6 {
                    return Err(Stop::Fatal(tr!(
                        ctx,
                        "command.cpio.error.premature_end_of_archive",
                        "premature end of archive"
                    )));
                }
                let num = u16::from_le_bytes([peek[0], peek[1]]);
                let detected = if &peek[..6] == b"070701" {
                    Some(Fmt::Newc)
                } else if &peek[..6] == b"070707" {
                    Some(Fmt::Odc)
                } else if &peek[..6] == b"070702" {
                    self.crc_i = true;
                    Some(Fmt::Crc)
                } else if num == 0o70707 || num == 0o70707u16.swap_bytes() {
                    Some(Fmt::Bin)
                } else if peek.len() >= 512 && is_tar_header(peek) {
                    return Err(Stop::Fatal(tr!(
                        ctx,
                        "command.cpio.error.tar_unsupported",
                        "tar archives are not supported"
                    )));
                } else {
                    None
                };
                match detected {
                    Some(f) => {
                        self.fmt = Some(f);
                        break;
                    }
                    None => {
                        rd.toss(1)?;
                        skipped += 1;
                    }
                }
            }
        }
        let fmt = self.fmt.unwrap_or(Fmt::Bin);
        if fmt.tar_like() {
            return Err(Stop::Fatal(tr!(
                ctx,
                "command.cpio.error.tar_unsupported",
                "tar archives are not supported"
            )));
        }
        let mut magic = rd.take(6)?;
        loop {
            self.last_header_start = rd.pos - 6;
            let num = u16::from_le_bytes([magic[0], magic[1]]);
            let hit = match fmt {
                Fmt::Newc => magic == b"070701",
                Fmt::Crc => magic == b"070702",
                Fmt::Odc | Fmt::HpOdc => magic == b"070707",
                Fmt::Bin | Fmt::HpBin => num == 0o70707 || num == 0o70707u16.swap_bytes(),
                Fmt::Tar | Fmt::Ustar => false,
            };
            if hit {
                self.junk_warning(err, ctx, skipped)?;
                let mut warnings = Vec::new();
                let h = match fmt {
                    Fmt::Newc | Fmt::Crc => self.read_new_ascii(rd, &mut warnings, ctx)?,
                    Fmt::Odc | Fmt::HpOdc => self.read_old_ascii(rd, &mut warnings, ctx)?,
                    _ => self.read_binary(rd, &magic, err, ctx)?,
                };
                for w in warnings {
                    say(err, &w)?;
                }
                return Ok(h);
            }
            skipped += 1;
            magic.remove(0);
            magic.extend_from_slice(&rd.take(1)?);
        }
    }

    fn read_name(
        &mut self,
        rd: &mut Reader,
        h: &mut Hdr,
        len: u64,
        warnings: &mut Vec<String>,
        ctx: &Ctx,
    ) -> Result<(), Stop> {
        if len == 0 {
            warnings.push(tr!(
                ctx,
                "command.cpio.error.zero_length_name",
                "malformed header: file name of zero length"
            ));
            h.namesize = 0;
            return Ok(());
        }
        let (s, e) = rd.range(len)?;
        let bytes = &rd.data[s..e];
        if bytes[bytes.len() - 1] != 0 {
            warnings.push(tr!(
                ctx,
                "command.cpio.error.name_not_terminated",
                "malformed header: file name is not nul-terminated"
            ));
            h.namesize = 0;
            return Ok(());
        }
        h.name = String::from_utf8_lossy(&bytes[..bytes.len() - 1]).into_owned();
        h.namesize = len;
        Ok(())
    }

    fn read_new_ascii(
        &mut self,
        rd: &mut Reader,
        warnings: &mut Vec<String>,
        ctx: &Ctx,
    ) -> Result<Hdr, Stop> {
        let raw = rd.take(104)?;
        let field = |k: usize| &raw[k * 8..k * 8 + 8];
        let mut h = Hdr::default();
        let mut num = |k: usize| from_ascii(field(k), 4, warnings, ctx);
        h.ino = num(0);
        h.mode = num(1);
        h.uid = num(2);
        h.gid = num(3);
        h.nlink = num(4);
        h.mtime = num(5);
        h.filesize = num(6);
        h.dev_maj = num(7);
        h.dev_min = num(8);
        h.rdev_maj = num(9);
        h.rdev_min = num(10);
        let namesize = num(11);
        h.chksum = num(12);
        self.read_name(rd, &mut h, namesize, warnings, ctx)?;
        rd.skip_padding(Fmt::Newc, h.namesize + 110)?;
        Ok(h)
    }

    fn read_old_ascii(
        &mut self,
        rd: &mut Reader,
        warnings: &mut Vec<String>,
        ctx: &Ctx,
    ) -> Result<Hdr, Stop> {
        let raw = rd.take(70)?;
        let mut off = 0usize;
        let mut next = |digits: usize| {
            let v = from_ascii(&raw[off..off + digits], 3, warnings, ctx);
            off += digits;
            v
        };
        let dev = next(6);
        let mut h = Hdr {
            dev_maj: dev_major(dev),
            dev_min: dev_minor(dev),
            ..Hdr::default()
        };
        h.ino = next(6);
        h.mode = next(6);
        h.uid = next(6);
        h.gid = next(6);
        h.nlink = next(6);
        let rdev = next(6);
        h.rdev_maj = dev_major(rdev);
        h.rdev_min = dev_minor(rdev);
        h.mtime = next(11);
        let namesize = next(6);
        h.filesize = next(11);
        self.read_name(rd, &mut h, namesize, warnings, ctx)?;
        hp_device_fix(&mut h);
        Ok(h)
    }

    fn read_binary(
        &mut self,
        rd: &mut Reader,
        magic: &[u8],
        err: &mut dyn Write,
        ctx: &Ctx,
    ) -> Result<Hdr, Stop> {
        let rest = rd.take(20)?;
        let mut raw = magic.to_vec();
        raw.extend_from_slice(&rest);
        let mut words = [0u16; 13];
        for (k, w) in words.iter_mut().enumerate() {
            *w = u16::from_le_bytes([raw[2 * k], raw[2 * k + 1]]);
        }
        if words[0] == 0o70707u16.swap_bytes() {
            if !self.swap_warned {
                let msg = tr!(
                    ctx,
                    "command.cpio.warning.reverse_byte_order",
                    "warning: archive header has reverse byte-order"
                );
                say(err, &msg)?;
                self.swap_warned = true;
            }
            for w in words.iter_mut() {
                *w = w.swap_bytes();
            }
        }
        let dev = u64::from(words[1]);
        let rdev = u64::from(words[7]);
        let mut h = Hdr {
            dev_maj: dev_major(dev),
            dev_min: dev_minor(dev),
            ino: u64::from(words[2]),
            mode: u64::from(words[3]),
            uid: u64::from(words[4]),
            gid: u64::from(words[5]),
            nlink: u64::from(words[6]),
            rdev_maj: dev_major(rdev),
            rdev_min: dev_minor(rdev),
            mtime: (u64::from(words[8]) << 16) | u64::from(words[9]),
            filesize: (u64::from(words[11]) << 16) | u64::from(words[12]),
            ..Hdr::default()
        };
        let mut warnings = Vec::new();
        self.read_name(rd, &mut h, u64::from(words[10]), &mut warnings, ctx)?;
        for w in warnings {
            say(err, &w)?;
        }
        if h.namesize % 2 != 0 {
            rd.toss(1)?;
        }
        hp_device_fix(&mut h);
        Ok(h)
    }

    // ---------------- copy-out ----------------

    fn copy_out(
        &mut self,
        io: &mut Io,
        ctx: &Ctx,
        existing: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, Stop> {
        let mut out: Vec<u8> = Vec::new();
        let mut start_of_block = 0usize;
        if let Some(data) = existing {
            // process_copy_in() in append mode, then prepare_append()
            let mut rd = Reader::new(data);
            self.change_dir(io.stderr, ctx)?;
            loop {
                let h = self.read_header(&mut rd, io.stderr, ctx)?;
                if h.namesize != 0 && h.name == TRAILER_NAME {
                    break;
                }
                rd.toss(h.filesize)?;
                rd.skip_padding(self.fmt.unwrap_or(Fmt::Bin), h.filesize)?;
            }
            if self.o.dot {
                writeln!(io.stderr)?;
            }
            let header_start = self.last_header_start;
            let bs = self.o.io_block.max(1) as usize;
            start_of_block = header_start - header_start % bs;
            out.extend_from_slice(&rd.data[..header_start]);
        } else {
            self.change_dir(io.stderr, ctx)?;
        }
        let names = self.read_names(io.stdin)?;
        for input_name in names {
            if input_name.is_empty() {
                let msg = tr!(ctx, "command.cpio.warning.blank_line", "blank line ignored");
                say(io.stderr, &msg)?;
                continue;
            }
            let src = self.src_operand(&input_name);
            let meta = match fs_win::file_meta(ctx, &src, !self.o.deref) {
                Ok(m) => m,
                Err(code) => {
                    self.stat_error(io.stderr, ctx, &input_name, win_reason(code))?;
                    continue;
                }
            };
            let mut warnings = Vec::new();
            let stored = safer_name(
                &input_name,
                self.o.no_abs_paths,
                true,
                &mut self.prefixes,
                &mut warnings,
                ctx,
            );
            for w in warnings {
                say(io.stderr, &w)?;
            }
            // Do not read a Unix FIFO, socket or block device as a file.
            #[cfg(unix)]
            let kind = kind(u64::from(meta.unix_mode));
            #[cfg(not(unix))]
            let kind = if meta.is_symlink {
                CP_IFLNK
            } else if meta.is_dir {
                CP_IFDIR
            } else if meta.character_device {
                CP_IFCHR
            } else {
                CP_IFREG
            };
            let perms = match kind {
                CP_IFDIR => {
                    if meta.read_only {
                        0o555
                    } else {
                        0o755
                    }
                }
                CP_IFLNK => 0o777,
                CP_IFCHR => 0o666,
                _ => {
                    if meta.read_only {
                        0o444
                    } else {
                        0o644
                    }
                }
            };
            let ino = if self.o.renumber_inodes {
                let v = self.next_ino;
                self.next_ino += 1;
                v
            } else {
                0
            };
            let mut h = Hdr {
                ino,
                mode: kind | perms,
                uid: self.o.set_owner.unwrap_or(0),
                gid: self.o.set_group.unwrap_or(0),
                nlink: if kind == CP_IFDIR { 2 } else { 1 },
                mtime: meta.mtime.to_epoch().0.max(0) as u64,
                filesize: meta.size,
                name: stored,
                ..Hdr::default()
            };
            match kind {
                CP_IFREG => {
                    let path = fsutil::resolve(ctx, &src);
                    let mut content = match fs::read(&path) {
                        Ok(c) => c,
                        Err(e) => {
                            self.open_error(io.stderr, ctx, &input_name, fsutil::reason(&e))?;
                            continue;
                        }
                    };
                    if (content.len() as u64) < h.filesize {
                        let short = h.filesize - content.len() as u64;
                        let msg = tr!(
                            ctx,
                            "command.cpio.error.file_shrunk",
                            "File {name} shrunk by {count} bytes, padding with zeros",
                            name = input_name,
                            count = short
                        );
                        say(io.stderr, &msg)?;
                        content.resize(h.filesize as usize, 0);
                    } else if (content.len() as u64) > h.filesize {
                        let grew = content.len() as u64 - h.filesize;
                        let msg = tr!(
                            ctx,
                            "command.cpio.error.file_grew",
                            "File {name} grew, {count} new bytes not copied",
                            name = input_name,
                            count = grew
                        );
                        say(io.stderr, &msg)?;
                        content.truncate(h.filesize as usize);
                    }
                    if self.fmt == Some(Fmt::Crc) {
                        h.chksum = checksum(&content);
                    }
                    if !self.write_header(&mut out, &h, io.stderr, ctx)? {
                        continue;
                    }
                    out.extend_from_slice(&content);
                    self.pad_data(&mut out);
                    if self.o.reset_time {
                        let _ = fs_win::set_file_times(
                            ctx,
                            &src,
                            None,
                            Some(meta.atime),
                            Some(meta.mtime),
                            false,
                            false,
                        );
                    }
                }
                CP_IFDIR => {
                    h.filesize = 0;
                    if self.o.ignore_dirnlink {
                        h.nlink = 2;
                    }
                    if !self.write_header(&mut out, &h, io.stderr, ctx)? {
                        continue;
                    }
                }
                CP_IFLNK => {
                    let target = fs_win::read_symlink_target(&fs_win::api_path(ctx, &src));
                    let Some(target) = target else {
                        let msg = tr!(
                            ctx,
                            "command.cpio.warning.cannot_readlink",
                            "{name}: Cannot readlink",
                            name = input_name
                        );
                        say(io.stderr, &msg)?;
                        continue;
                    };
                    let mut warnings = Vec::new();
                    let target = safer_name(
                        &target,
                        self.o.no_abs_paths,
                        true,
                        &mut self.prefixes,
                        &mut warnings,
                        ctx,
                    );
                    for w in warnings {
                        say(io.stderr, &w)?;
                    }
                    h.filesize = target.len() as u64;
                    if !self.write_header(&mut out, &h, io.stderr, ctx)? {
                        continue;
                    }
                    out.extend_from_slice(target.as_bytes());
                    self.pad_data(&mut out);
                }
                _ => {
                    h.filesize = 0;
                    if !self.write_header(&mut out, &h, io.stderr, ctx)? {
                        continue;
                    }
                }
            }
            if self.o.verbose {
                writeln!(io.stderr, "{input_name}")?;
            }
            if self.o.dot {
                write!(io.stderr, ".")?;
            }
        }
        // The trailer (copyout.c:840-855).
        let trailer = Hdr {
            nlink: 1,
            name: TRAILER_NAME.to_string(),
            ..Hdr::default()
        };
        self.write_header(&mut out, &trailer, io.stderr, ctx)?;
        let bs = self.o.io_block.max(1) as usize;
        while ((out.len() - start_of_block) % bs) != 0 {
            out.push(0);
        }
        if self.o.dot {
            writeln!(io.stderr)?;
        }
        Ok(out)
    }

    // ---------------- copy-in ----------------

    fn copy_in(
        &mut self,
        io: &mut Io,
        ctx: &Ctx,
        cli_patterns: &[String],
        data: Vec<u8>,
    ) -> Result<(), Stop> {
        let mut patterns: Vec<String> = cli_patterns.to_vec();
        if let Some(pf) = self.o.pattern_file.clone() {
            match fs::read(fsutil::resolve(ctx, &pf)) {
                Ok(raw) => {
                    let mut lines: Vec<&[u8]> = raw.split(|&b| b == b'\n').collect();
                    if lines.last().is_some_and(|l| l.is_empty()) {
                        lines.pop();
                    }
                    for l in lines {
                        let mut s = String::from_utf8_lossy(l).into_owned();
                        if s.ends_with('\r') {
                            s.pop();
                        }
                        patterns.push(s);
                    }
                }
                Err(e) => {
                    return Err(Stop::Fatal(tr!(
                        ctx,
                        "command.cpio.error.cannot_open",
                        "{name}: Cannot open: {reason}",
                        name = pf,
                        reason = fsutil::reason(&e)
                    )))
                }
            }
        }
        let mut rename_in: Option<Box<dyn BufRead>> = None;
        let mut tty_out: Option<fs::File> = None;
        if let Some(batch) = self.o.rename_batch.clone() {
            match fs::File::open(fsutil::resolve(ctx, &batch)) {
                Ok(f) => rename_in = Some(Box::new(BufReader::new(f))),
                Err(e) => {
                    return Err(Stop::Fatal(format!("{batch}: {}", fsutil::reason(&e))));
                }
            }
        } else if self.o.rename {
            match open_tty() {
                Ok((i, o)) => {
                    rename_in = Some(Box::new(BufReader::new(i)));
                    tty_out = Some(o);
                }
                Err(e) => return Err(Stop::Fatal(format!("{TTY_NAME}: {}", fsutil::reason(&e)))),
            }
        }
        self.change_dir(io.stderr, ctx)?;
        let mut rd = Reader::new(data);
        loop {
            let mut h = self.read_header(&mut rd, io.stderr, ctx)?;
            let fmt = self.fmt.unwrap_or(Fmt::Bin);
            let skip = if h.namesize == 0 {
                true
            } else {
                if h.name == TRAILER_NAME {
                    break;
                }
                let mut warnings = Vec::new();
                h.name = safer_name(
                    &h.name,
                    self.o.no_abs_paths,
                    false,
                    &mut self.prefixes,
                    &mut warnings,
                    ctx,
                );
                for w in warnings {
                    say(io.stderr, &w)?;
                }
                if patterns.is_empty() {
                    false
                } else {
                    let mut skip = self.o.copy_matching;
                    for p in &patterns {
                        if skip != self.o.copy_matching {
                            break;
                        }
                        if fnmatch(p.as_bytes(), h.name.as_bytes(), false) {
                            skip = !self.o.copy_matching;
                        }
                    }
                    skip
                }
            };
            if skip {
                if h.nlink > 1 && fmt.newc_like() {
                    if !self.extract_for_skipped(io, ctx, &mut h, &mut rd)? {
                        rd.toss(h.filesize)?;
                        rd.skip_padding(fmt, h.filesize)?;
                    }
                } else {
                    rd.toss(h.filesize)?;
                    rd.skip_padding(fmt, h.filesize)?;
                }
            } else if self.o.table {
                self.list_file(io, ctx, &h, &mut rd)?;
            } else if self.o.only_verify_crc {
                if kind(h.mode) == CP_IFLNK {
                    rd.toss(h.filesize)?;
                    rd.skip_padding(fmt, h.filesize)?;
                    continue;
                }
                let (s, e) = rd.range(h.filesize)?;
                let crc = if self.crc_i {
                    checksum(&rd.data[s..e])
                } else {
                    0
                };
                rd.skip_padding(fmt, h.filesize)?;
                if crc != h.chksum {
                    self.checksum_error(io.stderr, ctx, &h.name, crc, h.chksum)?;
                }
                if self.o.verbose {
                    writeln!(io.stderr, "{}", h.name)?;
                }
                if self.o.dot {
                    write!(io.stderr, ".")?;
                }
            } else {
                if let Some(src) = rename_in.as_mut() {
                    if let Some(out) = tty_out.as_mut() {
                        write!(out, "rename {} -> ", h.name)?;
                        out.flush()?;
                    }
                    let mut line = String::new();
                    let got = src.read_line(&mut line).unwrap_or(0);
                    let new_name = line.trim_end_matches(['\n', '\r']);
                    if got == 0 || new_name.is_empty() {
                        rd.toss(h.filesize)?;
                        rd.skip_padding(fmt, h.filesize)?;
                        continue;
                    }
                    h.name = new_name.to_string();
                }
                self.copyin_file(io, ctx, &h, &mut rd)?;
                if self.o.verbose {
                    writeln!(io.stderr, "{}", h.name)?;
                }
                if self.o.dot {
                    write!(io.stderr, ".")?;
                }
            }
        }
        if self.o.dot {
            writeln!(io.stderr)?;
        }
        self.replace_symlink_placeholders(io.stderr, ctx)?;
        if self.fmt.is_some_and(Fmt::newc_like) {
            self.create_final_defers(io.stderr, ctx)?;
        }
        let bs = self.o.io_block.max(1) as usize;
        let read = rd.furthest.div_ceil(bs) * bs;
        self.report_blocks(io.stderr, read.min(rd.data.len()) as u64)?;
        Ok(())
    }

    fn checksum_error(
        &self,
        err: &mut dyn Write,
        ctx: &Ctx,
        name: &str,
        got: u64,
        want: u64,
    ) -> std::io::Result<()> {
        let msg = tr!(
            ctx,
            "command.cpio.error.checksum_mismatch",
            "{name}: checksum error (0x{got}, should be 0x{want})",
            name = name,
            got = format!("{got:x}"),
            want = format!("{want:x}")
        );
        say(err, &msg)
    }

    /// list_file(): the name (or long_format() with -v), then the data is
    /// skipped; --only-verify-crc checks the crc sum on the way.
    fn list_file(&mut self, io: &mut Io, ctx: &Ctx, h: &Hdr, rd: &mut Reader) -> Result<(), Stop> {
        let fmt = self.fmt.unwrap_or(Fmt::Bin);
        if self.o.verbose {
            if kind(h.mode) == CP_IFLNK {
                let (s, e) = rd.range(h.filesize)?;
                let link = String::from_utf8_lossy(&rd.data[s..e]).into_owned();
                rd.skip_padding(fmt, h.filesize)?;
                let line = self.long_format(h, Some(&link));
                io.stdout.write_all(line.as_bytes())?;
                return Ok(());
            }
            let line = self.long_format(h, None);
            io.stdout.write_all(line.as_bytes())?;
        } else {
            io.stdout.write_all(h.name.as_bytes())?;
            io.stdout.write_all(&[self.o.name_end])?;
        }
        let (s, e) = rd.range(h.filesize)?;
        let crc = if self.crc_i && self.o.only_verify_crc {
            checksum(&rd.data[s..e])
        } else {
            0
        };
        rd.skip_padding(fmt, h.filesize)?;
        if self.o.only_verify_crc && kind(h.mode) != CP_IFLNK && crc != h.chksum {
            self.checksum_error(io.stderr, ctx, &h.name, crc, h.chksum)?;
        }
        Ok(())
    }

    /// copyin.c long_format().
    fn long_format(&mut self, h: &Hdr, link: Option<&str>) -> String {
        let mut s = format!("{} {:>3} ", mode_string(h.mode), h.nlink);
        if self.o.numeric_uid {
            s.push_str(&format!("{:<8} {:<8} ", h.uid, h.gid));
        } else {
            s.push_str(&format!(
                "{:<8.8} {:<8.8} ",
                h.uid.to_string(),
                h.gid.to_string()
            ));
        }
        let t = kind(h.mode);
        if t == CP_IFCHR || t == CP_IFBLK {
            s.push_str(&format!("{:>3}, {:>3} ", h.rdev_maj, h.rdev_min));
        } else {
            s.push_str(&format!("{:>8} ", h.filesize));
        }
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let when = h.mtime as i64;
        if self.now < when {
            self.now = now_secs();
        }
        let six_months_ago = self.now - 31_556_952 / 2;
        let recent = six_months_ago < when && when < self.now;
        let (y, m, d, hh, mm) = local_fields(when);
        let mon = MONTHS[(m.saturating_sub(1) as usize).min(11)];
        if recent {
            s.push_str(&format!("{mon} {d:>2} {hh:02}:{mm:02} "));
        } else {
            s.push_str(&format!("{mon} {d:>2}  {y} "));
        }
        s.push_str(&h.name);
        if let Some(l) = link {
            s.push_str(" -> ");
            s.push_str(l);
        }
        s.push('\n');
        s
    }

    /// try_existing_file().
    fn try_existing(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        h: &Hdr,
        target: &str,
    ) -> std::io::Result<Existing> {
        let Ok(m) = fs_win::file_meta(ctx, target, true) else {
            return Ok(Existing::Absent);
        };
        if m.is_dir && !m.is_symlink && kind(h.mode) == CP_IFDIR {
            return Ok(Existing::Dir);
        }
        let existing_mtime = m.mtime.to_epoch().0;
        if !self.o.unconditional && (h.mtime as i64) <= existing_mtime {
            let msg = tr!(
                ctx,
                "command.cpio.error.not_created_newer",
                "{name} not created: newer or same age version exists",
                name = h.name
            );
            say(err, &msg)?;
            return Ok(Existing::Skip);
        }
        let path = fsutil::resolve(ctx, target);
        let removed = if m.is_dir && !m.is_symlink {
            fs::remove_dir(&path)
        } else {
            fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))
        };
        if let Err(e) = removed {
            let msg = tr!(
                ctx,
                "command.cpio.error.cannot_remove",
                "cannot remove current {name}: {reason}",
                name = h.name,
                reason = fsutil::reason(&e)
            );
            say(err, &msg)?;
            return Ok(Existing::Skip);
        }
        Ok(Existing::Absent)
    }

    /// copyin_file().
    fn copyin_file(
        &mut self,
        io: &mut Io,
        ctx: &Ctx,
        h: &Hdr,
        rd: &mut Reader,
    ) -> Result<(), Stop> {
        let fmt = self.fmt.unwrap_or(Fmt::Bin);
        let target = self.target_operand(ctx, &h.name);
        let mut existing_dir = false;
        if !self.o.to_stdout {
            match self.try_existing(io.stderr, ctx, h, &target)? {
                Existing::Skip => {
                    rd.toss(h.filesize)?;
                    rd.skip_padding(fmt, h.filesize)?;
                    return Ok(());
                }
                Existing::Dir => existing_dir = true,
                Existing::Absent => {}
            }
        }
        match kind(h.mode) {
            CP_IFREG => self.copyin_regular(io, ctx, h, &target, rd)?,
            CP_IFDIR => self.create_dir(io.stderr, ctx, h, &target, existing_dir)?,
            CP_IFCHR | CP_IFBLK | CP_IFSOCK | CP_IFIFO => {
                self.copyin_device(io.stderr, ctx, h, &target)?
            }
            CP_IFLNK => self.copyin_link(io.stderr, ctx, h, &target, rd)?,
            _ => {
                let msg = tr!(
                    ctx,
                    "command.cpio.error.unknown_file_type",
                    "{name}: unknown file type",
                    name = h.name
                );
                say(io.stderr, &msg)?;
                rd.toss(h.filesize)?;
                rd.skip_padding(fmt, h.filesize)?;
            }
        }
        Ok(())
    }

    /// link_to_name(): hard-link `link` to the existing `target`.
    fn link_to_name(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        link: &str,
        target: &str,
    ) -> std::io::Result<bool> {
        let mut res = fs_win::hard_link(ctx, target, link);
        if res.is_err() && self.o.create_dir {
            self.create_all_directories(err, ctx, link)?;
            res = fs_win::hard_link(ctx, target, link);
        }
        match res {
            Ok(()) => {
                if self.o.verbose {
                    let msg = tr!(
                        ctx,
                        "command.cpio.verbose.linked",
                        "{target} linked to {link}",
                        target = target,
                        link = link
                    );
                    say(err, &msg)?;
                }
                Ok(true)
            }
            Err(code) => {
                if self.o.link {
                    let msg = tr!(
                        ctx,
                        "command.cpio.error.cannot_link",
                        "cannot link {target} to {link}: {reason}",
                        target = target,
                        link = link,
                        reason = win_reason(code)
                    );
                    say(err, &msg)?;
                }
                Ok(false)
            }
        }
    }

    /// link_to_maj_min_ino(): link to an earlier member with the same
    /// identity, or remember this one.
    fn link_to_maj_min_ino(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        target: &str,
        key: (u64, u64, u64),
    ) -> std::io::Result<bool> {
        match self.inodes.get(&key).cloned() {
            Some(first) => self.link_to_name(err, ctx, target, &first),
            None => {
                self.inodes.insert(key, target.to_string());
                Ok(false)
            }
        }
    }

    fn copyin_regular(
        &mut self,
        io: &mut Io,
        ctx: &Ctx,
        h: &Hdr,
        target: &str,
        rd: &mut Reader,
    ) -> Result<(), Stop> {
        let fmt = self.fmt.unwrap_or(Fmt::Bin);
        let key = (h.dev_maj, h.dev_min, h.ino);
        if !self.o.to_stdout && h.nlink > 1 {
            if fmt.newc_like() && h.filesize == 0 {
                self.defers.push((h.clone(), target.to_string()));
                rd.skip_padding(fmt, 0)?;
                return Ok(());
            }
            if self.link_to_maj_min_ino(io.stderr, ctx, target, key)? {
                rd.toss(h.filesize)?;
                rd.skip_padding(fmt, h.filesize)?;
                return Ok(());
            }
        }
        let (s, e) = rd.range(h.filesize)?;
        let mut data = rd.data[s..e].to_vec();
        let crc = if self.crc_i { checksum(&data) } else { 0 };
        let mut halfwords = false;
        if self.o.swap_halfwords {
            if h.filesize % 4 == 0 {
                halfwords = true;
            } else {
                let msg = tr!(
                    ctx,
                    "command.cpio.error.swap_halfwords_odd",
                    "cannot swap halfwords of {name}: odd number of halfwords",
                    name = h.name
                );
                say(io.stderr, &msg)?;
            }
        }
        let mut bytes = false;
        if self.o.swap_bytes {
            if h.filesize % 2 == 0 {
                bytes = true;
            } else {
                let msg = tr!(
                    ctx,
                    "command.cpio.error.swap_bytes_odd",
                    "cannot swap bytes of {name}: odd number of bytes",
                    name = h.name
                );
                say(io.stderr, &msg)?;
            }
        }
        if halfwords {
            swap_halfwords(&mut data);
        }
        if bytes {
            swap_bytes(&mut data);
        }
        if self.o.to_stdout {
            io.stdout.write_all(&data)?;
            if fmt == Fmt::Crc && crc != h.chksum {
                self.checksum_error(io.stderr, ctx, &h.name, crc, h.chksum)?;
            }
            rd.skip_padding(fmt, h.filesize)?;
            return Ok(());
        }
        let path = fsutil::resolve(ctx, target);
        let mut written = write_member(&path, &data, self.o.sparse);
        if written.is_err() && self.o.create_dir {
            self.create_all_directories(io.stderr, ctx, target)?;
            written = write_member(&path, &data, self.o.sparse);
        }
        if let Err(e) = written {
            self.open_error(io.stderr, ctx, &h.name, fsutil::reason(&e))?;
            rd.skip_padding(fmt, h.filesize)?;
            return Ok(());
        }
        self.set_perms(io.stderr, ctx, h, target, false)?;
        if fmt == Fmt::Crc && crc != h.chksum {
            self.checksum_error(io.stderr, ctx, &h.name, crc, h.chksum)?;
        }
        rd.skip_padding(fmt, h.filesize)?;
        if h.nlink > 1 && fmt.newc_like() {
            self.create_defered_links(io.stderr, ctx, key, target)?;
        }
        Ok(())
    }

    /// set_perms(): mode -> read-only attribute, -m -> the stored mtime.
    fn set_perms(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        h: &Hdr,
        target: &str,
        is_dir: bool,
    ) -> std::io::Result<()> {
        let path = fsutil::resolve(ctx, target);
        // Never derive a SID from untrusted archive metadata. Only -R
        // supplies identities, and the final component must not be followed.
        if self.o.set_owner.is_some() || self.o.set_group.is_some() {
            let missing = self.o.set_owner.is_some() != self.o.owner_sid.is_some()
                || self.o.set_group.is_some() != self.o.group_sid.is_some();
            let status = if missing {
                Err(1332)
            } else {
                crate::chown::set_owner_group_link(
                    &path,
                    self.o.owner_sid.as_deref(),
                    self.o.group_sid.as_deref(),
                )
            };
            if let Err(code) = status {
                let msg = tr!(
                    ctx,
                    "command.cpio.error.chown",
                    "Cannot chown {name}: {reason}",
                    name = target,
                    reason = fs_win::win32_reason(code)
                );
                self.error(err, &msg)?;
            }
        }
        if self.o.retain_time {
            let ft = fs_win::FileTime::from_epoch(h.mtime as i64, 0);
            let _ = fs_win::set_file_times(ctx, target, None, Some(ft), Some(ft), is_dir, false);
        }
        if !is_dir && (h.mode & 0o200) == 0 {
            if let Ok(meta) = fs::metadata(&path) {
                let mut p = meta.permissions();
                p.set_readonly(true);
                let _ = fs::set_permissions(&path, p);
            }
        }
        Ok(())
    }

    fn create_defered_links(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        key: (u64, u64, u64),
        target: &str,
    ) -> std::io::Result<()> {
        let mut keep = Vec::new();
        for (d, d_target) in std::mem::take(&mut self.defers) {
            if (d.dev_maj, d.dev_min, d.ino) == key {
                if fs_win::hard_link(ctx, target, &d_target).is_err() {
                    let msg = tr!(
                        ctx,
                        "command.cpio.error.cannot_link_plain",
                        "cannot link {target} to {link}",
                        target = d.name,
                        link = target
                    );
                    say(err, &msg)?;
                }
            } else {
                keep.push((d, d_target));
            }
        }
        self.defers = keep;
        Ok(())
    }

    /// create_defered_links_to_skipped(): a skipped member may carry the data
    /// of links that were not skipped.
    fn extract_for_skipped(
        &mut self,
        io: &mut Io,
        ctx: &Ctx,
        h: &mut Hdr,
        rd: &mut Reader,
    ) -> Result<bool, Stop> {
        if h.filesize == 0 {
            return Ok(false);
        }
        let key = (h.dev_maj, h.dev_min, h.ino);
        let Some(pos) = self
            .defers
            .iter()
            .position(|(d, _)| (d.dev_maj, d.dev_min, d.ino) == key)
        else {
            return Ok(false);
        };
        let (d, d_target) = self.defers.remove(pos);
        h.name = d.name;
        self.copyin_regular(io, ctx, h, &d_target, rd)?;
        Ok(true)
    }

    /// create_final_defers(): links whose data never came are empty files.
    fn create_final_defers(&mut self, err: &mut dyn Write, ctx: &Ctx) -> std::io::Result<()> {
        for (d, d_target) in std::mem::take(&mut self.defers) {
            let key = (d.dev_maj, d.dev_min, d.ino);
            if self.link_to_maj_min_ino(err, ctx, &d_target, key)? {
                continue;
            }
            let path = fsutil::resolve(ctx, &d_target);
            let mut made = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path);
            if made.is_err() && self.o.create_dir {
                self.create_all_directories(err, ctx, &d_target)?;
                made = fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(&path);
            }
            match made {
                Ok(_) => self.set_perms(err, ctx, &d, &d_target, false)?,
                Err(e) => self.open_error(err, ctx, &d.name, fsutil::reason(&e))?,
            }
        }
        Ok(())
    }

    /// cpio_create_dir().
    fn create_dir(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        h: &Hdr,
        target: &str,
        existing_dir: bool,
    ) -> std::io::Result<()> {
        if self.o.to_stdout {
            return Ok(());
        }
        let trimmed = target.trim_end_matches(['/', '\\']);
        let target = if trimmed.is_empty() { target } else { trimmed };
        if h.name.trim_end_matches('/') == "." {
            return Ok(());
        }
        let path = fsutil::resolve(ctx, target);
        let mut res = if existing_dir {
            Ok(())
        } else {
            fs::create_dir(&path)
        };
        if res.is_err() && self.o.create_dir {
            self.create_all_directories(err, ctx, target)?;
            res = fs::create_dir(&path);
        }
        if let Err(e) = res {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                let msg = tr!(
                    ctx,
                    "command.cpio.error.cannot_mkdir",
                    "{name}: Cannot mkdir: {reason}",
                    name = h.name,
                    reason = fsutil::reason(&e)
                );
                return self.error(err, &msg);
            }
            if !fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                let msg = tr!(
                    ctx,
                    "command.cpio.error.not_a_directory",
                    "{name} is not a directory",
                    name = h.name
                );
                return say(err, &msg);
            }
        }
        self.set_perms(err, ctx, h, target, true)?;
        Ok(())
    }

    /// copyin_device(): Windows has no mknod().
    fn copyin_device(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        h: &Hdr,
        target: &str,
    ) -> std::io::Result<()> {
        if self.o.to_stdout {
            return Ok(());
        }
        if h.nlink > 1
            && self.link_to_maj_min_ino(err, ctx, target, (h.dev_maj, h.dev_min, h.ino))?
        {
            return Ok(());
        }
        let msg = tr!(
            ctx,
            "command.cpio.error.cannot_mknod",
            "{name}: Cannot mknod: {reason}",
            name = h.name,
            reason = "Operation not permitted"
        );
        self.error(err, &msg)
    }

    fn make_symlink(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        link_text: &str,
        target: &str,
    ) -> std::io::Result<Result<(), u32>> {
        let base = fsutil::resolve(ctx, target);
        let points_to_dir = base
            .parent()
            .map(|p| p.join(link_text.replace('/', "\\")))
            .is_some_and(|p| p.is_dir());
        let mut res = fs_win::create_symlink(ctx, link_text, target, points_to_dir);
        if res.is_err() && self.o.create_dir {
            self.create_all_directories(err, ctx, target)?;
            res = fs_win::create_symlink(ctx, link_text, target, points_to_dir);
        }
        Ok(res)
    }

    fn symlink_error(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        name: &str,
        link_text: &str,
        code: u32,
    ) -> std::io::Result<()> {
        let msg = tr!(
            ctx,
            "command.cpio.error.cannot_symlink",
            "{name}: Cannot create symlink to '{target}': {reason}",
            name = name,
            target = link_text,
            reason = win_reason(code)
        );
        self.error(err, &msg)
    }

    /// copyin_link(): symbolic links (delayed behind a placeholder with
    /// --no-absolute-filenames, like copyin.c symlink_placeholder()).
    fn copyin_link(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
        h: &Hdr,
        target: &str,
        rd: &mut Reader,
    ) -> Result<(), Stop> {
        let fmt = self.fmt.unwrap_or(Fmt::Bin);
        let (s, e) = rd.range(h.filesize)?;
        let link_text = String::from_utf8_lossy(&rd.data[s..e]).into_owned();
        rd.skip_padding(fmt, h.filesize)?;
        if self.o.to_stdout {
            return Ok(());
        }
        if self.o.no_abs_paths {
            let path = fsutil::resolve(ctx, target);
            let mut made = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path);
            if made.is_err() && self.o.create_dir {
                self.create_all_directories(err, ctx, target)?;
                made = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path);
            }
            match made {
                Ok(_) => self.placeholders.push(Placeholder {
                    target: target.to_string(),
                    link: link_text,
                    mtime: h.mtime,
                }),
                Err(e) => self.open_error(err, ctx, &h.name, fsutil::reason(&e))?,
            }
            return Ok(());
        }
        match self.make_symlink(err, ctx, &link_text, target)? {
            Ok(()) => {
                if self.o.retain_time {
                    let ft = fs_win::FileTime::from_epoch(h.mtime as i64, 0);
                    let _ =
                        fs_win::set_file_times(ctx, target, None, Some(ft), Some(ft), false, true);
                }
            }
            Err(code) => self.symlink_error(err, ctx, &h.name, &link_text, code)?,
        }
        Ok(())
    }

    /// replace_symlink_placeholders().
    fn replace_symlink_placeholders(
        &mut self,
        err: &mut dyn Write,
        ctx: &Ctx,
    ) -> std::io::Result<()> {
        for ph in std::mem::take(&mut self.placeholders) {
            let path = fsutil::resolve(ctx, &ph.target);
            let still_empty =
                fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == 0);
            if !still_empty {
                continue;
            }
            if fs::remove_file(&path).is_err() {
                continue;
            }
            match self.make_symlink(err, ctx, &ph.link, &ph.target)? {
                Ok(()) => {
                    if self.o.retain_time {
                        let ft = fs_win::FileTime::from_epoch(ph.mtime as i64, 0);
                        let _ = fs_win::set_file_times(
                            ctx,
                            &ph.target,
                            None,
                            Some(ft),
                            Some(ft),
                            false,
                            true,
                        );
                    }
                }
                Err(code) => {
                    let name = ph.target.clone();
                    self.symlink_error(err, ctx, &name, &ph.link, code)?;
                }
            }
        }
        Ok(())
    }

    // ---------------- copy-pass ----------------

    fn copy_pass(&mut self, io: &mut Io, ctx: &Ctx, dest: &str) -> Result<(), Stop> {
        self.change_dir(io.stderr, ctx)?;
        let names = self.read_names(io.stdin)?;
        let mut copied: u64 = 0;
        for input_name in names {
            if input_name.is_empty() {
                let msg = tr!(ctx, "command.cpio.warning.blank_line", "blank line ignored");
                say(io.stderr, &msg)?;
                continue;
            }
            if input_name == "." || input_name == "./" {
                continue;
            }
            let src = self.src_operand(&input_name);
            let meta = match fs_win::file_meta(ctx, &src, !self.o.deref) {
                Ok(m) => m,
                Err(code) => {
                    self.stat_error(io.stderr, ctx, &input_name, win_reason(code))?;
                    continue;
                }
            };
            // copypass.c: DEST + "/" + the name without leading slashes.
            let out_name = format!("{dest}/{}", input_name.trim_start_matches('/'));
            let mut existing_dir = false;
            if let Ok(om) = fs_win::file_meta(ctx, &out_name, true) {
                let src_mtime = meta.mtime.to_epoch().0;
                let out_mtime = om.mtime.to_epoch().0;
                if om.is_dir && !om.is_symlink && meta.is_dir {
                    existing_dir = true;
                } else if !self.o.unconditional && src_mtime <= out_mtime {
                    let msg = tr!(
                        ctx,
                        "command.cpio.error.not_created_newer",
                        "{name} not created: newer or same age version exists",
                        name = out_name
                    );
                    say(io.stderr, &msg)?;
                    continue;
                } else {
                    let path = fsutil::resolve(ctx, &out_name);
                    let removed = if om.is_dir && !om.is_symlink {
                        fs::remove_dir(&path)
                    } else {
                        fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))
                    };
                    if let Err(e) = removed {
                        let msg = tr!(
                            ctx,
                            "command.cpio.error.cannot_remove",
                            "cannot remove current {name}: {reason}",
                            name = out_name,
                            reason = fsutil::reason(&e)
                        );
                        say(io.stderr, &msg)?;
                        continue;
                    }
                }
            }
            let mtime = meta.mtime.to_epoch().0.max(0) as u64;
            #[cfg(unix)]
            let special = kind(u64::from(meta.unix_mode)) != CP_IFREG;
            #[cfg(not(unix))]
            let special = meta.character_device;
            if meta.is_symlink {
                let Some(link_text) = fs_win::read_symlink_target(&fs_win::api_path(ctx, &src))
                else {
                    let msg = tr!(
                        ctx,
                        "command.cpio.error.cannot_readlink",
                        "{name}: Cannot readlink",
                        name = input_name
                    );
                    self.error(io.stderr, &msg)?;
                    continue;
                };
                match self.make_symlink(io.stderr, ctx, &link_text, &out_name)? {
                    Ok(()) => {
                        if self.o.retain_time {
                            let _ = fs_win::set_file_times(
                                ctx,
                                &out_name,
                                None,
                                Some(meta.atime),
                                Some(meta.mtime),
                                false,
                                true,
                            );
                        }
                    }
                    Err(code) => {
                        self.symlink_error(io.stderr, ctx, &out_name, &link_text, code)?;
                        continue;
                    }
                }
            } else if meta.is_dir {
                let perms = if meta.read_only { 0o555 } else { 0o755 };
                let h = Hdr {
                    mode: CP_IFDIR | perms,
                    mtime,
                    name: out_name.clone(),
                    ..Hdr::default()
                };
                self.create_dir(io.stderr, ctx, &h, &out_name, existing_dir)?;
            } else if special {
                let msg = tr!(
                    ctx,
                    "command.cpio.error.cannot_mknod",
                    "{name}: Cannot mknod: {reason}",
                    name = out_name,
                    reason = "Operation not permitted"
                );
                self.error(io.stderr, &msg)?;
                continue;
            } else {
                let mut linked = false;
                if self.o.link {
                    linked = self.link_to_name(io.stderr, ctx, &out_name, &src)?;
                }
                if !linked && meta.links > 1 {
                    let key = (u64::from(meta.volume_serial), 0, meta.index);
                    linked = self.link_to_maj_min_ino(io.stderr, ctx, &out_name, key)?;
                }
                if !linked {
                    let content = match fs::read(fsutil::resolve(ctx, &src)) {
                        Ok(c) => c,
                        Err(e) => {
                            self.open_error(io.stderr, ctx, &input_name, fsutil::reason(&e))?;
                            continue;
                        }
                    };
                    let out_path = fsutil::resolve(ctx, &out_name);
                    let mut written = write_member(&out_path, &content, self.o.sparse);
                    if written.is_err() && self.o.create_dir {
                        self.create_all_directories(io.stderr, ctx, &out_name)?;
                        written = write_member(&out_path, &content, self.o.sparse);
                    }
                    if let Err(e) = written {
                        self.open_error(io.stderr, ctx, &out_name, fsutil::reason(&e))?;
                        continue;
                    }
                    copied += content.len() as u64;
                    let perms = if meta.read_only { 0o444 } else { 0o644 };
                    let h = Hdr {
                        mode: CP_IFREG | perms,
                        mtime,
                        ..Hdr::default()
                    };
                    self.set_perms(io.stderr, ctx, &h, &out_name, false)?;
                    if self.o.reset_time {
                        let _ = fs_win::set_file_times(
                            ctx,
                            &src,
                            None,
                            Some(meta.atime),
                            Some(meta.mtime),
                            false,
                            false,
                        );
                        let _ = fs_win::set_file_times(
                            ctx,
                            &out_name,
                            None,
                            Some(meta.atime),
                            Some(meta.mtime),
                            false,
                            false,
                        );
                    }
                }
            }
            if self.o.verbose {
                writeln!(io.stderr, "{out_name}")?;
            }
            if self.o.dot {
                write!(io.stderr, ".")?;
            }
        }
        if self.o.dot {
            writeln!(io.stderr)?;
        }
        self.report_blocks(io.stderr, copied)?;
        Ok(())
    }
}

/// The HP/UX cpio device quirk (read_in_old_ascii/read_in_binary).
fn hp_device_fix(h: &mut Hdr) {
    if matches!(kind(h.mode), CP_IFCHR | CP_IFBLK | CP_IFSOCK | CP_IFIFO)
        && h.filesize != 0
        && h.rdev_maj == 0
        && h.rdev_min == 1
    {
        h.rdev_maj = dev_major(h.filesize);
        h.rdev_min = dev_minor(h.filesize);
        h.filesize = 0;
    }
}

/// tar.c is_tar_header(): the 8-byte checksum field matches the header sum.
fn is_tar_header(block: &[u8]) -> bool {
    if block.len() < 512 {
        return false;
    }
    let field = &block[148..156];
    let digits: String = field
        .iter()
        .take_while(|&&c| c != 0 && c != b' ')
        .map(|&c| c as char)
        .collect();
    let digits = digits.trim_start();
    let Ok(stored) = u64::from_str_radix(digits, 8) else {
        return false;
    };
    let sum: u64 = block[..512]
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                u64::from(b)
            }
        })
        .sum();
    sum == stored
}

#[cfg(windows)]
const TTY_NAME: &str = "CON";
#[cfg(not(windows))]
const TTY_NAME: &str = "/dev/tty";

/// The rename prompt's console pair (copyin.c opens TTY_NAME twice).
fn open_tty() -> std::io::Result<(fs::File, fs::File)> {
    #[cfg(windows)]
    {
        let input = fs::File::open("CONIN$")?;
        let output = fs::OpenOptions::new().write(true).open("CONOUT$")?;
        Ok((input, output))
    }
    #[cfg(not(windows))]
    {
        let input = fs::File::open("/dev/tty")?;
        let output = fs::OpenOptions::new().write(true).open("/dev/tty")?;
        Ok((input, output))
    }
}

fn usage_fail(io: &mut Io, ctx: &Ctx, msg: &str) -> CmdResult {
    writeln!(io.stderr, "cpio: {msg}")?;
    writeln!(io.stderr, "{}", argp_try(ctx))?;
    Ok(PAXEXIT_FAILURE)
}

// A disk-full error on an ordinary file is not an invitation to
// reopen it. Only named Windows tape devices have reel semantics here.
fn tape_name(name: &str) -> bool {
    let Some(prefix) = name.get(..8) else {
        return false;
    };
    prefix.eq_ignore_ascii_case(r"\\.\TAPE")
        && name.len() > 8
        && name[8..].bytes().all(|b| b.is_ascii_digit())
}

fn tape_prompt(
    message: &str,
    reel: u64,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> std::io::Result<()> {
    output.write_all(message.replacen("%d", &reel.to_string(), 1).as_bytes())?;
    output.flush()?;
    let mut line = Vec::new();
    if input.read_until(b'\n', &mut line)? == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

// Close the old handle before waiting for a media change. Retry only
// ERROR_END_OF_MEDIA, with the unconsumed portion of the current record.
fn tape_io<T>(
    mut open: impl FnMut() -> std::io::Result<T>,
    mut change: impl FnMut(u64) -> std::io::Result<()>,
    mut record: impl FnMut(&mut T) -> std::io::Result<bool>,
) -> std::io::Result<()> {
    let mut device = open()?;
    let mut reel = 1;
    loop {
        match record(&mut device) {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(e) if e.raw_os_error() == Some(1100) => {
                drop(device);
                reel += 1;
                change(reel)?;
                device = open()?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

fn transfer_tape(
    name: &str,
    message: &str,
    block: u64,
    contents: &mut Vec<u8>,
    writing: bool,
) -> std::io::Result<()> {
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    let block = usize::try_from(block)
        .ok()
        .filter(|b| (1..=u32::MAX as usize).contains(b))
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut scratch = Vec::new();
    if !writing {
        scratch
            .try_reserve_exact(block)
            .map_err(|_| std::io::ErrorKind::OutOfMemory)?;
        scratch.resize(block, 0u8);
    }
    let mut pos = 0usize;
    tape_io(
        || {
            let mut opts = fs::OpenOptions::new();
            opts.read(true).write(writing);
            #[cfg(windows)]
            opts.share_mode(0);
            opts.open(name)
        },
        |reel| {
            let (input, mut output) = open_tty()?;
            tape_prompt(message, reel, &mut BufReader::new(input), &mut output)
        },
        |dev| {
            if writing {
                if pos == contents.len() {
                    return Ok(false);
                }
                let end = contents.len().min(pos.saturating_add(block - pos % block));
                let n = dev.write(&contents[pos..end])?;
                if n == 0 {
                    return Err(std::io::ErrorKind::WriteZero.into());
                }
                pos += n;
            } else {
                match dev.read(&mut scratch) {
                    Ok(0) => return Ok(false),
                    Ok(n) => contents.extend_from_slice(&scratch[..n]),
                    // ERROR_FILEMARK_DETECTED or ERROR_NO_DATA_DETECTED
                    Err(e) if matches!(e.raw_os_error(), Some(1101 | 1104)) => return Ok(false),
                    Err(e) => return Err(e),
                }
            }
            Ok(true)
        },
    )
}

pub fn cpio_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut o = Opts::default();
    let mut parser = Getopt::new(&argv);
    while let Some(item) = parser.next_opt() {
        let (key, arg) = match item {
            Ok(kv) => kv,
            Err(e) => {
                writeln!(io.stderr, "cpio: {}", getopt_message(ctx, &e))?;
                writeln!(io.stderr, "{}", argp_try(ctx))?;
                return Ok(ARGP_ERR_EXIT);
            }
        };
        match apply_option(ctx, &mut o, key, arg) {
            Ok(()) => {}
            Err(OptStop::Usage(msg)) => return usage_fail(io, ctx, &msg),
            Err(OptStop::Print(text)) => {
                io.stdout.write_all(text.as_bytes())?;
                return Ok(0);
            }
        }
    }
    let operands = std::mem::take(&mut parser.operands);
    if let Err(msg) = check_usage(ctx, &mut o, &operands) {
        return usage_fail(io, ctx, &msg);
    }
    let mode = o.mode.unwrap_or(Mode::In);
    if o.archive_name.is_some() && mode == Mode::Pass {
        let msg = tr!(
            ctx,
            "command.cpio.error.f_only_with_create_or_extract",
            "-F can be used only with --create or --extract"
        );
        writeln!(io.stderr, "cpio: {msg}")?;
        return Ok(PAXEXIT_FAILURE);
    }
    if let Some(f) = o.format.filter(|f| f.tar_like()) {
        let op = if mode == Mode::Out {
            "--create"
        } else {
            "--extract"
        };
        let msg = tr!(
            ctx,
            "command.cpio.error.format_unsupported",
            "archive format '{format}' is not supported for {operation}",
            format = f.name(),
            operation = op
        );
        writeln!(io.stderr, "cpio: {msg}")?;
        return Ok(PAXEXIT_FAILURE);
    }
    let cannot_open = |io: &mut Io, name: &str, e: &std::io::Error| -> CmdResult {
        let msg = tr!(
            ctx,
            "command.cpio.error.cannot_open_archive",
            "Cannot open {name}: {reason}",
            name = name,
            reason = fsutil::reason(e)
        );
        writeln!(io.stderr, "cpio: {msg}")?;
        Ok(PAXEXIT_FAILURE)
    };
    let archive_name = o.archive_name.clone();
    let tape = archive_name
        .as_deref()
        .filter(|n| cfg!(windows) && tape_name(n) && !o.append)
        .zip(o.media_message.clone());
    let mut cp = Cpio::new(o);
    let result = match mode {
        Mode::In => {
            let data = if let Some((name, message)) = &tape {
                let mut bytes = Vec::new();
                if let Err(e) = transfer_tape(name, message, cp.o.io_block, &mut bytes, false) {
                    return cannot_open(io, name, &e);
                }
                bytes
            } else {
                match &archive_name {
                    Some(name) => match fs::read(fsutil::resolve(ctx, name)) {
                        Ok(d) => d,
                        Err(e) => return cannot_open(io, name, &e),
                    },
                    None => {
                        let mut buf = Vec::new();
                        io.stdin.read_to_end(&mut buf)?;
                        buf
                    }
                }
            };
            cp.copy_in(io, ctx, &operands, data)
        }
        Mode::Out => {
            // open_archive(): truncate now, or read the archive to append to.
            let mut existing = None;
            let mut file = None;
            if let Some(name) = archive_name.as_ref().filter(|_| tape.is_none()) {
                let path = fsutil::resolve(ctx, name);
                if cp.o.append {
                    match fs::read(&path) {
                        Ok(d) => existing = Some(d),
                        Err(e) => return cannot_open(io, name, &e),
                    }
                } else {
                    match fs::File::create(&path) {
                        Ok(f) => file = Some(f),
                        Err(e) => return cannot_open(io, name, &e),
                    }
                }
            }
            let old = existing.clone();
            match cp.copy_out(io, ctx, existing) {
                Ok(mut out) => {
                    let bs = cp.o.io_block.max(1) as usize;
                    let start_of_block = if old.is_some() {
                        cp.last_header_start - cp.last_header_start % bs
                    } else {
                        0
                    };
                    let written = (out.len() - start_of_block) as u64;
                    if let Some(old) = old {
                        // prepare_append() rewrites from the trailer's block;
                        // bytes past the new end stay in the file.
                        if old.len() > out.len() {
                            out.extend_from_slice(&old[out.len()..]);
                        }
                        if let Some(name) = &archive_name {
                            if let Err(e) = fs::write(fsutil::resolve(ctx, name), &out) {
                                return cannot_open(io, name, &e);
                            }
                        }
                    } else if let Some((name, message)) = &tape {
                        if let Err(e) = transfer_tape(name, message, cp.o.io_block, &mut out, true)
                        {
                            return cannot_open(io, name, &e);
                        }
                    } else if let Some(mut f) = file {
                        f.write_all(&out)?;
                    } else {
                        io.stdout.write_all(&out)?;
                    }
                    cp.report_blocks(io.stderr, written).map_err(Stop::Io)
                }
                Err(e) => Err(e),
            }
        }
        Mode::Pass => cp.copy_pass(io, ctx, &operands[0]),
    };
    match result {
        Ok(()) => Ok(cp.status),
        Err(Stop::Fatal(msg)) => {
            writeln!(io.stderr, "cpio: {msg}")?;
            Ok(PAXEXIT_FAILURE)
        }
        Err(Stop::PrematureFile) => {
            let msg = tr!(
                ctx,
                "command.cpio.error.premature_end_of_file",
                "premature end of file"
            );
            writeln!(io.stderr, "cpio: {msg}")?;
            Ok(PAXEXIT_FAILURE)
        }
        Err(Stop::Io(e)) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    fn run(sb: &ScratchCtx, args: &[&str], stdin: &[u8]) -> (u32, Vec<u8>, String) {
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        h.input = std::io::Cursor::new(stdin.to_vec());
        let rc = {
            let mut io = h.split();
            cpio_cmd(&os(args), &mut io, &ctx).unwrap()
        };
        (rc, h.output.clone(), h.err())
    }

    /// One newc member (crc when `crc`), as GNU writes it.
    fn newc_member(
        name: &str,
        mode: u64,
        data: &[u8],
        rdev: (u64, u64),
        mtime: u64,
        crc: bool,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(if crc { b"070702" } else { b"070701" });
        let sum = if crc { checksum(data) } else { 0 };
        for v in [
            0,
            mode,
            0,
            0,
            1,
            mtime,
            data.len() as u64,
            0,
            0,
            rdev.0,
            rdev.1,
            name.len() as u64 + 1,
            sum,
        ] {
            to_ascii(&mut out, v, 8, 4);
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out
    }

    fn newc_archive(members: &[Vec<u8>], crc: bool) -> Vec<u8> {
        let mut out: Vec<u8> = members.concat();
        let mut t = newc_member(TRAILER_NAME, 0, b"", (0, 0), 0, crc);
        // the trailer's nlink is 1 like the members'; keep it
        out.append(&mut t);
        out
    }

    #[test]
    fn sparse_extract_and_pass_preserve_holes_and_length() {
        let sb = ScratchCtx::new("cpio-sparse");
        let mut data = vec![0; 262_147];
        data[131_072] = 42;
        let member = newc_member("holes", 0o100644, &data, (0, 0), 0, false);
        let archive = newc_archive(&[member], false);
        let (rc, _, err) = run(&sb, &["-i", "--sparse"], &archive);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(fs::read(sb.path("holes")).unwrap(), data);
        let (rc, _, err) = run(&sb, &["-pd", "--sparse", "dest"], b"holes\n");
        assert_eq!(rc, 0, "{err}");
        assert_eq!(fs::read(sb.path("dest/holes")).unwrap(), data);
    }

    #[test]
    fn default_format_is_binary() {
        let sb = ScratchCtx::new("cpio-newc");
        let (rc, out, _) = run(&sb, &["-o", "--quiet"], b"");
        assert_eq!(rc, 0);
        assert_eq!(&out[..2], &[0xc7, 0x71]);
        assert_eq!(out, run(&sb, &["-o", "--quiet", "-H", "bin"], b"").1);
        let (rc, ascii, _) = run(&sb, &["-o", "--quiet", "-H", "newc"], b"");
        assert_eq!(rc, 0);
        assert_eq!(&ascii[..6], b"070701");
    }

    #[cfg(unix)]
    #[test]
    fn copy_out_fifo_writes_a_header_without_waiting_for_a_writer() {
        let sb = ScratchCtx::new("cpio-fifo");
        assert!(std::process::Command::new("mkfifo")
            .arg(sb.path("pipe"))
            .status()
            .unwrap()
            .success());
        let (rc, archive, err) = run(&sb, &["-o", "-H", "newc"], b"pipe\n");
        assert_eq!(rc, 0, "{err}");
        let (rc, list, err) = run(&sb, &["-tv"], &archive);
        assert_eq!(rc, 0, "{err}");
        assert!(list.starts_with(b"p"));
        assert!(list.ends_with(b" pipe\n"));
    }

    #[test]
    fn explicit_bin_roundtrips() {
        let sb = ScratchCtx::new("cpio-bin");
        fs::write(sb.path("a.txt"), b"hello\n").unwrap();
        let (rc, out, err) = run(&sb, &["-o", "-H", "bin"], b"a.txt\n");
        assert_eq!(rc, 0, "{err}");
        assert_eq!(&out[..2], &[0xc7, 0x71]);
        assert_eq!(out.len(), 512);
        assert_eq!(err, "1 block\n");
        // name "a.txt\0" (6) after the 26-byte header, then the data
        assert_eq!(&out[26..32], b"a.txt\0");
        assert_eq!(&out[32..38], b"hello\n");
        let (rc, list, _) = run(&sb, &["-t"], &out);
        assert_eq!(rc, 0);
        assert_eq!(list, b"a.txt\n");
    }

    #[test]
    fn empty_lists_give_deterministic_trailers() {
        let sb = ScratchCtx::new("cpio-trailer");
        let (rc, bin, _) = run(&sb, &["-o", "-H", "bin", "--quiet"], b"");
        assert_eq!(rc, 0);
        let mut want = vec![0u8; 512];
        let words: [u16; 13] = [0o70707, 0, 0, 0, 0, 0, 1, 0, 0, 0, 11, 0, 0];
        for (k, w) in words.iter().enumerate() {
            want[2 * k..2 * k + 2].copy_from_slice(&w.to_le_bytes());
        }
        want[26..37].copy_from_slice(b"TRAILER!!!\0");
        assert_eq!(bin, want);

        let (_, newc, _) = run(&sb, &["-o", "--quiet", "-H", "newc"], b"");
        let trailer = newc_member(TRAILER_NAME, 0, b"", (0, 0), 0, false);
        assert_eq!(&newc[..trailer.len()], &trailer[..]);
        assert!(trailer.starts_with(b"07070100000000"));
        assert_eq!(&trailer[94..110], b"0000000B00000000");
        let (_, odc, _) = run(&sb, &["-o", "--quiet", "-c"], b"");
        let mut want = b"070707".to_vec();
        for (v, digits) in [
            (0, 6),
            (0, 6),
            (0, 6),
            (0, 6),
            (0, 6),
            (1, 6),
            (0, 6),
            (0, 11),
            (11, 6),
            (0, 11),
        ] {
            to_ascii(&mut want, v, digits, 3);
        }
        want.extend_from_slice(b"TRAILER!!!\0");
        assert_eq!(&odc[..want.len()], &want[..]);
        assert_eq!(&want[59..65], b"000013");
    }

    #[test]
    fn modes_and_formats_are_exclusive() {
        let sb = ScratchCtx::new("cpio-usage");
        let try_line = "Try 'cpio --help' or 'cpio --usage' for more information.\n";
        let cases: &[(&[&str], &str)] = &[
            (&[], "cpio: You must specify one of -oipt options.\n"),
            (&["-o", "-i"], "cpio: Mode already defined\n"),
            (&["-i", "-p", "d"], "cpio: Mode already defined\n"),
            (&["-o", "-H", "newc", "-H", "odc"], "cpio: Archive format multiply defined\n"),
            (&["-o", "-c", "-H", "newc"], "cpio: Archive format multiply defined\n"),
            (
                &["-p", "-H", "newc", "dst"],
                "cpio: Archive format is not specified in copy-pass mode (use --format option)\n",
            ),
            (&["-p"], "cpio: Not enough arguments\n"),
            (&["-p", "a", "b"], "cpio: Too many arguments\n"),
            (&["-o", "extra"], "cpio: Too many arguments\n"),
            (&["-t", "-o"], "cpio: --list is meaningless with --create\n"),
            (&["-t", "-p", "x"], "cpio: --list is meaningless with --pass-through\n"),
            (&["-i", "-a"], "cpio: --reset is meaningless with --extract\n"),
            (&["-o", "-s"], "cpio: --swap-bytes (--swap) is meaningless with --create\n"),
            (&["-i", "--to-stdout", "-d"], "cpio: --make-directories is meaningless with --to-stdout\n"),
            (
                &["-p", "--no-absolute-filenames", "x"],
                "cpio: --no-absolute-pathnames is meaningless with --pass-through\n",
            ),
            (&["-o", "-O", "a", "-F", "b"], "cpio: Both -O and -F are used in copy-out mode\n"),
            (&["-i", "-I", "a", "-F", "b"], "cpio: Both -I and -F are used in copy-in mode\n"),
            (
                &["-o", "-A"],
                "cpio: --append is used but no archive file name is given (use -F or -O options)\n",
            ),
            (&["-o", "-C", "0"], "cpio: invalid block size\n"),
            (&["-o", "--block-size=abc"], "cpio: invalid block size\n"),
            (&["-o", "-W", "bogus"], "cpio: Invalid value for --warning option: bogus\n"),
            (
                &["-o", "-R", "0", "--no-preserve-owner"],
                "cpio: --no-preserve-owner cannot be used with --owner\n",
            ),
            (
                &["-o", "--no-preserve-owner", "-R", "0"],
                "cpio: --owner cannot be used with --no-preserve-owner\n",
            ),
            (&["-o", "-R", "1234."], "cpio: 1234.: cannot get the login group of a numeric UID\n"),
            (
                &["-o", "-H", "bogus"],
                "cpio: invalid archive format `bogus'; valid formats are:\ncrc newc odc bin ustar tar (all-caps also recognized)\n",
            ),
        ];
        for (args, want) in cases {
            let (rc, out, err) = run(&sb, args, b"");
            assert_eq!(rc, 2, "{args:?}: {err}");
            assert!(out.is_empty(), "{args:?}");
            assert_eq!(err, format!("{want}{try_line}"), "{args:?}");
        }
        let (rc, _, err) = run(&sb, &["-p", "-F", "x", "d"], b"");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "cpio: -F can be used only with --create or --extract\n"
        );
    }

    #[test]
    fn argp_parse_errors_exit_64() {
        let sb = ScratchCtx::new("cpio-argp");
        let (rc, _, err) = run(&sb, &["-q"], b"");
        assert_eq!(rc, 64);
        assert_eq!(
            err,
            "cpio: invalid option -- 'q'\nTry 'cpio --help' or 'cpio --usage' for more information.\n"
        );
        let (rc, _, err) = run(&sb, &["--re"], b"");
        assert_eq!(rc, 64);
        assert!(err.starts_with(
            "cpio: option '--re' is ambiguous; possibilities: '--rename' '--rename-batch-file' '--renumber-inodes' '--reproducible' '--reset-access-time'\n"
        ), "{err}");
        let (rc, _, _) = run(&sb, &["-H"], b"");
        assert_eq!(rc, 64);
        // --form abbreviation and --repro alias resolve
        let (rc, out, _) = run(&sb, &["--form=newc", "-o", "--quiet", "--repro"], b"");
        assert_eq!(rc, 0);
        assert!(out.starts_with(b"070701"));
        // ARGP_IN_ORDER: options after the first operand are patterns
        let archive = newc_archive(
            &[newc_member("a.txt", 0o100644, b"x", (0, 0), 0, false)],
            false,
        );
        let (rc, out, _) = run(&sb, &["-t", "a.txt", "-v"], &archive);
        assert_eq!(rc, 0);
        assert_eq!(out, b"a.txt\n");
    }

    #[test]
    fn premature_ends_and_junk() {
        let sb = ScratchCtx::new("cpio-premature");
        for input in [&b""[..], b"garbage-not-cpio", &[0u8; 3000][..]] {
            let (rc, out, err) = run(&sb, &["-t"], input);
            assert_eq!(rc, 2);
            assert!(out.is_empty());
            assert_eq!(err, "cpio: premature end of archive\n");
        }
        let archive = newc_archive(
            &[
                newc_member("a.txt", 0o100644, b"hello\n", (0, 0), 0, false),
                newc_member("b.txt", 0o100644, b"second\n", (0, 0), 0, false),
            ],
            false,
        );
        let (rc, out, err) = run(&sb, &["-t"], &archive[..140]);
        assert_eq!(rc, 2);
        assert_eq!(out, b"a.txt\n");
        assert_eq!(err, "cpio: premature end of file\n");
        let mut junk = b"JUNKJUNK".to_vec();
        junk.extend_from_slice(&archive);
        let (rc, out, err) = run(&sb, &["-t"], &junk);
        assert_eq!(rc, 0);
        assert_eq!(out, b"a.txt\nb.txt\n");
        assert_eq!(err, "cpio: warning: skipped 8 bytes of junk\n1 block\n");
    }

    #[test]
    fn block_size_options_apply_in_argv_order() {
        let sb = ScratchCtx::new("cpio-blocks");
        let (_, out, _) = run(&sb, &["-o", "--quiet", "--block-size=2", "-B"], b"");
        assert_eq!(out.len(), 5120);
        let (_, out, _) = run(&sb, &["-o", "--quiet", "-B", "--block-size=2"], b"");
        assert_eq!(out.len(), 1024);
        let (_, out, err) = run(&sb, &["-o", "-C", "1000"], b"");
        assert_eq!(out.len(), 1000);
        assert_eq!(err, "1 block\n");
        // atoi(): "3x" is 3
        let (rc, out, _) = run(&sb, &["-o", "--quiet", "--block-size=3x"], b"");
        assert_eq!(rc, 0);
        assert_eq!(out.len(), 1536);
    }

    #[test]
    fn verbose_listing_shows_device_numbers() {
        let sb = ScratchCtx::new("cpio-devices");
        // 2000-01-15T12:00:00Z: an old file, printed with its year
        let archive = newc_archive(
            &[
                newc_member("cdev", 0o020644, b"", (1, 3), 947_937_600, false),
                newc_member("bdev", 0o060600, b"", (8, 17), 947_937_600, false),
                newc_member("f", 0o100644, b"abc", (0, 0), 947_937_600, false),
            ],
            false,
        );
        let (rc, out, _) = run(&sb, &["-tvn"], &archive);
        assert_eq!(rc, 0);
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "crw-r--r--   1 0        0          1,   3 Jan 15  2000 cdev"
        );
        assert_eq!(
            lines[1],
            "brw-------   1 0        0          8,  17 Jan 15  2000 bdev"
        );
        assert_eq!(
            lines[2],
            "-rw-r--r--   1 0        0               3 Jan 15  2000 f"
        );
    }

    #[test]
    fn patterns_nonmatching_pattern_file_and_null() {
        let sb = ScratchCtx::new("cpio-patterns");
        let archive = newc_archive(
            &[
                newc_member("a.txt", 0o100644, b"A", (0, 0), 0, false),
                newc_member("b.txt", 0o100644, b"B", (0, 0), 0, false),
                newc_member("d/sub", 0o040755, b"", (0, 0), 0, false),
                newc_member("d/sub/c.txt", 0o100644, b"C", (0, 0), 0, false),
            ],
            false,
        );
        let (_, out, _) = run(&sb, &["-t", "d/*"], &archive);
        assert_eq!(out, b"d/sub\nd/sub/c.txt\n");
        let (_, out, _) = run(&sb, &["-t", "-f", "d/*"], &archive);
        assert_eq!(out, b"a.txt\nb.txt\n");
        fs::write(sb.path("pats"), b"b.txt\n").unwrap();
        let (_, out, _) = run(&sb, &["-t", "-E", "pats", "a*"], &archive);
        assert_eq!(out, b"a.txt\nb.txt\n");
        let (_, out, _) = run(&sb, &["-t", "-0"], &archive);
        assert_eq!(out, b"a.txt\0b.txt\0d/sub\0d/sub/c.txt\0");
        let (rc, _, err) = run(&sb, &["-t", "-E", "nosuch"], &archive);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "cpio: nosuch: Cannot open: No such file or directory\n"
        );
    }

    #[test]
    fn to_stdout_swaps_and_verifies() {
        let sb = ScratchCtx::new("cpio-swap");
        let archive = newc_archive(
            &[newc_member(
                "s.txt",
                0o100644,
                b"abcdefgh",
                (0, 0),
                0,
                false,
            )],
            false,
        );
        let (_, out, _) = run(&sb, &["-i", "--to-stdout"], &archive);
        assert_eq!(out, b"abcdefgh");
        let (_, out, _) = run(&sb, &["-i", "--to-stdout", "-b"], &archive);
        assert_eq!(out, b"dcbahgfe");
        let (_, out, _) = run(&sb, &["-i", "--to-stdout", "-s"], &archive);
        assert_eq!(out, b"badcfehg");
        let (_, out, _) = run(&sb, &["-i", "--to-stdout", "-S"], &archive);
        assert_eq!(out, b"cdabghef");
        let odd = newc_archive(
            &[newc_member("o", 0o100644, b"abc", (0, 0), 0, false)],
            false,
        );
        let (_, out, err) = run(&sb, &["-i", "--to-stdout", "-s"], &odd);
        assert_eq!(out, b"abc");
        assert!(
            err.starts_with("cpio: cannot swap bytes of o: odd number of bytes\n"),
            "{err}"
        );

        let mut crc = newc_archive(
            &[newc_member("a.txt", 0o100644, b"hello\n", (0, 0), 0, true)],
            true,
        );
        let at = crc.windows(5).position(|w| w == b"hello").unwrap();
        crc[at] = b'X';
        let (rc, out, err) = run(&sb, &["-t", "--only-verify-crc"], &crc);
        assert_eq!(rc, 0);
        assert_eq!(out, b"a.txt\n");
        assert_eq!(
            err,
            "cpio: a.txt: checksum error (0x20e, should be 0x21e)\n1 block\n"
        );
        let (rc, out, err) = run(&sb, &["-i", "--only-verify-crc", "-v"], &crc);
        assert_eq!(rc, 0);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "cpio: a.txt: checksum error (0x20e, should be 0x21e)\na.txt\n1 block\n"
        );
        assert!(!sb.path("a.txt").exists());
    }

    #[test]
    fn unmapped_numeric_override_does_not_silently_succeed() {
        let sb = ScratchCtx::new("cpio-unmapped-owner");
        fs::write(sb.path("x"), b"x").unwrap();
        let (_, archive, _) = run(&sb, &["-o", "--quiet"], b"x\n");
        fs::remove_file(sb.path("x")).unwrap();
        let (rc, _, err) = run(&sb, &["-i", "-R", "+123:+456", "--quiet"], &archive);
        assert_eq!(rc, 2);
        assert!(err.contains("Cannot chown x"));
    }

    #[test]
    fn next_reel_reopens_after_eom_only() {
        assert!(tape_name(r"\\.\Tape0"));
        assert!(!tape_name("tape0"));
        assert!(!tape_name(r"\\.\Tape0\file"));
        let mut opens = 0;
        let mut prompt = Vec::new();
        let mut seen = Vec::new();
        tape_io(
            || {
                opens += 1;
                Ok(opens)
            },
            |reel| tape_prompt("Reel %d %d", reel, &mut &b"\n"[..], &mut prompt),
            |device| {
                seen.push(*device);
                if *device == 1 {
                    Err(std::io::Error::from_raw_os_error(1100))
                } else {
                    Ok(false)
                }
            },
        )
        .unwrap();
        assert_eq!(seen, [1, 2]);
        assert_eq!(prompt, b"Reel 2 %d");
        assert!(tape_io(
            || Ok(()),
            |_| panic!("disk full must not prompt"),
            |_| Err(std::io::Error::from_raw_os_error(112))
        )
        .is_err());
    }

    #[test]
    fn owner_spec_sets_header_ids() {
        let sb = ScratchCtx::new("cpio-owner");
        fs::write(sb.path("a.txt"), b"x").unwrap();
        let (rc, out, _) = run(
            &sb,
            &["-o", "-H", "newc", "-R", "1234:5678", "--quiet"],
            b"a.txt\n",
        );
        assert_eq!(rc, 0);
        let (_, list, _) = run(&sb, &["-tvn"], &out);
        let text = String::from_utf8(list).unwrap();
        assert!(
            text.starts_with("-rw-r--r--   1 1234     5678            1 "),
            "{text}"
        );
        let (_, out, _) = run(
            &sb,
            &["-o", "-H", "newc", "-R", ":99", "--quiet"],
            b"a.txt\n",
        );
        let (_, list, _) = run(&sb, &["-tvn"], &out);
        assert!(String::from_utf8(list)
            .unwrap()
            .starts_with("-rw-r--r--   1 0        99 "));
    }

    #[test]
    fn copy_out_errors_and_names() {
        let sb = ScratchCtx::new("cpio-out-errors");
        fs::write(sb.path("a.txt"), b"hello\n").unwrap();
        let (rc, out, err) = run(&sb, &["-o", "-H", "newc"], b"a.txt\nnosuch\n\n./a.txt\n");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "cpio: nosuch: Cannot stat: No such file or directory\ncpio: blank line ignored\n1 block\n"
        );
        let (_, list, _) = run(&sb, &["-t"], &out);
        // the leading "./" is stripped from stored names
        assert_eq!(list, b"a.txt\na.txt\n");
        let (rc, out, _) = run(
            &sb,
            &["-o", "-0", "-H", "newc", "--quiet"],
            b"a.txt\0a.txt\0",
        );
        assert_eq!(rc, 0);
        let (_, list, _) = run(&sb, &["-t"], &out);
        assert_eq!(list, b"a.txt\na.txt\n");
        // --renumber-inodes starts at 0 like GNU's next_inode
        let (_, out, _) = run(
            &sb,
            &["-o", "-H", "newc", "--quiet", "--device-independent"],
            b"a.txt\na.txt\n",
        );
        assert_eq!(&out[6..14], b"00000000");
        let second = out.windows(6).skip(1).position(|w| w == b"070701").unwrap() + 1;
        assert_eq!(&out[second + 6..second + 14], b"00000001");
    }

    #[test]
    fn reset_access_time_restores_source_times() {
        let sb = ScratchCtx::new("cpio-atime");
        fs::write(sb.path("a.txt"), b"hello\n").unwrap();
        let ctx = sb.ctx();
        let old = fs_win::FileTime::from_epoch(1_000_000_000, 0);
        fs_win::set_file_times(&ctx, "a.txt", None, Some(old), Some(old), false, false).unwrap();
        let (rc, _, _) = run(&sb, &["-o", "-a", "--quiet"], b"a.txt\n");
        assert_eq!(rc, 0);
        let meta = fs_win::file_meta(&ctx, "a.txt", true).unwrap();
        assert_eq!(meta.atime.to_epoch().0, 1_000_000_000);
        assert_eq!(meta.mtime.to_epoch().0, 1_000_000_000);
    }

    #[test]
    fn copy_pass_reports_blocks_and_skips_dot() {
        let sb = ScratchCtx::new("cpio-pass");
        fs::write(sb.path("a.txt"), b"hello\n").unwrap();
        fs::create_dir_all(sb.path("d/sub")).unwrap();
        fs::write(sb.path("d/sub/c.txt"), b"deep\n").unwrap();
        let (rc, _, err) = run(&sb, &["-p", "-d", "pd"], b"a.txt\nd/sub/c.txt\n.\n./\n\n");
        assert_eq!(rc, 0, "{err}");
        assert_eq!(err, "cpio: blank line ignored\n1 block\n");
        assert_eq!(fs::read(sb.path("pd/a.txt")).unwrap(), b"hello\n");
        assert_eq!(fs::read(sb.path("pd/d/sub/c.txt")).unwrap(), b"deep\n");
        let (rc, _, err) = run(&sb, &["-p", "-d", "pd"], b"a.txt\n");
        assert_eq!(rc, 0);
        assert_eq!(
            err,
            "cpio: pd/a.txt not created: newer or same age version exists\n0 blocks\n"
        );
        let (rc, _, err) = run(&sb, &["-p", "-d", "-l", "-v", "pd3"], b"a.txt\n");
        assert_eq!(rc, 0, "{err}");
        assert_eq!(
            err,
            "cpio: a.txt linked to pd3/a.txt\npd3/a.txt\n0 blocks\n"
        );
        assert_eq!(fs::read(sb.path("pd3/a.txt")).unwrap(), b"hello\n");
        let (rc, _, err) = run(&sb, &["-p", "pd"], b"nosuch\n");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "cpio: nosuch: Cannot stat: No such file or directory\n0 blocks\n"
        );
    }

    #[test]
    fn append_needs_the_same_format() {
        let sb = ScratchCtx::new("cpio-append");
        fs::write(sb.path("a.txt"), b"AAA").unwrap();
        fs::write(sb.path("b.txt"), b"BBB").unwrap();
        let (rc, _, _) = run(
            &sb,
            &["-o", "-H", "newc", "-F", "arc.cpio", "--quiet"],
            b"a.txt\n",
        );
        assert_eq!(rc, 0);
        let (rc, _, err) = run(
            &sb,
            &["-o", "-A", "-H", "bin", "-F", "arc.cpio"],
            b"b.txt\n",
        );
        assert_eq!(rc, 2);
        assert_eq!(err, "cpio: premature end of file\n");
        let (rc, _, _) = run(
            &sb,
            &["-o", "-A", "-H", "newc", "-F", "arc.cpio", "--quiet"],
            b"b.txt\n",
        );
        assert_eq!(rc, 0);
        let (rc, list, _) = run(&sb, &["-t", "-F", "arc.cpio", "--quiet"], b"");
        assert_eq!(rc, 0);
        assert_eq!(list, b"a.txt\nb.txt\n");
        let (rc, _, err) = run(&sb, &["-t", "-F", "nosuch.cpio"], b"");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "cpio: Cannot open nosuch.cpio: No such file or directory\n"
        );
    }

    #[test]
    fn rename_batch_and_no_absolute_filenames() {
        let sb = ScratchCtx::new("cpio-rename");
        let archive = newc_archive(
            &[
                newc_member("a.txt", 0o100644, b"A", (0, 0), 0, false),
                newc_member("b.txt", 0o100644, b"B", (0, 0), 0, false),
            ],
            false,
        );
        fs::write(sb.path("rb"), b"renamed.txt\n\n").unwrap();
        let (rc, _, _) = run(&sb, &["-i", "--rename-batch-file=rb", "--quiet"], &archive);
        assert_eq!(rc, 0);
        assert_eq!(fs::read(sb.path("renamed.txt")).unwrap(), b"A");
        assert!(!sb.path("a.txt").exists());
        assert!(!sb.path("b.txt").exists());

        let abs = newc_archive(
            &[newc_member("/top/x.txt", 0o100644, b"X", (0, 0), 0, false)],
            false,
        );
        let (rc, _, err) = run(
            &sb,
            &["-i", "-d", "--no-absolute-filenames", "--quiet"],
            &abs,
        );
        assert_eq!(rc, 0, "{err}");
        assert_eq!(err, "cpio: Removing leading `/' from member names\n");
        assert_eq!(fs::read(sb.path("top/x.txt")).unwrap(), b"X");
    }

    #[test]
    fn directory_option_must_exist_unless_created() {
        let sb = ScratchCtx::new("cpio-chdir");
        let (rc, _, err) = run(&sb, &["-o", "-D", "nodir", "--quiet"], b"");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "cpio: cannot change to directory `nodir': No such file or directory\n"
        );
        let archive = newc_archive(
            &[newc_member("f.txt", 0o100644, b"F", (0, 0), 0, false)],
            false,
        );
        let (rc, _, _) = run(&sb, &["-i", "-d", "-D", "out", "--quiet"], &archive);
        assert_eq!(rc, 0);
        assert_eq!(fs::read(sb.path("out/f.txt")).unwrap(), b"F");
    }

    #[test]
    fn help_usage_version() {
        let sb = ScratchCtx::new("cpio-help");
        let (rc, out, _) = run(&sb, &["--help"], b"");
        assert_eq!(rc, 0);
        assert_eq!(out, CPIO_HELP.as_bytes());
        let (_, out, _) = run(&sb, &["-?"], b"");
        assert_eq!(out, CPIO_HELP.as_bytes());
        let (_, out, _) = run(&sb, &["--usage"], b"");
        assert_eq!(out, CPIO_USAGE.as_bytes());
        let (_, out, _) = run(&sb, &["--version"], b"");
        assert!(out.starts_with(b"cpio (GNU cpio) 2.15\n"));
        // -V is --dot, never the version
        let (rc, out, err) = run(&sb, &["-o", "-V", "--quiet"], b"");
        assert_eq!(rc, 0);
        assert_eq!(out.len(), 512);
        assert_eq!(err, "\n");
    }

    #[test]
    fn bin_and_odc_roundtrip_through_extraction() {
        let sb = ScratchCtx::new("cpio-formats");
        fs::write(sb.path("a.txt"), b"odd!!").unwrap();
        for fmt in ["bin", "odc", "newc", "crc", "BIN"] {
            let (rc, out, err) = run(&sb, &["-o", "-H", fmt, "--quiet"], b"a.txt\n");
            assert_eq!(rc, 0, "{fmt}: {err}");
            let (rc, data, err) = run(&sb, &["-i", "--to-stdout", "--quiet"], &out);
            assert_eq!(rc, 0, "{fmt}: {err}");
            assert_eq!(data, b"odd!!", "{fmt}");
        }
        // a big-endian bin header is read with one warning
        let (_, mut out, _) = run(&sb, &["-o", "-H", "bin", "--quiet"], b"a.txt\n");
        for k in 0..13 {
            out.swap(2 * k, 2 * k + 1);
        }
        // the trailer header after the 26 + 6 + 6 byte member
        for k in 0..13 {
            out.swap(38 + 2 * k, 38 + 2 * k + 1);
        }
        let (rc, list, err) = run(&sb, &["-t", "--quiet"], &out);
        assert_eq!(rc, 0);
        assert_eq!(list, b"a.txt\n");
        assert_eq!(
            err,
            "cpio: warning: archive header has reverse byte-order\n"
        );
    }
}
