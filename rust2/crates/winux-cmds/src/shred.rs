//! `shred` — overwrite a file repeatedly to hide its contents (`#1488`).
//!
//! Ported from `src/commands/shred.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('f'),
        long: "force",
        takes_value: false,
    },
    OptSpec {
        short: Some('n'),
        long: "iterations",
        takes_value: true,
    },
    OptSpec {
        short: Some('u'),
        long: "u",
        takes_value: false,
    },
    OptSpec {
        short: Some('z'),
        long: "zero",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "random-source",
        takes_value: true,
    },
    OptSpec {
        short: Some('s'),
        long: "size",
        takes_value: true,
    },
    OptSpec {
        short: Some('x'),
        long: "exact",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "remove",
        takes_value: false,
    },
];

const HELP: &str = "\
Usage: shred [OPTION]... FILE...
Overwrite the specified FILE(s) repeatedly to help prevent data recovery.

  -f, --force                  ignore write-protection
  -n, --iterations=N           overwrite N times (default 3)
      --random-source=FILE     use FILE as the source of random data
  -s, --size=N                 shred only BYTES bytes instead of the whole file
  -u                           truncate and remove file after overwriting
      --remove[=HOW]           truncate and remove FILE after overwriting; HOW can be 'unlink', 'wipe', or 'wipesync'
  -v, --verbose                show progress
  -x, --exact                  do not round file size up to the next full block
  -z, --zero                   add a final overwrite with zeros to hide shredding
      --help                   display this help and exit
      --version                output version information and exit

Examples:
  shred -v -n 5 secret.txt
  shred -f -u -z keyfile.bin
";

#[cfg(windows)]
mod sys {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn SystemFunction036(buf: *mut u8, len: u32) -> u8;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetVolumePathNameW(
            lpszFileName: *const u16,
            lpszVolumePathName: *mut u16,
            cchBufferLength: u32,
        ) -> i32;
        fn GetDiskFreeSpaceW(
            lpRootPathName: *const u16,
            lpSectorsPerCluster: *mut u32,
            lpBytesPerSector: *mut u32,
            lpNumberOfFreeClusters: *mut u32,
            lpTotalNumberOfClusters: *mut u32,
        ) -> i32;
        fn GetStdHandle(nStdHandle: u32) -> isize;
        fn GetFileType(hFile: isize) -> u32;
        fn GetConsoleMode(hConsoleHandle: isize, lpMode: *mut u32) -> i32;
    }

    pub fn fill_csprng(buf: &mut [u8]) -> bool {
        let mut offset = 0usize;
        while offset < buf.len() {
            let chunk = (buf.len() - offset).min(u32::MAX as usize) as u32;
            let ok = unsafe { SystemFunction036(buf[offset..].as_mut_ptr(), chunk) };
            if ok == 0 {
                return false;
            }
            offset += chunk as usize;
        }
        true
    }

    pub fn block_size_for(path: &Path) -> u64 {
        let wide: Vec<u16> = OsStr::new(path.as_os_str())
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut vol = [0u16; 260];
        unsafe {
            if GetVolumePathNameW(wide.as_ptr(), vol.as_mut_ptr(), vol.len() as u32) != 0 {
                let mut spc = 0u32;
                let mut bps = 0u32;
                let mut unused1 = 0u32;
                let mut unused2 = 0u32;
                if GetDiskFreeSpaceW(
                    vol.as_ptr(),
                    &mut spc,
                    &mut bps,
                    &mut unused1,
                    &mut unused2,
                ) != 0
                    && spc > 0
                    && bps > 0
                {
                    return (spc as u64) * (bps as u64);
                }
            }
        }
        512
    }

    pub fn check_stdout_valid_for_shred() -> bool {
        const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
        const FILE_TYPE_CHAR: u32 = 0x0002;
        const FILE_TYPE_PIPE: u32 = 0x0003;
        let h = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if h == 0 || h == -1 {
            return false;
        }
        let ftype = unsafe { GetFileType(h) };
        if ftype == FILE_TYPE_PIPE {
            return false;
        }
        if ftype == FILE_TYPE_CHAR {
            let mut mode = 0u32;
            if unsafe { GetConsoleMode(h, &mut mode) } != 0 {
                return false;
            }
        }
        true
    }
}

#[cfg(not(windows))]
mod sys {
    use std::fs::File;
    use std::io::Read;
    use std::path::Path;

