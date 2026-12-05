//! `cpio` — copy files to and from archives (newc 070701 / crc 070702, #1488).
//!
//! `std`-only, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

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

const CPIO_HELP: &str = "\
Usage: cpio [OPTION]... [destination-directory]

Copy files to and from archives (newc 070701, crc 070702).

  -o, --create                    create archive
  -i, --extract                   extract archive
  -t, --list                      list archive contents
  -p, --pass-through              run in copy-pass mode
  -d, --make-directories          create leading directories where needed
  -m, --preserve-modification-time
                                  preserve modification time
  -u, --unconditional             replace files unconditionally
  -v, --verbose                   verbose output
      --quiet                     do not print the number of blocks copied
  -F, --file=FILE                 use given archive FILE instead of stdin/stdout
  -H, --format=FORMAT             use given archive FORMAT (newc, crc)
  -R, --owner=USER[:GROUP]        set the ownership of all files
  -A, --append                    append to an existing archive
      --absolute-filenames        do not strip leading '/' characters
  -B                              set I/O block size to 5120 bytes
      --block-size=BLOCK-SIZE     set I/O block size to BLOCK-SIZE x 512 bytes
  -L, --dereference               dereference symbolic links
      --device-independent, --reproducible
                                  write reproducible archives
  -D, --directory=DIR             change to directory DIR
  -V, --dot                       print a dot for each file processed
  -a, --reset-access-time         reset access times of input files
      --help                      display this help and exit
      --version                   output version information and exit
";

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

fn list_date(mtime: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let recent = mtime <= now && (now - mtime) < (31556952 / 2);
    let days = (mtime / 86400) as i64;
    let rem = mtime % 86400;
    let (y, m, d) = civil_from_days(days);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let mon = MONTHS.get((m.saturating_sub(1)) as usize).unwrap_or(&"Jan");
    if recent {
        format!("{mon} {d:2} {hh:02}:{mm:02}")
    } else {
        format!("{mon} {d:2}  {y:04}")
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

fn is_rooted_name(name: &str) -> bool {
    let b = name.as_bytes();
    if b.is_empty() {
        return false;
    }
    b[0] == b'/' || b[0] == b'\\' || (b.len() >= 2 && b[1] == b':')
}

fn member_source(cfg: &Config, ctx: &Ctx, name: &str) -> PathBuf {
    if !cfg.directory.is_empty() && !is_rooted_name(name) {
        fsutil::resolve(ctx, format!("{}/{}", cfg.directory, name))
    } else {
        fsutil::resolve(ctx, name)
    }
}

fn member_target(cfg: &Config, ctx: &Ctx, name: &str) -> PathBuf {
    if cfg.absolute_filenames {
        PathBuf::from(name)
    } else {
        member_source(cfg, ctx, name)
    }
}

fn set_mtime(path: &Path, mtime: u64) {
    if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
        let t = UNIX_EPOCH + Duration::from_secs(mtime);
        let _ = f.set_modified(t);
    }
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
    name: String,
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
    let name =
        String::from_utf8_lossy(&archive[name_offset..name_offset + namesize - 1]).into_owned();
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
        if m.name == "TRAILER!!!" {
            return Some(pos);
        }
        pos = m.span_end();
    }
    None
}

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

