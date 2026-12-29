//! `cpio` — copy files to and from archives (newc 070701 / crc 070702, #1488).
//!
//! `std`-only, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::argopt::{self, OptSpec};
use crate::{date, fs_win, fsutil};
use winux_core::{tr, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('o'),
        long: "create",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "extract",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "list",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "pass-through",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "make-directories",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "preserve-modification-time",
        takes_value: false,
    },
    OptSpec {
        short: Some('u'),
        long: "unconditional",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: Some('F'),
        long: "file",
        takes_value: true,
    },
    OptSpec {
        short: Some('H'),
        long: "format",
        takes_value: true,
    },
    OptSpec {
        short: Some('R'),
        long: "owner",
        takes_value: true,
    },
    OptSpec {
        short: Some('A'),
        long: "append",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "absolute-filenames",
        takes_value: false,
    },
    OptSpec {
        short: Some('B'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "block-size",
        takes_value: true,
    },
    OptSpec {
        short: Some('L'),
        long: "dereference",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "device-independent",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "reproducible",
        takes_value: false,
    },
    OptSpec {
        short: Some('D'),
        long: "directory",
        takes_value: true,
    },
    OptSpec {
        short: Some('V'),
        long: "dot",
        takes_value: false,
    },
    OptSpec {
        short: Some('a'),
        long: "reset-access-time",
        takes_value: false,
    },
];

/// GNU cpio 2.15 `--help`, probed byte-for-byte from the oracle
/// (`env LC_ALL=C.UTF-8 cpio --help`, 2026-12-06). GNU cpio is not a
/// coreutils program, so `gnuhelp::` helpers cannot supply its text; the
/// block is embedded here the way find.rs embeds findutils' 4.9 blocks.
/// The strict gate rows cp12/cp13 keep it honest.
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

/// GNU cpio 2.15 `--version`, same probe. The bundle name is `GNU cpio`,
/// not coreutils, and the 2024 copyright/authors line is cpio's own.
const CPIO_VERSION: &str = r#"cpio (GNU cpio) 2.15
Copyright (C) 2024 Free Software Foundation, Inc.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Phil Nelson, David MacKenzie, John Oleynick,
and Sergey Poznyakoff.
"#;

const HEADER_LEN: usize = 110;

fn hex_to_u64(slice: &[u8]) -> u64 {
    let mut val = 0u64;
    for &c in slice {
        let d = match c {
            b'0'..=b'9' => (c - b'0') as u64,
            b'a'..=b'f' => (c - b'a' + 10) as u64,
            b'A'..=b'F' => (c - b'A' + 10) as u64,
            _ => break,
        };
        val = (val << 4) | d;
    }
    val
}

fn push_hex8(out: &mut Vec<u8>, val: u64) {
    let s = format!("{:08x}", val & 0xffff_ffff);
    out.extend_from_slice(s.as_bytes());
}

fn data_checksum(data: &[u8]) -> u64 {
    let mut sum = 0u64;
    for &b in data {
        sum = sum.wrapping_add(b as u64);
    }
    sum & 0xffff_ffff
}

fn print_blocks(bytes: u64, quiet: bool, block_bytes: u64, io: &mut Io) -> std::io::Result<()> {
    if quiet {
        return Ok(());
    }
    let blocks = (bytes + block_bytes - 1) / block_bytes;
    if blocks == 1 {
        writeln!(io.stderr, "1 block")
    } else {
        writeln!(io.stderr, "{blocks} blocks")
    }
}

fn mode_string(mode: u64) -> String {
    let mut out = ['-'; 10];
    out[0] = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o010000 => 'p',
        0o140000 => 's',
        0o020000 => 'c',
        0o060000 => 'b',
        0o100000 => '-',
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

/// The date column of GNU's `long_format` (copyin.c): `ctime` text from
/// position 4, with the year spliced in for members older than six months
/// or in the future.
///
/// GNU renders it with `localtime`/`localtime_r`, so the column is in the
/// LOCAL zone and the TZ environment decides it — the previous version
/// formatted UTC straight out of `civil_from_days` and ignored TZ
/// entirely. The zone comes from `date::effective_zone`, the one TZ
/// implementation the library already gates (stat %y/%z, date, ls).
fn list_date(mtime: u64, ctx: &Ctx) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let when = mtime as i64;
    let recent = when as u64 <= now && (now - when as u64) < (31556952 / 2);
    let (offset, tzname) = date::effective_zone(false, ctx.env).at(when);
    let dt = date::DateTime::from_epoch(when, offset, tzname);
    let mon = MONTHS
        .get((dt.month.saturating_sub(1)) as usize)
        .unwrap_or(&"Jan");
    if recent {
        format!("{mon} {:2} {:02}:{:02}", dt.day, dt.hour, dt.minute)
    } else {
        format!("{mon} {:2}  {:04}", dt.day, dt.year)
    }
}