    pub fn fill_csprng(buf: &mut [u8]) -> bool {
        if let Ok(mut f) = File::open("/dev/urandom") {
            return f.read_exact(buf).is_ok();
        }
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (i.wrapping_mul(31).wrapping_add(7)) as u8;
        }
        true
    }

    pub fn block_size_for(_path: &Path) -> u64 {
        4096
    }

    pub fn check_stdout_valid_for_shred() -> bool {
        true
    }
}

fn parse_passes(v: &str) -> Result<u64, String> {
    let trimmed = v.trim_start_matches([' ', '\t']);
    if trimmed.starts_with('-') {
        return Err(format!("shred: invalid number of passes: '{v}'"));
    }
    let digits = trimmed.strip_prefix('+').unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("shred: invalid number of passes: '{v}'"));
    }
    let max_allowed = u64::MAX / 4;
    let Ok(val) = digits.parse::<u64>() else {
        return Err(format!(
            "shred: invalid number of passes: '{v}': Value too large for defined data type"
        ));
    };
    if val > max_allowed {
        return Err(format!(
            "shred: invalid number of passes: '{v}': Value too large for defined data type"
        ));
    }
    Ok(val)
}

fn parse_size(s: &str) -> Result<u64, String> {
    let trimmed = s.trim_start_matches([' ', '\t']);
    if trimmed.starts_with('-') {
        return Err(format!("shred: invalid file size: '{s}'"));
    }
    if s.is_empty() {
        return Err(format!("shred: invalid file size: '{s}'"));
    }

    let (radix, rest) = if let Some(h) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        (16u32, h)
    } else if trimmed.starts_with('0')
        && trimmed.len() > 1
        && trimmed.as_bytes()[1].is_ascii_digit()
    {
        (8u32, &trimmed[1..])
    } else {
        (10u32, trimmed)
    };

    let mut split_idx = 0usize;
    for (i, b) in rest.bytes().enumerate() {
        let is_digit = match radix {
            16 => b.is_ascii_hexdigit(),
            8 => matches!(b, b'0'..=b'7'),
            _ => b.is_ascii_digit(),
        };
        if !is_digit {
            split_idx = i;
            break;
        }
        split_idx = i + 1;
    }

    let (num_str, suffix) = if split_idx == 0 {
        if radix == 8 {
            // "0" followed by non-octal digit
            let digits_end = trimmed
                .bytes()
                .position(|b| !b.is_ascii_digit())
                .unwrap_or(trimmed.len());
            (&trimmed[..digits_end], &trimmed[digits_end..])
        } else if radix == 16 {
            return Err(format!("shred: invalid file size: '{s}'"));
        } else {
            ("", trimmed)
        }
    } else {
        (&rest[..split_idx], &rest[split_idx..])
    };

    let mut overflow = false;
    let mut value: u64 = if num_str.is_empty() {
        1
    } else {
        match u64::from_str_radix(num_str, radix) {
            Ok(v) => v,
            Err(_) => {
                overflow = true;
                0
            }
        }
    };
    if value > i64::MAX as u64 {
        overflow = true;
    }

    let mut invalid = false;
    let mut mul = |m: u64| {
        if m != 0 && value > u64::MAX / m {
            overflow = true;
            return;
        }
        value *= m;
        if value > i64::MAX as u64 {
            overflow = true;
        }
    };

    if !suffix.is_empty() {
        let power_of = |c: char| -> Option<u32> {
            match c {
                'k' | 'K' => Some(1),
                'M' => Some(2),
                'G' => Some(3),
                'T' => Some(4),
                'P' => Some(5),
                'E' => Some(6),
                'Z' => Some(7),
                'Y' => Some(8),
                'R' => Some(9),
                'Q' => Some(10),
                _ => None,
            }
        };
        let chars: Vec<char> = suffix.chars().collect();
        let mut base = 0u64;
        let mut power = 0u32;
        if suffix == "b" {
            mul(512);
        } else if suffix == "c" {
            // x1
        } else if suffix == "B" {
            mul(1024);
        } else if chars.len() == 1 {
            if let Some(p) = power_of(chars[0]) {
                base = 1024;
                power = p;
            } else {
                invalid = true;
            }
        } else if chars.len() == 2 && (chars[1] == 'B' || chars[1] == 'D') {
            if let Some(p) = power_of(chars[0]) {
                base = 1000;
                power = p;
            } else {
                invalid = true;
            }
        } else if chars.len() == 3 && chars[1] == 'i' && chars[2] == 'B' {
            if let Some(p) = power_of(chars[0]) {
                base = 1024;
                power = p;
            } else {
                invalid = true;
            }
        } else {
            invalid = true;
        }
        if base != 0 {
            for _ in 0..power {
                mul(base);
            }
        }
    }

    if invalid {
        Err(format!("shred: invalid file size: '{s}'"))
    } else if overflow {
        Err(format!(
            "shred: invalid file size: '{s}': Value too large for defined data type"
        ))
    } else {
        Ok(value)
    }
}