fn run_create(cfg: &Config, input: &str, existing: &[u8], io: &mut Io, ctx: &Ctx) -> CmdResult {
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

    for raw_line in input.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        let src = member_source(cfg, ctx, line);
        let meta = match fs::metadata(&src) {
            Ok(m) => m,
            Err(e) => {
                writeln!(io.stderr, "cpio: {line}: {}", fsutil::reason(&e))?;
                failed = true;
                continue;
            }
        };
        let is_dir = meta.is_dir();
        let readonly = meta.permissions().readonly();
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let content = if is_dir {
            Vec::new()
        } else {
            match fs::read(&src) {
                Ok(b) => b,
                Err(_) => {
                    writeln!(io.stderr, "cpio: warning: cannot read file '{line}'")?;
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
        archive.extend_from_slice(line.as_bytes());
        archive.push(0);
        while archive.len() % 4 != 0 {
            archive.push(0);
        }

        if cfg.verbose {
            writeln!(io.stderr, "{line}")?;
        }
        if cfg.dot {
            write!(io.stderr, ".")?;
        }

        if !is_dir {
            archive.extend_from_slice(&content);
            while archive.len() % 4 != 0 {
                archive.push(0);
            }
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
    while archive.len() % 4 != 0 {
        archive.push(0);
    }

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
        if m.name == "TRAILER!!!" {
            break;
        }
        any = true;
        let end = m.span_end();
        if m.data_offset + m.filesize as usize > archive.len() {
            break;
        }
        let data = &archive[m.data_offset..m.data_offset + m.filesize as usize];
        let ftype = m.mode & 0o170000;

        if m.crc && ftype == 0o100000 {
            let computed = data_checksum(data);
            if computed != m.check {
                let detail = format!(" (0x{computed:x}, should be 0x{:x})", m.check);
                let msg = winux_core::i18n::format_with_fallback(
                    ctx.host.message("command.cpio.error.checksum"),
                    format!("cpio: {}: checksum error{detail}", m.name),
                    &[("0", m.name.as_str()), ("1", detail.as_str())],
                );
                writeln!(io.stderr, "{msg}")?;
            }
        }

        if cfg.verbose {
            writeln!(io.stderr, "{}", m.name)?;
        }
        if cfg.dot {
            write!(io.stderr, ".")?;
        }

        let target = member_target(cfg, ctx, &m.name);
        if cfg.make_dirs {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
        }

        if ftype == 0o040000 {
            let _ = fs::create_dir_all(&target);
            if cfg.preserve_time {
                set_mtime(&target, m.mtime);
            }
        } else if ftype == 0o100000 || ftype == 0 {
            if !cfg.unconditional {
                if let Ok(existing) = fs::metadata(&target) {
                    if !existing.is_dir() {
                        let existing_mtime = existing
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        if m.mtime <= existing_mtime {
                            let msg = winux_core::i18n::format_with_fallback(
                                ctx.host.message("command.cpio.error.not_created"),
                                format!(
                                    "cpio: {} not created: newer or same age version exists",
                                    m.name
                                ),
                                &[("0", m.name.as_str())],
                            );
                            writeln!(io.stderr, "{msg}")?;
                            pos = end;
                            continue;
                        }
                    }
                }
            }
            if fs::write(&target, data).is_err() {
                writeln!(io.stderr, "cpio: warning: cannot write file '{}'", m.name)?;
            } else if cfg.preserve_time {
                set_mtime(&target, m.mtime);
            }
        } else if ftype == 0o120000 {
            let link_target = String::from_utf8_lossy(data).into_owned();
            let _ = fs::remove_file(&target);
            #[cfg(windows)]
            {
                if std::os::windows::fs::symlink_file(&link_target, &target).is_err() {
                    writeln!(
                        io.stderr,
                        "cpio: warning: cannot create symlink '{}'",
                        m.name
                    )?;
                }
            }
            #[cfg(unix)]
            {
                if std::os::unix::fs::symlink(&link_target, &target).is_err() {
                    writeln!(
                        io.stderr,
                        "cpio: warning: cannot create symlink '{}'",
                        m.name
                    )?;
                }
            }
        } else {
            writeln!(
                io.stderr,
                "cpio: warning: unsupported file type for '{}'",
                m.name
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

fn run_pass(cfg: &Config, input: &str, io: &mut Io, ctx: &Ctx) -> CmdResult {
    let dest_root = fsutil::resolve(ctx, &cfg.destination);
    if cfg.make_dirs {
        let _ = fs::create_dir_all(&dest_root);
    }

    let mut failed = false;
    for raw_line in input.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        let src = member_source(cfg, ctx, line);
        let Ok(meta) = fs::metadata(&src) else {
            writeln!(io.stderr, "cpio: {line}: No such file or directory")?;
            failed = true;
            continue;
        };
        let dst = fsutil::resolve(ctx, format!("{}/{}", cfg.destination, line));
        if cfg.make_dirs {
            if let Some(parent) = dst.parent() {
                let _ = fs::create_dir_all(parent);
            }
        }
        if meta.is_dir() {
            if cfg.make_dirs {
                let _ = fs::create_dir_all(&dst);
            }
        } else {
            let Ok(content) = fs::read(&src) else {
                writeln!(io.stderr, "cpio: {line}: Cannot open, skipped.")?;
                failed = true;
                continue;
            };
            if fs::write(&dst, &content).is_err() {
                writeln!(io.stderr, "cpio: warning: cannot write file '{line}'")?;
                failed = true;
                continue;
            }
            if cfg.preserve_time {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                set_mtime(&dst, mtime);
            }
        }
        if cfg.verbose {
            writeln!(io.stderr, "{}/{}", cfg.destination, line)?;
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

fn run_list(cfg: &Config, archive: &[u8], io: &mut Io) -> CmdResult {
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
        if m.name == "TRAILER!!!" {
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
                list_date(m.mtime),
                m.name
            );
            if (m.mode & 0o170000) == 0o120000 {
                let target = String::from_utf8_lossy(
                    &archive[m.data_offset..m.data_offset + m.filesize as usize],
                );
                line_out.push_str(" -> ");
                line_out.push_str(&target);
            }
            writeln!(io.stdout, "{line_out}")?;
        } else {
            writeln!(io.stdout, "{}", m.name)?;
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

pub fn cpio_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("cpio", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{CPIO_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) {
        write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("cpio", "WinuxCmd")
        )?;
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
        let known = [
            "newc", "crc", "odc", "bin", "ustar", "tar", "hpodc", "hpbin",
        ];
        if !known.contains(&lower.as_str()) {
            writeln!(
                io.stderr,
                "cpio: invalid archive format `{fmt}'; valid formats are:\ncrc newc odc bin ustar tar (all-caps also recognized)"
            )?;
            return Ok(2);
        }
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
        let input_str = String::from_utf8_lossy(&input_bytes);
        return run_create(&cfg, &input_str, &existing, io, ctx);
    }
    if cfg.pass_through {
        let input_str = String::from_utf8_lossy(&input_bytes);
        return run_pass(&cfg, &input_str, io, ctx);
    }
    if cfg.list {
        return run_list(&cfg, &input_bytes, io);
    }
    run_extract(&cfg, &input_bytes, io, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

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
            cpio_cmd(&os(&["-o", "-H", "crc", "--quiet", "-F", "c.cpio"]), &mut io2, &ctx)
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
}