struct Config {
    create: bool,
    extract: bool,
    list: bool,
    pass_through: bool,
    make_dirs: bool,
    preserve_time: bool,
    unconditional: bool,
    verbose: bool,
    quiet: bool,
    crc_format: bool,
    file: String,
    append: bool,
    absolute_filenames: bool,
    block_size_flag: bool,
    block_bytes: u64,
    device_independent: bool,
    dot: bool,
    directory: String,
    destination: String,
}

impl Config {
    fn effective_block_bytes(&self) -> u64 {
        if self.block_bytes > 0 {
            self.block_bytes
        } else if self.block_size_flag {
            5120
        } else {
            512
        }
    }
}

fn is_rooted_name(name: &[u8]) -> bool {
    if name.is_empty() {
        return false;
    }
    name[0] == b'/' || name[0] == b'\\' || (name.len() >= 2 && name[1] == b':')
}

/// Archive member names are opaque bytes on the wire: GNU cpio never
/// interprets them (copyout.c writes `c_name` and `strlen(c_name) + 1`
/// verbatim, copyin.c hands the same bytes to `open`/`stat`).
///
/// The previous body decoded with `String::from_utf8_lossy` in both
/// directions, so every invalid sequence became U+FFFD: two distinct byte
/// names collapsed to one name (extraction wrote the wrong file) and the
/// bytes could not be reproduced in the header. Names are therefore carried
/// as `Vec<u8>` and only converted at the two boundaries:
///
/// * messages and `-tv` output use [`display_name`], which is `lossy` —
///   identical to the old rendering for every message that already existed;
/// * filesystem access uses [`os_name`], which is injective (valid UTF-8 is
///   used verbatim; otherwise each byte maps into plane-15 private use), so
///   distinct members never alias one path.
fn display_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

/// Injective byte-name -> filesystem name (see module note above).
fn os_name(name: &[u8]) -> String {
    match std::str::from_utf8(name) {
        Ok(s) => s.to_string(),
        Err(_) => name
            .iter()
            .map(|&b| char::from_u32(0xF0000 + b as u32).expect("plane-15 scalar"))
            .collect(),
    }
}

/// Split a name list on newlines without requiring the input to be UTF-8.
/// GNU reads the list with `getdelim(&buf, &n, '\n', stdin)` and strips one
/// trailing CR (copyout.c process_copy_out), so the delimiter scan is on
/// bytes and only the trailing CR is removed; an empty line is skipped.
fn name_list(input: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for raw in input.split(|&b| b == b'\n') {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        out.push(line.to_vec());
    }
    out
}

fn member_source(cfg: &Config, ctx: &Ctx, name: &[u8]) -> PathBuf {
    let name = os_name(name);
    if !cfg.directory.is_empty() && !is_rooted_name(name.as_bytes()) {
        fsutil::resolve(ctx, format!("{}/{}", cfg.directory, name))
    } else {
        fsutil::resolve(ctx, name)
    }
}

fn member_target(cfg: &Config, ctx: &Ctx, name: &[u8]) -> PathBuf {
    if cfg.absolute_filenames {
        PathBuf::from(os_name(name))
    } else {
        member_source(cfg, ctx, name)
    }
}

/// Restamp `mtime` on a just-created member.
///
/// The old body opened the target for WRITE and called `set_modified`, which
/// silently did nothing for a directory on Windows: `CreateFileW` with
/// GENERIC_WRITE and no `FILE_FLAG_BACKUP_SEMANTICS` fails on a directory and
/// the error was discarded, so `-m` never restored a directory's time. The
/// shared `fs_win::set_file_times` opens with FILE_WRITE_ATTRIBUTES +
/// BACKUP_SEMANTICS (what the 1.x `set_member_mtime_w` did), which works for
/// files and directories alike.
fn set_mtime(ctx: &Ctx, operand: &str, mtime: u64, is_dir: bool) {
    let _ = fs_win::set_file_times(
        ctx,
        operand,
        None,
        None,
        Some(fs_win::FileTime::from_epoch(mtime as i64, 0)),
        is_dir,
        false,
    );
}