fn sync_parent_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

fn remove_one(
    resolved: &Path,
    display: &str,
    remove_how: &str,
    verbose: bool,
    io: &mut Io,
) -> bool {
    let fail_remove = |io: &mut Io, e: &std::io::Error| -> bool {
        let _ = writeln!(
            io.stderr,
            "shred: {display}: failed to remove: {}",
            fsutil::reason(e)
        );
        false
    };

    if remove_how == "unlink" {
        return match fs::remove_file(resolved) {
            Ok(()) => true,
            Err(e) => fail_remove(io, &e),
        };
    }

    let dir_part = resolved.parent().unwrap_or_else(|| Path::new("."));
    let Some(base_name) = resolved.file_name().map(|s| s.to_string_lossy().into_owned()) else {
        let _ = writeln!(io.stderr, "shred: {display}: failed to remove: Invalid argument");
        return false;
    };
    if base_name.is_empty() {
        let _ = writeln!(io.stderr, "shred: {display}: failed to remove: Invalid argument");
        return false;
    }
    if verbose {
        let _ = writeln!(io.stderr, "shred: {display}: removing");
    }

    const NAMESET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut odometer = vec![0usize; base_name.len()];
    let advance_odometer = |odo: &mut [usize]| {
        for slot in odo.iter_mut().rev() {
            if *slot + 1 < NAMESET.len() {
                *slot += 1;
                return;
            }
            *slot = 0;
        }
    };

    let mut current = resolved.to_path_buf();
    for len in (1..=base_name.len()).rev() {
        let mut target: Option<PathBuf> = None;
        for _ in 0..4096 {
            let mut cand_name = String::with_capacity(len);
            for &idx in &odometer[..len] {
                cand_name.push(NAMESET[idx] as char);
            }
            let cand = dir_part.join(&cand_name);
            if fs::symlink_metadata(&cand).is_err() {
                target = Some(cand);
                break;
            }
            advance_odometer(&mut odometer);
        }
        let Some(tgt) = target else {
            let _ = writeln!(io.stderr, "shred: {display}: failed to remove: File exists");
            return false;
        };
        if let Err(e) = fs::rename(&current, &tgt) {
            return fail_remove(io, &e);
        }
        if verbose {
            let _ = writeln!(
                io.stderr,
                "shred: {display}: renamed to {}",
                tgt.to_string_lossy()
            );
        }
        if remove_how == "wipesync" {
            sync_parent_dir(dir_part);
        }
        current = tgt;
        advance_odometer(&mut odometer);
    }

    if let Err(e) = fs::remove_file(&current) {
        return fail_remove(io, &e);
    }
    if verbose {
        let _ = writeln!(io.stderr, "shred: {display}: removed");
    }
    true
}