/// `mtime` of an on-disk path in Unix seconds (0 when unavailable), matching
/// the header field the create path writes.
fn path_mtime(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct Member {
    mode: u64,
    uid: u64,
    gid: u64,
    nlink: u64,
    mtime: u64,
    filesize: u64,
    check: u64,
    crc: bool,
    /// Raw on-wire name bytes, terminator excluded (see [`os_name`]).
    name: Vec<u8>,
    data_offset: usize,
}

impl Member {
    fn span_end(&self) -> usize {
        let mut end = self.data_offset + self.filesize as usize;
        while end % 4 != 0 {
            end += 1;
        }
        end
    }

    fn is_trailer(&self) -> bool {
        self.name == b"TRAILER!!!"
    }
}

fn parse_member(archive: &[u8], pos: usize) -> Option<Member> {
    if pos + HEADER_LEN > archive.len() {
        return None;
    }
    let h = &archive[pos..pos + HEADER_LEN];
    let crc = match &h[0..6] {
        b"070701" => false,
        b"070702" => true,
        _ => return None,
    };
    let mode = hex_to_u64(&h[14..22]);
    let uid = hex_to_u64(&h[22..30]);
    let gid = hex_to_u64(&h[30..38]);
    let nlink = hex_to_u64(&h[38..46]);
    let mtime = hex_to_u64(&h[46..54]);
    let filesize = hex_to_u64(&h[54..62]);
    let namesize = hex_to_u64(&h[94..102]) as usize;
    let check = hex_to_u64(&h[102..110]);
    if namesize == 0 {
        return None;
    }
    let name_offset = pos + HEADER_LEN;
    if name_offset + namesize > archive.len() {
        return None;
    }
    let name = archive[name_offset..name_offset + namesize - 1].to_vec();
    let mut data_offset = name_offset + namesize;
    while data_offset % 4 != 0 {
        data_offset += 1;
    }
    Some(Member {
        mode,
        uid,
        gid,
        nlink,
        mtime,
        filesize,
        check,
        crc,
        name,
        data_offset,
    })
}

fn find_trailer_offset(archive: &[u8]) -> Option<usize> {
    let mut pos = 0usize;
    while let Some(m) = parse_member(archive, pos) {
        if m.is_trailer() {
            return Some(pos);
        }
        pos = m.span_end();
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn append_header(
    out: &mut Vec<u8>,
    magic: &[u8; 6],
    ino: u64,
    mode: u64,
    nlink: u64,
    mtime: u64,
    filesize: u64,
    namesize: u64,
    check: u64,
) {
    out.extend_from_slice(magic);
    push_hex8(out, ino);
    push_hex8(out, mode);
    push_hex8(out, 0); // uid
    push_hex8(out, 0); // gid
    push_hex8(out, nlink);
    push_hex8(out, mtime);
    push_hex8(out, filesize);
    push_hex8(out, 0); // devmajor
    push_hex8(out, 0); // devminor
    push_hex8(out, 0); // rdevmajor
    push_hex8(out, 0); // rdevminor
    push_hex8(out, namesize);
    push_hex8(out, check);
}

/// Pad to the next 4-byte boundary, the newc/crc member alignment rule
/// (header + name, then data, each padded from the header start).
fn pad4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn run_create(cfg: &Config, input: &[u8], existing: &[u8], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let magic = if cfg.crc_format { b"070702" } else { b"070701" };
    let mut archive = if cfg.append {
        let Some(trailer) = find_trailer_offset(existing) else {
            writeln!(
                io.stderr,
                "cpio: cannot find the archive trailer; refusing to append"
            )?;
            return Ok(2);
        };
        existing[..trailer].to_vec()
    } else {
        Vec::new()
    };

    let mut failed = false;
    let mut next_ino = 1u64;

    for line in name_list(input) {
        let shown = display_name(&line);
        let src = member_source(cfg, ctx, &line);
        let meta = match fs::metadata(&src) {
            Ok(m) => m,
            Err(e) => {
                writeln!(io.stderr, "cpio: {shown}: {}", fsutil::reason(&e))?;
                failed = true;
                continue;
            }
        };
        let is_dir = meta.is_dir();
        let readonly = meta.permissions().readonly();
        let mtime = path_mtime(&meta);
        let content = if is_dir {
            Vec::new()
        } else {
            match fs::read(&src) {
                Ok(b) => b,
                Err(_) => {
                    writeln!(io.stderr, "cpio: warning: cannot read file '{shown}'")?;
                    failed = true;
                    continue;
                }
            }
        };

        let ino = if cfg.device_independent {
            let v = next_ino;
            next_ino += 1;
            v
        } else {
            0
        };
        let mode = if is_dir {
            if readonly {
                0o040555
            } else {
                0o040755
            }
        } else if readonly {
            0o100444
        } else {
            0o100644
        };
        let check = if cfg.crc_format {
            data_checksum(&content)
        } else {
            0
        };
        append_header(
            &mut archive,
            magic,
            ino,
            mode,
            if is_dir { 2 } else { 1 },
            mtime,
            content.len() as u64,
            (line.len() + 1) as u64,
            check,
        );
        archive.extend_from_slice(&line);
        archive.push(0);
        pad4(&mut archive);

        if cfg.verbose {
            writeln!(io.stderr, "{shown}")?;
        }
        if cfg.dot {
            write!(io.stderr, ".")?;
        }

        if !is_dir {
            archive.extend_from_slice(&content);
            pad4(&mut archive);
        }
    }

    let trailer = b"TRAILER!!!";
    append_header(
        &mut archive,
        magic,
        0,
        0,
        1,
        0,
        0,
        (trailer.len() + 1) as u64,
        0,
    );
    archive.extend_from_slice(trailer);
    archive.push(0);
    pad4(&mut archive);

    let block_bytes = cfg.effective_block_bytes() as usize;
    while archive.len() % block_bytes != 0 {
        archive.push(0);
    }

    if !cfg.file.is_empty() {
        let out_path = fsutil::resolve(ctx, &cfg.file);
        if fs::write(&out_path, &archive).is_err() {
            writeln!(io.stderr, "cpio: cannot open archive '{}'", cfg.file)?;
            return Ok(2);
        }
    } else {
        io.stdout.write_all(&archive)?;
    }

    if cfg.dot {
        writeln!(io.stderr)?;
    }
    print_blocks(archive.len() as u64, cfg.quiet, block_bytes as u64, io)?;
    Ok(if failed { 1 } else { 0 })
}

fn run_extract(cfg: &Config, archive: &[u8], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut pos = 0usize;
    let mut any = false;
    while pos < archive.len() {
        let Some(m) = parse_member(archive, pos) else {
            if !any {
                writeln!(
                    io.stderr,
                    "cpio: unsupported archive format (bad magic number)"
                )?;
                return Ok(2);
            }
            break;
        };
        if m.is_trailer() {
            break;
        }
        any = true;
        let end = m.span_end();
        if m.data_offset + m.filesize as usize > archive.len() {
            break;
        }
        let data = &archive[m.data_offset..m.data_offset + m.filesize as usize];
        let ftype = m.mode & 0o170000;
        let shown = display_name(&m.name);

        if m.crc && ftype == 0o100000 {
            let computed = data_checksum(data);
            if computed != m.check {
                let detail = format!(" (0x{computed:x}, should be 0x{:x})", m.check);
                let msg = tr!(
                    ctx,
                    "command.cpio.error.checksum",
                    "cpio: {name}: checksum error{detail}",
                    name = shown,
                    detail = detail
                );
                writeln!(io.stderr, "{msg}")?;
            }
        }

        if cfg.verbose {
            writeln!(io.stderr, "{shown}")?;
        }
        if cfg.dot {
            write!(io.stderr, ".")?;
        }

        let target = member_target(cfg, ctx, &m.name);
        let target = target.to_string_lossy().into_owned();
        if cfg.make_dirs {
            if let Some(parent) = Path::new(&target).parent() {
                let _ = fs::create_dir_all(parent);
            }
        }

        if ftype == 0o040000 {
            let _ = fs::create_dir_all(&target);
            if cfg.preserve_time {
                set_mtime(ctx, &target, m.mtime, true);
            }
        } else if ftype == 0o100000 || ftype == 0 {
            if !cfg.unconditional {
                if let Ok(existing) = fs::metadata(&target) {
                    if !existing.is_dir() && m.mtime <= path_mtime(&existing) {
                        let msg = tr!(
                            ctx,
                            "command.cpio.error.not_created",
                            "cpio: {name} not created: newer or same age version exists",
                            name = shown
                        );
                        writeln!(io.stderr, "{msg}")?;
                        pos = end;
                        continue;
                    }
                }
            }
            if fs::write(&target, data).is_err() {
                writeln!(io.stderr, "cpio: warning: cannot write file '{shown}'")?;
            } else if cfg.preserve_time {
                set_mtime(ctx, &target, m.mtime, false);
            }
        } else if ftype == 0o120000 {
            let link_target = display_name(data);
            let _ = fs::remove_file(&target);
            #[cfg(windows)]
            {
                if std::os::windows::fs::symlink_file(&link_target, &target).is_err() {
                    writeln!(io.stderr, "cpio: warning: cannot create symlink '{shown}'")?;
                }
            }
            #[cfg(unix)]
            {
                if std::os::unix::fs::symlink(&link_target, &target).is_err() {
                    writeln!(io.stderr, "cpio: warning: cannot create symlink '{shown}'")?;
                }
            }
        } else {
            writeln!(
                io.stderr,
                "cpio: warning: unsupported file type for '{shown}'"
            )?;
        }

        pos = end;
    }

    if cfg.dot {
        writeln!(io.stderr)?;
    }
    print_blocks(
        archive.len() as u64,
        cfg.quiet,
        cfg.effective_block_bytes(),
        io,
    )?;
    Ok(0)
}

fn run_pass(cfg: &Config, input: &[u8], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let dest_root = fsutil::resolve(ctx, &cfg.destination);
    if cfg.make_dirs {
        let _ = fs::create_dir_all(&dest_root);
    }

    let mut failed = false;
    for line in name_list(input) {
        let shown = display_name(&line);
        let src = member_source(cfg, ctx, &line);
        let Ok(meta) = fs::metadata(&src) else {
            writeln!(io.stderr, "cpio: {shown}: No such file or directory")?;
            failed = true;
            continue;
        };
        let dst = fsutil::resolve(ctx, format!("{}/{}", cfg.destination, os_name(&line)));
        let dst = dst.to_string_lossy().into_owned();
        if cfg.make_dirs {
            if let Some(parent) = Path::new(&dst).parent() {
                let _ = fs::create_dir_all(parent);
            }
        }
        if meta.is_dir() {
            if cfg.make_dirs {
                let _ = fs::create_dir_all(&dst);
            }
        } else {
            let Ok(content) = fs::read(&src) else {
                writeln!(io.stderr, "cpio: {shown}: Cannot open, skipped.")?;
                failed = true;
                continue;
            };
            if fs::write(&dst, &content).is_err() {
                writeln!(io.stderr, "cpio: warning: cannot write file '{shown}'")?;
                failed = true;
                continue;
            }
            if cfg.preserve_time {
                set_mtime(ctx, &dst, path_mtime(&meta), false);
            }
        }
        if cfg.verbose {
            writeln!(io.stderr, "{}/{}", cfg.destination, shown)?;
        }
        if cfg.dot {
            write!(io.stderr, ".")?;
        }
    }
    if cfg.dot {
        writeln!(io.stderr)?;
    }
    Ok(if failed { 1 } else { 0 })
}

fn run_list(cfg: &Config, archive: &[u8], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut pos = 0usize;
    let mut any = false;
    while pos < archive.len() {
        let Some(m) = parse_member(archive, pos) else {
            if !any {
                writeln!(
                    io.stderr,
                    "cpio: unsupported archive format (bad magic number)"
                )?;
                return Ok(2);
            }
            break;
        };
        if m.is_trailer() {
            break;
        }
        any = true;
        if m.data_offset + m.filesize as usize > archive.len() {
            break;
        }
        if cfg.verbose {
            let mut line_out = format!(
                "{} {:3} {:<8} {:<8} {:8} {} {}",
                mode_string(m.mode),
                m.nlink,
                m.uid,
                m.gid,
                m.filesize,
                list_date(m.mtime, ctx),
                display_name(&m.name)
            );
            if (m.mode & 0o170000) == 0o120000 {
                let target =
                    display_name(&archive[m.data_offset..m.data_offset + m.filesize as usize]);
                line_out.push_str(" -> ");
                line_out.push_str(&target);
            }
            writeln!(io.stdout, "{line_out}")?;
        } else {
            writeln!(io.stdout, "{}", display_name(&m.name))?;
        }
        pos = m.span_end();
    }
    print_blocks(
        archive.len() as u64,
        cfg.quiet,
        cfg.effective_block_bytes(),
        io,
    )?;
    Ok(0)
}

fn usage_failure(io: &mut Io, message: &str) -> CmdResult {
    writeln!(io.stderr, "cpio: {message}")?;
    writeln!(
        io.stderr,
        "Try 'cpio --help' or 'cpio --usage' for more information."
    )?;
    Ok(2)
}

pub fn cpio_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("cpio", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    // GNU diagnoses the first conflict in option order. Listing is a modifier.
    let mut mode_seen = false;
    let mut format_seen = false;
    for event in &p.events {
        match event.key.as_str() {
            "create" | "extract" | "pass-through" => {
                if mode_seen {
                    return usage_failure(io, "Mode already defined");
                }
                mode_seen = true;
            }
            "format" => {
                if format_seen {
                    return usage_failure(io, "Archive format multiply defined");
                }
                let fmt = event.value.as_deref().unwrap_or_default();
                let known = [
                    "newc", "crc", "odc", "bin", "ustar", "tar", "hpodc", "hpbin",
                ];
                if !known.contains(&fmt.to_ascii_lowercase().as_str()) {
                    return usage_failure(
                        io,
                        &format!("invalid archive format `{fmt}'; valid formats are:\ncrc newc odc bin ustar tar (all-caps also recognized)"),
                    );
                }
                format_seen = true;
            }
            _ => {}
        }
    }
    if p.has(argopt::HELP) {
        write!(io.stdout, "{CPIO_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) {
        write!(io.stdout, "{CPIO_VERSION}")?;
        return Ok(0);
    }

    let create = p.has("create");
    let list = p.has("list");
    let pass_through = p.has("pass-through");
    let mut extract = p.has("extract");
    if !create && !extract && !list && !pass_through {
        writeln!(io.stderr, "cpio: You must specify one of -oipt options.")?;
        writeln!(
            io.stdout,
            "Usage: cpio -o | cpio -i | cpio -t | cpio -p dest"
        )?;
        return Ok(2);
    }
    // Unlike a repeated -H, this is checked after help and destination arity.
    if (create && !p.positionals.is_empty()) || (pass_through && p.positionals.len() > 1) {
        return usage_failure(io, "Too many arguments");
    }
    if pass_through && p.positionals.is_empty() {
        return usage_failure(io, "Not enough arguments");
    }
    if pass_through && format_seen {
        return usage_failure(
            io,
            "Archive format is not specified in copy-pass mode (use --format option)",
        );
    }
    if list && (create || pass_through) {
        writeln!(
            io.stderr,
            "cpio: --list is meaningless with --create/--pass-through"
        )?;
        return Ok(2);
    }
    if list {
        extract = true;
    }

    let block_bytes = if let Some(bs) = p.value_of("block-size") {
        if bs.is_empty() || !bs.bytes().all(|b| b.is_ascii_digit()) {
            writeln!(io.stderr, "cpio: invalid block size")?;
            return Ok(2);
        }
        let units = bs.parse::<u64>().unwrap_or(0);
        if units == 0 {
            writeln!(io.stderr, "cpio: invalid block size")?;
            return Ok(2);
        }
        units * 512
    } else {
        0
    };

    let destination = if pass_through {
        match p.positionals.first() {
            Some(d) if !d.is_empty() => d.to_string_lossy().into_owned(),
            _ => {
                writeln!(
                    io.stderr,
                    "cpio: copy-pass mode requires a destination directory"
                )?;
                return Ok(2);
            }
        }
    } else {
        String::new()
    };

    let append = p.has("append");
    let file = p.value_of("file").unwrap_or("").to_string();
    if append && !create {
        writeln!(
            io.stderr,
            "cpio: --append can only be used with --create (-o)"
        )?;
        return Ok(2);
    }
    if append && file.is_empty() {
        writeln!(
            io.stderr,
            "cpio: --append is used but no archive file name is given (use -F or -O options)"
        )?;
        return Ok(2);
    }

    let mut crc_format = false;
    if let Some(fmt) = p.value_of("format") {
        let lower = fmt.to_ascii_lowercase();
        if lower != "newc" && lower != "crc" {
            let op = if create { "--create" } else { "reading" };
            // Fatal refusal, so status 2 like every other fatal error here.
            // GNU exits 0 because it implements the 070707 writer; this port
            // refuses a format it knows and does not implement. The missing
            // bin reader/writer is the real gap and lives on its own item.
            writeln!(
                io.stderr,
                "cpio: archive format '{fmt}' is not supported for {op} (supported: newc, crc)"
            )?;
            return Ok(2);
        }
        crc_format = lower == "crc";
    }

    let cfg = Config {
        create,
        extract,
        list,
        pass_through,
        make_dirs: p.has("make-directories"),
        preserve_time: p.has("preserve-modification-time"),
        unconditional: p.has("unconditional"),
        verbose: p.has("verbose"),
        quiet: p.has("quiet"),
        crc_format,
        file,
        append,
        absolute_filenames: p.has("absolute-filenames"),
        block_size_flag: p.has("B"),
        block_bytes,
        device_independent: p.has("device-independent") || p.has("reproducible"),
        dot: p.has("dot"),
        directory: p.value_of("directory").unwrap_or("").to_string(),
        destination,
    };

    let input_bytes = if !cfg.create && !cfg.file.is_empty() {
        let arch_path = fsutil::resolve(ctx, &cfg.file);
        match fs::read(&arch_path) {
            Ok(b) => b,
            Err(_) => {
                writeln!(io.stderr, "cpio: cannot open archive '{}'", cfg.file)?;
                return Ok(2);
            }
        }
    } else {
        let mut buf = Vec::new();
        io.stdin.read_to_end(&mut buf)?;
        buf
    };

    if cfg.create {
        let existing = if cfg.append {
            fs::read(fsutil::resolve(ctx, &cfg.file)).unwrap_or_default()
        } else {
            Vec::new()
        };
        return run_create(&cfg, &input_bytes, &existing, io, ctx);
    }
    if cfg.pass_through {
        return run_pass(&cfg, &input_bytes, io, ctx);
    }
    if cfg.list {
        return run_list(&cfg, &input_bytes, io, ctx);
    }
    run_extract(&cfg, &input_bytes, io, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn rejects_format_conflicts_in_argument_order() {
        let sb = ScratchCtx::new("cpio-format");
        let ctx = sb.ctx();
        let repeated = "Archive format multiply defined";
        let pass = "Archive format is not specified in copy-pass mode (use --format option)";
        for (args, message) in [
            (&["-oHnewc", "-Hcrc"][..], repeated),
            (&["-H", "crc", "--format=crc", "-oi"], repeated),
            (&["-Hnewc", "-oi", "-Hcrc"], "Mode already defined"),
            (&["-pHcrc", "."], pass),
            (&["--format=newc", "--pass-through", "."], pass),
            (&["-p", "-Hnewc"], "Not enough arguments"),
            (&["-p", "-Hcrc", ".", "."], "Too many arguments"),
            (&["-pHcrc", ".", "--help"], "Too many arguments"),
            (&["-pHcrc", ".", "--version"], "Too many arguments"),
            (&["-p", ".", "-o"], "Too many arguments"),
            (&["-o", "file", "--help"], "Too many arguments"),
            (&["-p", "-F", "archive", "-o"], "Mode already defined"),
        ] {
            let mut h = MemIo::new("");
            let rc = cpio_cmd(&os(args), &mut h.split(), &ctx).unwrap();
            assert_eq!(rc, 2, "{args:?}");
            assert!(h.out().is_empty(), "{args:?}");
            assert_eq!(
                h.err(),
                format!("cpio: {message}\nTry 'cpio --help' or 'cpio --usage' for more information.\n"),
                "{args:?}"
            );
        }
    }

    #[test]
    fn rejects_a_second_operation_before_opening_the_archive() {
        let sb = ScratchCtx::new("cpio-mode");
        let ctx = sb.ctx();
        for args in [
            &["-oi"][..],
            &["-ip"],
            &["-po"],
            &["-oo"],
            &["--extract", "-i"],
            &["-p", "--pass-through"],
            &["--create", "--extract", "-F", "out.cpio"],
        ] {
            let mut h = MemIo::new("");
            let rc = cpio_cmd(&os(args), &mut h.split(), &ctx).unwrap();
            assert_eq!(rc, 2, "{args:?}");
            assert!(h.out().is_empty(), "{args:?}");
            assert_eq!(
                h.err(),
                "cpio: Mode already defined\nTry 'cpio --help' or 'cpio --usage' for more information.\n",
                "{args:?}"
            );
            assert!(!sb.path("out.cpio").exists());
        }
    }

    #[test]
    fn cpio_create_and_list_roundtrip() {
        let sb = ScratchCtx::new("cpio");
        fs::write(sb.path("hello.txt"), b"hello cpio").unwrap();
        let ctx = sb.ctx();

        let mut h = MemIo::new("hello.txt\n");
        let mut io = h.split();
        let rc = cpio_cmd(
            &os(&["-o", "-H", "crc", "--quiet", "-F", "out.cpio"]),
            &mut io,
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 0);

        let mut h2 = MemIo::new("");
        let mut io2 = h2.split();
        let rc2 = cpio_cmd(&os(&["-t", "--quiet", "-F", "out.cpio"]), &mut io2, &ctx).unwrap();
        assert_eq!(rc2, 0);
        assert_eq!(h2.out(), "hello.txt\n");
    }

    /// The default output format is `newc` (070701), a deliberate product
    /// decision, not an inheritance: see DOCS/cpio-default-format.md. GNU
    /// cpio's own default is the legacy `bin` (070707), which it points
    /// users away from with `-H newc`; newc is what every modern archiver
    /// writes, and interop was measured both ways (GNU extracts and lists
    /// this port's default archives; the port extracts GNU's `-H newc`).
    ///
    /// This test pins the magic so a refactor cannot change the default
    /// silently. If it ever needs to change, change the DOCS entry first.
    #[test]
    fn default_format_is_newc() {
        let sb = ScratchCtx::new("cpio-default");
        fs::write(sb.path("f"), b"x").unwrap();
        let ctx = sb.ctx();

        // no -H at all: the decision under test
        let mut h = MemIo::new("f\n");
        let mut io = h.split();
        let rc = cpio_cmd(&os(&["-o", "--quiet", "-F", "d.cpio"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);

        let bytes = fs::read(sb.path("d.cpio")).unwrap();
        assert_eq!(
            &bytes[..6],
            b"070701",
            "default archive magic must be newc (070701)"
        );
        // and explicitly asking for crc still yields 070702
        let mut h2 = MemIo::new("f\n");
        let mut io2 = h2.split();
        assert_eq!(
            cpio_cmd(
                &os(&["-o", "-H", "crc", "--quiet", "-F", "c.cpio"]),
                &mut io2,
                &ctx
            )
            .unwrap(),
            0
        );
        let crc = fs::read(sb.path("c.cpio")).unwrap();
        assert_eq!(&crc[..6], b"070702");
    }

    /// Fatal usage/format/archive errors exit 2, matching cpio 2.15
    /// (`initialize_exit_failure(2)`). A blanket change to 1 was the old
    /// behaviour at 14 sites; this pins three of them, including the one
    /// where GNU itself exits 0.
    #[test]
    fn fatal_errors_exit_two() {
        let sb = ScratchCtx::new("cpio-exit");
        let ctx = sb.ctx();

        // no -o/-i/-t/-p mode
        let mut h = MemIo::new("");
        assert_eq!(cpio_cmd(&os(&[]), &mut h.split(), &ctx).unwrap(), 2);

        // unknown -H name
        let mut h2 = MemIo::new("");
        assert_eq!(
            cpio_cmd(&os(&["-o", "-H", "nosuch"]), &mut h2.split(), &ctx).unwrap(),
            2
        );

        // known-but-unimplemented -H (bin/odc/tar): GNU exits 0 because it
        // implements the 070707 writer; this port refuses a format it knows
        // and does not support, so it is a fatal refusal like the rest and
        // exits 2. The missing bin reader/writer is the real gap and is
        // tracked on its own item.
        let mut h3 = MemIo::new("");
        assert_eq!(
            cpio_cmd(&os(&["-o", "-H", "bin", "--quiet"]), &mut h3.split(), &ctx).unwrap(),
            2
        );
    }

    /// A checksum mismatch is reported once per regular member, with GNU
    /// copyin.c's wording: `<name>: checksum error (0x<computed>,
    /// should be 0x<stored>)`. This is one of only two i18n paths the port
    /// has (`command.cpio.error.checksum`), and it had no pin at any level,
    /// so a refactor could drop the message, print it for the wrong member,
    /// or silently keep the corrupt bytes.
    #[test]
    fn crc_mismatch_reports_checksum_error() {
        let sb = ScratchCtx::new("cpio-crc");
        fs::write(sb.path("payload.txt"), b"checksum-me\n").unwrap();
        let ctx = sb.ctx();

        let mut h = MemIo::new("payload.txt\n");
        let rc = cpio_cmd(
            &os(&["-o", "-H", "crc", "--quiet", "-F", "bad.cpio"]),
            &mut h.split(),
            &ctx,
        )
        .unwrap();
        assert_eq!(rc, 0);

        // Corrupt one payload byte in place: the stored c_check no longer
        // matches, exactly the archive damage GNU detects on copy-in.
        let mut bytes = fs::read(sb.path("bad.cpio")).unwrap();
        let at = bytes
            .windows(b"checksum-me".len())
            .position(|w| w == b"checksum-me")
            .expect("payload in archive");
        bytes[at] = b'X';
        fs::write(sb.path("bad.cpio"), &bytes).unwrap();

        let mut h2 = MemIo::new("");
        let rc2 = cpio_cmd(
            &os(&["-i", "--quiet", "-F", "bad.cpio", "-u"]),
            &mut h2.split(),
            &ctx,
        )
        .unwrap();
        // GNU 2.15 keeps going after a checksum mismatch and exits 0; the
        // message is the contract under test, not the status.
        assert_eq!(rc2, 0);
        let err = h2.err();
        let computed = bytes_sum(b"Xhecksum-me\n");
        let stored = bytes_sum(b"checksum-me\n");
        let expect =
            format!("cpio: payload.txt: checksum error (0x{computed:x}, should be 0x{stored:x})\n");
        assert!(
            err.starts_with(&expect),
            "GNU copyin.c wording, got {err:?}"
        );
    }

    fn bytes_sum(data: &[u8]) -> u64 {
        data.iter().map(|&b| b as u64).sum::<u64>() & 0xffff_ffff
    }

    /// `-tv` prints GNU's `long_format` columns: the mode string, nlink,
    /// uid/gid, size, the local-time date and the member name. The date
    /// column is the one that regressed silently (it was pure UTC), so the
    /// pin fixes the zone it must read: TZ decides, like `localtime` does
    /// for GNU. TZ=UTC and TZ=UTC+8 (eight hours west) must differ by the
    /// offset for the same archived mtime.
    #[test]
    fn tv_listing_uses_the_tz_zone() {
        let sb = ScratchCtx::new("cpio-tv");
        fs::write(sb.path("v.txt"), b"abc").unwrap();
        let ctx = sb.ctx();
        let mut h = MemIo::new("v.txt\n");
        assert_eq!(
            cpio_cmd(
                &os(&["-o", "--quiet", "-F", "v.cpio"]),
                &mut h.split(),
                &ctx
            )
            .unwrap(),
            0
        );

        // Long past the six-month "recent" window, so GNU prints the year
        // form (`Mon DD  YYYY`) and the day/month/year carry the zone shift.
        let mut bytes = fs::read(sb.path("v.cpio")).unwrap();
        let mtime_offset = 6 + 8 * 5; // magic + ino, mode, uid, gid, nlink
        bytes[mtime_offset..mtime_offset + 8].copy_from_slice(b"5f1a2b3c");
        fs::write(sb.path("v.cpio"), &bytes).unwrap();

        let run = |tz: &str| -> String {
            let sb2 = ScratchCtx::new("cpio-tv-run");
            fs::copy(sb.path("v.cpio"), sb2.path("v.cpio")).unwrap();
            let mut sc = sb2;
            sc.env.set("TZ", tz);
            let ctx2 = sc.ctx();
            let mut out = MemIo::new("");
            assert_eq!(
                cpio_cmd(
                    &os(&["-t", "-v", "--quiet", "-F", "v.cpio"]),
                    &mut out.split(),
                    &ctx2
                )
                .unwrap(),
                0
            );
            out.out()
        };

        let utc = run("UTC");
        let west8 = run("UTC+8");
        assert_eq!(utc.lines().count(), 1, "{utc:?}");
        assert!(utc.starts_with("-rw-r--r--"), "{utc:?}");
        assert!(utc.ends_with(" v.txt\n"), "{utc:?}");
        assert_ne!(
            utc, west8,
            "the date column must honour TZ: {utc:?} vs {west8:?}"
        );
    }
}