pub fn shred_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let (remove_vals, rest_args) = argopt::extract_optional_long_values(args, "remove", "remove");
    let parsed = match argopt::parse("shred", &rest_args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(io.stdout, "{}", gnuhelp::coreutils_version("shred", "WinuxCmd"));
        return Ok(0);
    }

    let mut passes = 3u64;
    if let Some(n_val) = parsed.value_of("iterations") {
        match parse_passes(n_val) {
            Ok(p) => passes = p,
            Err(msg) => {
                let _ = writeln!(io.stderr, "{msg}");
                return Ok(1);
            }
        }
    }

    let force = parsed.has("force");
    let remove = parsed.has("u") || parsed.has("remove") || !remove_vals.is_empty();
    let mut remove_how = "wipesync".to_string();
    if let Some((_, how)) = remove_vals.last() {
        const WORDS: &[&str] = &["unlink", "wipe", "wipesync"];
        let mut matched: Option<&str> = None;
        let mut matches = 0usize;
        for &w in WORDS {
            if w == how {
                matched = Some(w);
                matches = 1;
                break;
            }
            if w.starts_with(how.as_str()) {
                matched = Some(w);
                matches += 1;
            }
        }
        if matches != 1 {
            let kind = if matches == 0 {
                "invalid argument"
            } else {
                "ambiguous argument"
            };
            let _ = writeln!(io.stderr, "shred: {kind} '{how}' for '--remove'");
            let _ = writeln!(io.stderr, "Valid arguments are:");
            let _ = writeln!(io.stderr, "  - 'unlink'");
            let _ = writeln!(io.stderr, "  - 'wipe'");
            let _ = writeln!(io.stderr, "  - 'wipesync'");
            let _ = writeln!(io.stderr, "Try 'shred --help' for more information.");
            return Ok(1);
        }
        remove_how = matched.unwrap().to_string();
    }

    let zero_fill = parsed.has("zero");
    let verbose = parsed.has("verbose");
    let exact = parsed.has("exact");
    let mut size_limit: Option<u64> = None;
    if let Some(s) = parsed.value_of("size") {
        match parse_size(s) {
            Ok(v) => size_limit = Some(v),
            Err(msg) => {
                let _ = writeln!(io.stderr, "{msg}");
                return Ok(1);
            }
        }
    }

    if parsed.positionals.is_empty() {
        let _ = writeln!(io.stderr, "shred: missing file operand");
        let _ = writeln!(io.stderr, "Try 'shred --help' for more information.");
        return Ok(1);
    }

    let mut random_source = String::new();
    for (k, v) in &parsed.values {
        if k == "random-source" {
            if !random_source.is_empty() && random_source != *v {
                let _ = writeln!(io.stderr, "shred: multiple random sources specified");
                return Ok(1);
            }
            random_source = v.clone();
        }
    }

    let mut source_file: Option<File> = if !random_source.is_empty() {
        let resolved = fsutil::resolve(ctx, &random_source);
        match File::open(&resolved) {
            Ok(f) => Some(f),
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "shred: {random_source}: {}",
                    fsutil::reason(&e)
                );
                return Ok(1);
            }
        }
    } else {
        None
    };

    let mut fill_random = |buf: &mut [u8]| -> bool {
        if let Some(ref mut f) = source_file {
            let mut done = 0usize;
            while done < buf.len() {
                match f.read(&mut buf[done..]) {
                    Ok(0) | Err(_) => return false,
                    Ok(n) => done += n,
                }
            }
            true
        } else {
            sys::fill_csprng(buf)
        }
    };

    let mut exit_code = 0u32;

    for pos in &parsed.positionals {
        let filename = pos.to_string_lossy();
        let jobs: Vec<(PathBuf, String)> = if glob::contains_wildcard(&filename) {
            match glob::glob_expand_in(ctx, &filename) {
                Some(files) if !files.is_empty() => files
                    .into_iter()
                    .map(|f| (fsutil::resolve(ctx, &f), f))
                    .collect(),
                _ => vec![(fsutil::resolve(ctx, filename.as_ref()), filename.into_owned())],
            }
        } else {
            vec![(fsutil::resolve(ctx, filename.as_ref()), filename.into_owned())]
        };

        for (resolved, exp) in jobs {
            let is_stdout = exp == "-";
            if is_stdout {
                if !sys::check_stdout_valid_for_shred() {
                    let _ = writeln!(io.stderr, "shred: -: invalid file type");
                    exit_code = 1;
                    continue;
                }
                let size = size_limit.unwrap_or(0);
                if size == 0 {
                    continue;
                }
                let total_passes = passes + if zero_fill { 1 } else { 0 };
                let mut wipe_ok = true;
                let mut buf = vec![0u8; 64 * 1024];
                for i in 0..passes {
                    let mut remaining = size;
                    while remaining > 0 {
                        let count = remaining.min(buf.len() as u64) as usize;
                        if !fill_random(&mut buf[..count]) || io.stdout.write_all(&buf[..count]).is_err() {
                            wipe_ok = false;
                            exit_code = 1;
                            break;
                        }
                        remaining -= count as u64;
                    }
                    if !wipe_ok {
                        break;
                    }
                    if verbose {
                        let _ = writeln!(
                            io.stderr,
                            "shred: -: pass {}/{total_passes} (random)...",
                            i + 1
                        );
                    }
                }
                if zero_fill && wipe_ok {
                    buf.fill(0);
                    let mut remaining = size;
                    while remaining > 0 {
                        let count = remaining.min(buf.len() as u64) as usize;
                        if io.stdout.write_all(&buf[..count]).is_err() {
                            wipe_ok = false;
                            exit_code = 1;
                            break;
                        }
                        remaining -= count as u64;
                    }
                    if wipe_ok && verbose {
                        let _ = writeln!(
                            io.stderr,
                            "shred: -: pass {}/{total_passes} (zero)...",
                            passes + 1
                        );
                    }
                }
                continue;
            }

            let mut file = match OpenOptions::new().write(true).open(&resolved) {
                Ok(f) => f,
                Err(e) => {
                    if force {
                        if let Ok(meta) = fs::metadata(&resolved) {
                            let mut perms = meta.permissions();
                            if perms.readonly() {
                                perms.set_readonly(false);
                                let _ = fs::set_permissions(&resolved, perms);
                            }
                        }
                    }
                    match OpenOptions::new().write(true).open(&resolved) {
                        Ok(f) => f,
                        Err(e2) => {
                            let reason = match fs::metadata(&resolved) {
                                Ok(m) if m.is_dir() => "Is a directory",
                                _ => fsutil::reason(if force { &e2 } else { &e }),
                            };
                            let _ = writeln!(
                                io.stderr,
                                "shred: {exp}: failed to open for writing: {reason}"
                            );
                            exit_code = 1;
                            continue;
                        }
                    }
                }
            };

            let mut size = file.metadata().map(|m| m.len()).unwrap_or(0);
            if let Some(lim) = size_limit {
                size = lim;
            } else if !exact && size > 0 {
                let block = sys::block_size_for(&resolved);
                size = size.div_ceil(block) * block;
            }

            if size == 0 {
                drop(file);
                if remove && !remove_one(&resolved, &exp, &remove_how, verbose, io) {
                    exit_code = 1;
                }
                continue;
            }

            let total_passes = passes + if zero_fill { 1 } else { 0 };
            let mut wipe_ok = true;
            let mut buf = vec![0u8; 64 * 1024];

            for i in 0..passes {
                if file.seek(SeekFrom::Start(0)).is_err() {
                    wipe_ok = false;
                    exit_code = 1;
                    break;
                }
                let mut remaining = size;
                while remaining > 0 {
                    let count = remaining.min(buf.len() as u64) as usize;
                    if !fill_random(&mut buf[..count]) || file.write_all(&buf[..count]).is_err() {
                        wipe_ok = false;
                        exit_code = 1;
                        break;
                    }
                    remaining -= count as u64;
                }
                if !wipe_ok {
                    break;
                }
                let _ = file.sync_data();
                if verbose {
                    let _ = writeln!(
                        io.stderr,
                        "shred: {exp}: pass {}/{total_passes} (random)...",
                        i + 1
                    );
                }
            }

            if zero_fill && wipe_ok {
                if file.seek(SeekFrom::Start(0)).is_err() {
                    wipe_ok = false;
                    exit_code = 1;
                } else {
                    buf.fill(0);
                    let mut remaining = size;
                    while remaining > 0 {
                        let count = remaining.min(buf.len() as u64) as usize;
                        if file.write_all(&buf[..count]).is_err() {
                            wipe_ok = false;
                            exit_code = 1;
                            break;
                        }
                        remaining -= count as u64;
                    }
                    if wipe_ok {
                        let _ = file.sync_data();
                        if verbose {
                            let _ = writeln!(
                                io.stderr,
                                "shred: {exp}: pass {}/{total_passes} (zero)...",
                                passes + 1
                            );
                        }
                    }
                }
            }

            if remove && wipe_ok {
                let _ = file.set_len(0);
            }
            drop(file);
            if remove && wipe_ok && !remove_one(&resolved, &exp, &remove_how, verbose, io) {
                exit_code = 1;
            }
        }
    }

    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn shred_exact_zero_and_remove() {
        let sc = ScratchCtx::new("shred-basic");
        let ctx = sc.ctx();
        std::fs::write(sc.path("s.bin"), "top-secret").unwrap();

        let mut io1 = MemIo::new("");
        let args1 = vec![
            OsString::from("-n"),
            OsString::from("1"),
            OsString::from("-z"),
            OsString::from("-x"),
            OsString::from("s.bin"),
        ];
        assert_eq!(shred_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        let wiped = std::fs::read(sc.path("s.bin")).unwrap();
        assert_eq!(wiped, vec![0u8; 10]);

        let mut io2 = MemIo::new("");
        let args2 = vec![
            OsString::from("-n"),
            OsString::from("1"),
            OsString::from("-u"),
            OsString::from("s.bin"),
        ];
        assert_eq!(shred_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert!(!sc.path("s.bin").exists());
    }

    #[test]
    fn invalid_options_reported_before_missing_operand() {
        let sc = ScratchCtx::new("shred-opts");
        let ctx = sc.ctx();

        let mut io = MemIo::new("");
        let args = vec![OsString::from("--remove=")];
        assert_eq!(shred_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert!(io.err().contains("ambiguous argument '' for '--remove'"));
    }
}
