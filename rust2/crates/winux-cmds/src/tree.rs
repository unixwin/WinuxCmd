//! `tree` — list contents of directories in a tree-like format (#1488).
//!
//! `std`-only, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{abs_path, strip_verbatim, tr, CmdResult, Ctx, Io, StdioMeta};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('a'), long: "all", takes_value: false },
    OptSpec { short: Some('d'), long: "", takes_value: false },
    OptSpec { short: Some('L'), long: "", takes_value: true },
    OptSpec { short: Some('f'), long: "", takes_value: false },
    OptSpec { short: Some('I'), long: "", takes_value: true },
    OptSpec { short: Some('P'), long: "", takes_value: true },
    OptSpec { short: Some('C'), long: "", takes_value: false },
    OptSpec { short: Some('s'), long: "", takes_value: false },
    OptSpec { short: Some('h'), long: "", takes_value: false },
    OptSpec { short: Some('t'), long: "", takes_value: false },
    OptSpec { short: None, long: "dirsfirst", takes_value: false },
    OptSpec { short: Some('o'), long: "", takes_value: true },
];

const TREE_HELP: &str = "\
Usage: tree [OPTION]... [DIRECTORY]...

List contents of directories in a tree-like format.

  -a, --all       all files are listed
  -d              list directories only
  -L level        max display depth of the directory tree
  -f              print the full path prefix for each file
  -I pattern      do not list files that match the given pattern
  -P pattern      list only those files that match the given pattern
  -C              colorize the output
  -s              print the size in bytes of each file
  -h              print the size in a more human readable way (implies -s)
  -t              sort files by last modification time
      --dirsfirst list directories before files
  -o filename     output to file instead of stdout
      --help      display this help and exit
      --version   output version information and exit
";

struct Config {
    show_all: bool,
    dirs_only: bool,
    max_depth: Option<usize>,
    full_path: bool,
    exclude_pattern: String,
    include_pattern: String,
    colorize: bool,
    show_size: bool,
    human_sizes: bool,
    sort_by_time: bool,
    dirs_first: bool,
}

struct FileInfo {
    name: String,
    full_path: PathBuf,
    is_dir: bool,
    is_link: bool,
    is_hidden: bool,
    size: u64,
    /// mtime as `time_t` seconds: tree.c's mtimesort compares `st_mtime`, so
    /// sub-second precision must not reorder entries. The raw SystemTime is
    /// kept only long enough to derive this.
    mod_time: i64,
    /// `readlink` result when the entry is a symbolic link and `-l` was not
    /// given; missing targets keep their spelling (upstream prints them too,
    /// it only marks them orphaned).
    link_target: Option<String>,
}

fn wildcard_match(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    fn go(p: &[char], t: &[char]) -> bool {
        match (p.first(), t.first()) {
            (None, None) => true,
            (Some(&'*'), _) => {
                go(&p[1..], t) || (!t.is_empty() && go(p, &t[1..]))
            }
            (Some(&'?'), Some(_)) => go(&p[1..], &t[1..]),
            (Some(&'['), Some(&tc)) => {
                // tree.c patmatch() is NOT fnmatch: it only stops the class
                // scan at a ']' after `pat++` past the '[', so `[]a]` opens a
                // class whose first character is that ']' and the while-loop
                // never runs — the class matches nothing, then the ']' is
                // consumed and "a]" must match literally. Probed tree 2.1.1:
                // `-I '[]a]'` and `-I '[]]'` exclude nothing. Keeping the
                // empty-class read here is what matches the oracle; adding the
                // POSIX/fnmatch leading-] member rule would diverge from it.
                if let Some(end) = p[1..].iter().position(|&c| c == ']') {
                    let cls = &p[1..1 + end];
                    let (neg, chars) = if cls.first() == Some(&'!') || cls.first() == Some(&'^') {
                        (true, &cls[1..])
                    } else {
                        (false, cls)
                    };
                    let mut matched = false;
                    let mut i = 0;
                    while i < chars.len() {
                        if i + 2 < chars.len() && chars[i + 1] == '-' {
                            if tc >= chars[i] && tc <= chars[i + 2] {
                                matched = true;
                            }
                            i += 3;
                        } else {
                            if tc == chars[i] {
                                matched = true;
                            }
                            i += 1;
                        }
                    }
                    if matched != neg {
                        go(&p[2 + end..], &t[1..])
                    } else {
                        false
                    }
                } else {
                    '[' == tc && go(&p[1..], &t[1..])
                }
            }
            (Some(&pc), Some(&tc)) if pc == tc => go(&p[1..], &t[1..]),
            _ => false,
        }
    }
    go(&p, &t)
}

/// GNU strerror spelling for a failed operand probe: the Win32 reason table
/// (fs_win::win32_reason, the #2050 shape) when the io::Error carries a raw
/// OS code, GNU's own fallback otherwise. Keeps `cannot access` honest on
/// EACCES / sharing violations instead of pinning ENOENT for every failure.
fn operand_reason(err: &std::io::Error) -> &'static str {
    match err.raw_os_error() {
        Some(code) if code > 0 => crate::fs_win::win32_reason(code as u32),
        _ => "No such file or directory",
    }
}

fn is_hidden_entry(name: &str, meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let _ = name;
        (meta.file_attributes() & 0x2) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        name.starts_with('.')
    }
}

fn file_color(name: &str, is_dir: bool, is_hidden: bool) -> &'static str {
    if is_dir {
        return "\x1b[1;34m";
    }
    if is_hidden {
        return "\x1b[37m";
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "cab" | "arc" => {
            "\x1b[1;31m"
        }
        "sh" | "bat" | "cmd" | "py" | "pl" | "lua" | "js" | "php" | "rb" | "ps1" => "\x1b[1;32m",
        "c" | "cpp" | "cc" | "cxx" | "h" | "hpp" | "rs" | "ts" | "java" | "go" => "\x1b[36m",
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "mp4" | "avi" | "mkv" | "mp3" => {
            "\x1b[1;35m"
        }
        "exe" | "com" => "\x1b[1;32m",
        _ => "\x1b[0m",
    }
}

/// tree.c psize() + fillinfo(): psize() writes a leading space then the
/// number field (`%4d` below one KiB, `%3.0f%c` / `%3.1f%c` above it against
/// the IEC "BKMGTPEZY" ladder, or `%11lld` for raw -s), and fillinfo() turns
/// that leading space into the opening '['. These return the field BETWEEN the
/// brackets, so the padding is exactly what upstream leaves inside them.
fn format_size(size: u64, human: bool) -> String {
    if !human {
        return format!("{size:>11}");
    }
    const UNITS: &[u8] = b"BKMGTPEZY";
    if size < 1024 {
        return format!("{size:>4}");
    }
    let mut value = size;
    let mut idx = 1usize;
    while value >= 1024 * 1024 && idx + 1 < UNITS.len() {
        idx += 1;
        value /= 1024;
    }
    let scaled = value as f64 / 1024.0;
    if value / 1024 >= 10 {
        format!("{scaled:>3.0}{}", UNITS[idx] as char)
    } else {
        format!("{scaled:>3.1}{}", UNITS[idx] as char)
    }
}

fn collect_directory(path: &Path, cfg: &Config, depth: usize) -> Vec<FileInfo> {
    if let Some(max_d) = cfg.max_depth {
        if depth >= max_d {
            return Vec::new();
        }
    }
    let Ok(rd) = fs::read_dir(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." {
            continue;
        }
        // tree.c getinfo(): lstat() first, stat() only to classify a symlink's
        // target. The listing must not follow the link — the entry is the link
        // itself, and its target is printed as " -> target" (tree.c:795-812).
        let Ok(lst) = fs::symlink_metadata(item.path()) else {
            continue;
        };
        let is_link = lst.file_type().is_symlink();
        // A link's directory-ness comes from its target (tree.c getinfo() reads
        // isdir from the stat() of the target), so -d keeps a symlinked
        // directory and the link is counted as one. The descend guard in
        // print_tree stops at the link, though: tree.c only recurses real
        // directories unless -l is given, which this port does not implement.
        let (is_dir, link_target) = if is_link {
            let target_dir = fs::metadata(item.path()).map(|m| m.is_dir()).unwrap_or(false);
            let target = fs::read_link(item.path())
                .ok()
                .map(|t| t.to_string_lossy().into_owned());
            (target_dir, target)
        } else {
            (lst.is_dir(), None)
        };
        let is_hidden = is_hidden_entry(&name, &lst);
        if is_hidden && !cfg.show_all {
            continue;
        }
        if !cfg.exclude_pattern.is_empty() && wildcard_match(&cfg.exclude_pattern, &name) {
            continue;
        }
        if !cfg.include_pattern.is_empty() && !wildcard_match(&cfg.include_pattern, &name) {
            continue;
        }
        if !is_dir && cfg.dirs_only {
            continue;
        }
        let mod_time = lst
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        entries.push(FileInfo {
            name,
            full_path: item.path(),
            is_dir,
            is_link,
            is_hidden,
            size: lst.len(),
            mod_time,
            link_target,
        });
    }
    // tree.c 2.1.1 keeps a base sort (-t mtimesort, else alnumsort) and a
    // top-level meta-sort: --dirsfirst sets topsort = dirsfirst(), which
    // orders a directory before a file when the classes differ and falls
    // through to basesort() inside each class. The port composes the same
    // two-level comparator.
    let base = |a: &FileInfo, b: &FileInfo| -> std::cmp::Ordering {
        if cfg.sort_by_time {
            b.mod_time.cmp(&a.mod_time).then_with(|| a.name.cmp(&b.name))
        } else {
            a.name.cmp(&b.name)
        }
    };
    if cfg.dirs_first {
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| base(a, b)));
    } else {
        entries.sort_by(|a, b| base(a, b));
    }
    entries
}

fn print_tree(
    entries: &[FileInfo],
    cfg: &Config,
    prefix: &str,
    depth: usize,
    out: &mut dyn Write,
    total_dirs: &mut usize,
    total_files: &mut usize,
) -> std::io::Result<()> {
    for (i, entry) in entries.iter().enumerate() {
        let is_last = i + 1 == entries.len();
        let branch = if is_last { "└── " } else { "├── " };
        let display = if cfg.full_path {
            strip_verbatim(entry.full_path.clone())
                .to_string_lossy()
                .into_owned()
        } else {
            entry.name.clone()
        };
        // tree.c: the " -> target" suffix is appended to the printed name
        // (after the -f prefix), and the size column still describes the link.
        let display = match &entry.link_target {
            Some(target) => format!("{display} -> {target}"),
            None => display,
        };
        let size_part = if cfg.show_size {
            format!("[{}]  ", format_size(entry.size, cfg.human_sizes))
        } else {
            String::new()
        };
        if cfg.colorize {
            let color = file_color(&entry.name, entry.is_dir, entry.is_hidden);
            writeln!(out, "{color}{prefix}{branch}{size_part}{display}\x1b[0m")?;
        } else {
            writeln!(out, "{prefix}{branch}{size_part}{display}")?;
        }
        if entry.is_dir {
            *total_dirs += 1;
            // tree.c links are never walked (only real directories recurse;
            // -l, which would follow them, is not implemented here).
            if !entry.is_link && cfg.max_depth.map_or(true, |max_d| depth + 1 < max_d) {
                let sub = collect_directory(&entry.full_path, cfg, depth + 1);
                if !sub.is_empty() {
                    let sub_prefix = if is_last {
                        format!("{prefix}    ")
                    } else {
                        format!("{prefix}│   ")
                    };
                    print_tree(&sub, cfg, &sub_prefix, depth + 1, out, total_dirs, total_files)?;
                }
            }
        } else {
            *total_files += 1;
        }
    }
    Ok(())
}

/// `tree` entry point: stdout's terminal class comes from `ctx.host`,
/// just like every other canonical command. The default host describes
/// capture buffers; a process host supplies its real fd 1 fact.
pub fn tree_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    tree_with_meta(args, io, ctx, &ctx.host.stdio())
}

/// `tree_with_meta` is the seam the process-IO tier drives: `-C` keys off the
/// injected `isatty(1)` exactly like GNU tree's `outfile == stdout && isatty(1)`
/// condition, and the library never reaches for the process handle itself.
fn tree_with_meta(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> CmdResult {
    let p = match argopt::parse("tree", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) {
        write!(io.stdout, "{TREE_HELP}")?;
        return Ok(0);
    }
    if p.has(argopt::VERSION) {
        write!(io.stdout, "{}", gnuhelp::coreutils_version("tree", "WinuxCmd"))?;
        return Ok(0);
    }

    // Upstream tree 2.1.1: tree.c parses -L with strtoul and then does
    // `Level -= 1`; a level of 0 underflows the int and lands in the
    // `Level < 0` rejection ("Invalid level, must be greater than 0.", rc 1).
    // The lower bound is therefore 1, not 0.
    let max_depth = match p.value_of("L") {
        Some(v) => match v.parse::<isize>() {
            Ok(n) if n >= 1 => Some(n as usize),
            _ => {
                writeln!(
                    io.stderr,
                    "tree: {}",
                    tr!(
                        ctx,
                        "command.tree.error.invalid_level",
                        "Invalid level, must be greater than 0."
                    )
                )?;
                return Ok(1);
            }
        },
        None => None,
    };

    let output_file = p.value_of("o").map(|s| s.to_string());
    // tree.c: colour is on when -C is given, the stream is a terminal, and the
    // listing does not go to a file. The tty fact is INJECTED: the library must
    // not call isatty(1) itself (the StdioMeta contract), so a real process
    // path supplies it through tree_with_meta.
    let colorize = p.has("C") && stdio.is_tty(1) && output_file.is_none();

    let cfg = Config {
        show_all: p.has("all"),
        dirs_only: p.has("d"),
        max_depth,
        full_path: p.has("f"),
        exclude_pattern: p.value_of("I").unwrap_or("").to_string(),
        include_pattern: p.value_of("P").unwrap_or("").to_string(),
        colorize,
        show_size: p.has("s") || p.has("h"),
        human_sizes: p.has("h"),
        sort_by_time: p.has("t"),
        dirs_first: p.has("dirsfirst"),
    };

    let mut file_out: Option<fs::File> = if let Some(ref f) = output_file {
        let resolved = fsutil::resolve(ctx, f);
        match fs::File::create(&resolved) {
            Ok(fh) => Some(fh),
            Err(_) => {
                writeln!(
                    io.stderr,
                    "tree: {}",
                    tr!(
                        ctx,
                        "command.tree.error.open_output_file",
                        "cannot open output file: {file}",
                        file = f
                    )
                )?;
                return Ok(1);
            }
        }
    } else {
        None
    };

    // #1374: GNU tree never globs its own operands - the surrounding shell
    // does - so under the direct-invocation contract WINUX_SHELL_GLOB=native
    // the applet expands wildcard operands itself (crate::glob carries the
    // shared bash/FNM_PERIOD rules, unmatched patterns stay literal).
    let native_glob = winux_core::win32_env_get(ctx.env, "WINUX_SHELL_GLOB")
        .map(|v| v.to_string_lossy() == "native")
        .unwrap_or(false);
    let mut targets: Vec<String> = Vec::new();
    for pos in &p.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if native_glob && crate::glob::contains_wildcard(&arg) {
            if let Some(matches) = crate::glob::glob_expand_in(ctx, &arg) {
                targets.extend(matches);
                continue;
            }
        }
        targets.push(arg);
    }
    if targets.is_empty() {
        targets.push(".".to_string());
    }

    let multi = targets.len() > 1;
    for spelling in &targets {
        let resolved = if spelling == "." {
            strip_verbatim(ctx.cwd.clone())
        } else {
            strip_verbatim(abs_path(ctx, &fsutil::resolve(ctx, spelling)))
        };
        let display_root = resolved.to_string_lossy().into_owned();

        let out: &mut dyn Write = match file_out.as_mut() {
            Some(f) => f,
            None => io.stdout,
        };

        if multi {
            writeln!(out, "{display_root}\n")?;
        }

        let root_meta = fs::metadata(&resolved);
        let Ok(meta) = root_meta else {
            // GNU tree says "No such file or directory", but a probe can also
            // fail for EACCES or a sharing violation (#2050, fixed for ls in
            // the same wave). Report the real reason when the platform gives
            // one; the wording otherwise keeps ENOENT.
            let reason = root_meta
                .as_ref()
                .err()
                .map(operand_reason)
                .unwrap_or("No such file or directory");
            writeln!(
                out,
                "tree: {}",
                tr!(
                    ctx,
                    "command.tree.error.cannot_access",
                    "cannot access '{path}': {reason}",
                    path = spelling,
                    reason = reason
                )
            )?;
            return Ok(1);
        };

        if !meta.is_dir() {
            writeln!(out, "{display_root}")?;
            continue;
        }

        let entries = collect_directory(&resolved, &cfg, 0);
        writeln!(out, "{display_root}")?;
        let mut total_dirs = 0usize;
        let mut total_files = 0usize;
        print_tree(
            &entries,
            &cfg,
            "",
            0,
            out,
            &mut total_dirs,
            &mut total_files,
        )?;
        writeln!(out, "{total_dirs} directories, {total_files} files")?;
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn tree_lists_dirs_and_files() {
        let sb = ScratchCtx::new("tree");
        let sub = sb.path("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sb.path("a.txt"), "hi").unwrap();
        fs::write(sub.join("b.txt"), "world").unwrap();

        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-L", "2"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        let out = h.out();
        assert!(out.contains("a.txt"));
        assert!(out.contains("sub"));
        assert!(out.contains("b.txt"));
        assert!(out.contains("1 directories, 2 files"));
    }

    #[test]
    fn tree_depth_1_hides_deeper_entries() {
        // tr06/tr07 in the gate table pin this against the upstream oracle, but
        // the CI planner re-derives the row's meaning from the ledger, and a
        // silent -L drop (the #2032 short-only value-key shape: argopt stored
        // the value under the empty long name, so value_of("L") was always
        // None) printed the WHOLE tree while still exit 0. An assertion that
        // b.txt appears under -L 2, like the sibling test above, cannot see
        // that: unbounded output contains it too. Pin the negative direction
        // here so the drop fails a unit test, not just a gate row.
        let sb = ScratchCtx::new("tree-depth1");
        let deep = sb.path("level1").join("level2");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("file.txt"), "deep").unwrap();

        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-L", "1"]), &mut io, &ctx).unwrap();

        assert_eq!(rc, 0);
        let out = h.out();
        assert!(out.contains("level1"), "{out}");
        assert!(!out.contains("level2"), "-L 1 must not descend: {out}");
        assert!(!out.contains("file.txt"), "-L 1 must not descend: {out}");
    }

    #[test]
    fn tree_rejects_non_numeric_level() {
        // Upstream tree 2.1.1: "Invalid level, must be greater than 0." rc 1
        // for both a non-numeric and a zero level (tree.c Level = strtoul-1;
        // Level < 0). Both halves are pinned here and by gate row tr08, which
        // is now an `exit` row.
        let sb = ScratchCtx::new("tree-bad-level");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-L", "abc"]), &mut io, &ctx).unwrap();

        assert_eq!(rc, 1);
        assert_eq!(
            h.err().trim_end(),
            "tree: Invalid level, must be greater than 0."
        );

        // -L 0 is the same upstream rejection, not an empty depth: tree.c
        // underflows strtoul("0") - 1 to a negative Level.
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-L", "0"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 1, "-L 0 must be rejected like upstream");
        assert_eq!(
            h.err().trim_end(),
            "tree: Invalid level, must be greater than 0."
        );
        assert_eq!(h.out(), "", "-L 0 prints no listing");
    }

    #[test]
    fn tree_prints_symlink_target_suffix() {
        // tree.c:795 prints " -> real-path" after the link's name; the entry is
        // the link (lstat), not its target.
        let sb = ScratchCtx::new("tree-symlink");
        fs::write(sb.path("target.txt"), "hi").unwrap();
        let link = sb.path("link.txt");
        if !make_symlink(Path::new("target.txt"), &link) {
            eprintln!("skipping tree_prints_symlink_target_suffix: no symlink privilege");
            return;
        }

        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&[]), &mut io, &ctx).unwrap();

        assert_eq!(rc, 0);
        let out = h.out();
        assert!(out.contains("link.txt -> target.txt"), "{out}");
        // The link is not descended as a directory, so the file count is 2.
        assert!(out.contains("0 directories, 2 files"), "{out}");
    }

    #[test]
    fn tree_human_sizes_match_upstream_field_shape() {
        // tree.c psize(): -h prints " %4d" below one KiB and " %3.1f%c" above,
        // ONE decimal below ten units; -h implies -s. The bracket in the
        // listing is fillinfo()'s rewrite of psize's leading space, so the
        // padding sits inside the brackets, and unix.c separates the info
        // field from the name with two spaces.
        let sb = ScratchCtx::new("tree-human");
        fs::write(sb.path("three"), "abc").unwrap();
        fs::write(sb.path("big"), vec![0u8; 4096]).unwrap();

        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-h"]), &mut io, &ctx).unwrap();

        assert_eq!(rc, 0);
        let out = h.out();
        assert!(out.contains("[   3]  three"), "{out}");
        assert!(out.contains("[4.0K]  big"), "{out}");
        assert!(!out.contains("[3B]"), "-h is not the 13B shape: {out}");
    }

    #[test]
    fn tree_raw_sizes_are_byte_counts_not_humanized() {
        // -s without -h is the raw byte count in tree.c's %11lld field, not
        // the predecessor's "[13B]" shape (#1952 item 4).
        let sb = ScratchCtx::new("tree-raw-size");
        fs::write(sb.path("three"), "abc").unwrap();
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        tree_cmd(&os(&["-s"]), &mut io, &ctx).unwrap();
        let out = h.out();
        assert!(out.contains("[          3]  three"), "{out}");
        assert!(!out.contains("3B"), "-s must not humanize: {out}");
    }

    #[test]
    fn tree_without_s_prints_no_size_column() {
        let sb = ScratchCtx::new("tree-no-size");
        fs::write(sb.path("three"), "abc").unwrap();
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        tree_cmd(&os(&[]), &mut io, &ctx).unwrap();
        assert!(!h.out().contains("[   3]"), "{}", h.out());
    }

    #[test]
    fn tree_colorize_uses_the_injected_tty() {
        // -C must colour only when fd 1 is a terminal (tree.c), and the fact
        // must be the INJECTED StdioMeta, never a process probe inside the
        // library. A pipe meta is the no-colour face; a tty meta colours.
        let sb = ScratchCtx::new("tree-color");
        fs::write(sb.path("a.txt"), "hi").unwrap();
        fs::create_dir_all(sb.path("sub")).unwrap();

        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        tree_with_meta(&os(&["-C"]), &mut io, &ctx, &StdioMeta::pipe()).unwrap();
        assert!(
            !h.out().contains('\x1b'),
            "-C on a pipe must not colour: {:?}",
            h.out()
        );

        let mut h = MemIo::new("");
        let mut io = h.split();
        tree_with_meta(
            &os(&["-C"]),
            &mut io,
            &ctx,
            &StdioMeta::with_tty([false, true, false]),
        )
        .unwrap();
        let out = h.out();
        assert!(out.contains('\x1b'), "-C on a tty must colour: {out:?}");
        assert!(out.contains("\x1b[1;34m"), "directory colour: {out:?}");

        // -o writes to a file, which is never a terminal: no colour even when
        // fd 1 is one (tree.c requires outfile == stdout).
        let mut h = MemIo::new("");
        let mut io = h.split();
        tree_with_meta(
            &os(&["-C", "-o", "out.txt"]),
            &mut io,
            &ctx,
            &StdioMeta::with_tty([false, true, false]),
        )
        .unwrap();
        assert!(!h.out().contains('\x1b'), "-o must not colour: {:?}", h.out());
    }

    #[test]
    fn tree_wildcard_class_matches_upstream_patmatch() {
        // tree.c patmatch() is NOT fnmatch: after `pat++` past the '[', its
        // class scan stops only at a LATER ']', so "[]" reads as an empty
        // class and "[]a]" / "[]]" match nothing (the trailing "a]" then has
        // to match literally). Probed tree 2.1.1 agrees: `-I '[]a]'` and
        // `-I '[]]'` exclude nothing from a plain name set. Pinning the
        // fnmatch leading-] rule here would diverge from the oracle.
        assert!(!wildcard_match("[]a]", "]"));
        assert!(!wildcard_match("[]a]", "a"));
        assert!(!wildcard_match("[]]", "]"));
        assert!(wildcard_match("[a]", "a"));
        assert!(wildcard_match("[!a]", "]"));
        assert!(!wildcard_match("[!a]", "a"));
        assert!(wildcard_match("[a-c]", "b"));
        assert!(!wildcard_match("[a-c]", "d"));
        assert!(wildcard_match("a*", "abc"));
        assert!(wildcard_match("a?", "ab"));
        assert!(!wildcard_match("a?", "a"));
    }

    #[test]
    fn tree_depth_zero_gate_row_is_an_exit_parity() {
        // The tr08 row's reason for being a note (the port accepted -L 0) is
        // gone: both sides now reject it with rc 1.
        let sb = ScratchCtx::new("tree-depth0");
        fs::create_dir_all(sb.path("sub")).unwrap();
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-L", "0", "."]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 1);
    }

    #[test]
    fn tree_dirs_only_counts_symlinked_directories() {
        // -d keeps a symlink to a directory (tree.c reads isdir from stat()).
        let sb = ScratchCtx::new("tree-dirs-only");
        fs::create_dir_all(sb.path("realdir")).unwrap();
        fs::write(sb.path("file.txt"), "x").unwrap();
        if !make_symlink(Path::new("realdir"), &sb.path("dirlink")) {
            eprintln!("skipping tree_dirs_only_counts_symlinked_directories");
            return;
        }
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        tree_cmd(&os(&["-d"]), &mut io, &ctx).unwrap();
        let out = h.out();
        assert!(out.contains("dirlink"), "{out}");
        assert!(out.contains("realdir"), "{out}");
        assert!(!out.contains("file.txt"), "-d hides files: {out}");
    }

    #[test]
    fn tree_missing_operand_reports_the_real_reason() {
        let sb = ScratchCtx::new("tree-missing");
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["nosuch-tree-operand"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 1);
        let out = h.out();
        assert!(out.contains("cannot access 'nosuch-tree-operand'"), "{out}");
        assert!(out.contains("No such file or directory"), "{out}");
    }

    #[test]
    fn tree_human_readable_is_not_the_help_flag() {
        // Before -h existed, argopt mapped a bare -h to --help: same rc 0 but
        // the usage screen instead of a listing. -h must now list.
        let sb = ScratchCtx::new("tree-h-not-help");
        fs::write(sb.path("a.txt"), "hi").unwrap();
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-h"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(!h.out().contains("Usage: tree"), "{}", h.out());
        assert!(h.out().contains("a.txt"), "{}", h.out());
    }

    #[test]
    fn tree_h_is_short_only_like_upstream() {
        // tree 2.1.1 registers -h and NO long spelling of it: `--help` is the
        // only long option starting "h", so `--human-readable` must be
        // rejected exactly as upstream rejects it (rc 1, "Invalid argument").
        let sb = ScratchCtx::new("tree-h-short-only");
        fs::write(sb.path("a.txt"), vec![0u8; 2048]).unwrap();
        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["--human-readable"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 1, "{}", h.out());
        assert!(!h.out().contains("a.txt"), "must not list: {}", h.out());

        // --help still resolves (help is the real long option).
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["--help"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        assert!(h.out().contains("Usage: tree"), "{}", h.out());
    }

    #[test]
    fn tree_dirsfirst_lists_directories_before_files() {
        // tree.c 2.1.1 --dirsfirst (topsort = dirsfirst): entries of the two
        // classes never interleave — every directory sorts ahead of every
        // file, and each class keeps the base (alpha here) order inside it.
        // With the two directories named so plain alpha would interleave them
        // between the files, the order must still be dirs, then files.
        let sb = ScratchCtx::new("tree-dirsfirst");
        fs::create_dir(sb.path("zz_dir")).unwrap();
        fs::create_dir(sb.path("aa_dir")).unwrap();
        fs::write(sb.path("mid.txt"), "x").unwrap();
        fs::write(sb.path("beta.txt"), "y").unwrap();

        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["--dirsfirst"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0, "{}", h.err());

        let out = h.out();
        let listing: Vec<&str> = out
            .lines()
            .filter_map(|l| l.split_once("── ").map(|(_, name)| name))
            .collect();
        assert_eq!(
            listing,
            ["aa_dir", "zz_dir", "beta.txt", "mid.txt"],
            "dirs must precede files, alpha order inside each class: {listing:?}"
        );
        assert!(out.contains("2 directories, 2 files"), "{out}");
    }

    #[test]
    fn tree_dirsfirst_keeps_the_time_sort_inside_each_class() {
        // -t + --dirsfirst composes like tree.c: mtimesort is still the base
        // sort, so files stay newest-first within the file class while the
        // directory class sits ahead of them. The mtimes are pinned opposite
        // to the alpha order (aaa.txt older than zzz.txt) so the file class
        // order proves -t survived the meta-sort composition.
        let sb = ScratchCtx::new("tree-dirsfirst-time");
        fs::create_dir(sb.path("dir")).unwrap();
        fs::write(sb.path("aaa.txt"), "x").unwrap();
        fs::write(sb.path("zzz.txt"), "y").unwrap();

        let now = std::time::SystemTime::now();
        let hour_ago = now - std::time::Duration::from_secs(3600);
        fs::OpenOptions::new()
            .write(true)
            .open(sb.path("aaa.txt"))
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(sb.path("zzz.txt"))
            .unwrap()
            .set_modified(now)
            .unwrap();

        let ctx = sb.ctx();
        let mut h = MemIo::new("");
        let mut io = h.split();
        let rc = tree_cmd(&os(&["-t", "--dirsfirst"]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0, "{}", h.err());

        let out = h.out();
        let listing: Vec<&str> = out
            .lines()
            .filter_map(|l| l.split_once("── ").map(|(_, name)| name))
            .collect();
        assert_eq!(
            listing,
            ["dir", "zzz.txt", "aaa.txt"],
            "newest file first inside the file class: {listing:?}"
        );
    }

    /// Create a file symlink; returns false when the host refuses (Windows
    /// without Developer Mode), so the test can skip instead of failing on an
    /// environment privilege.
    fn make_symlink(target: &Path, link: &Path) -> bool {
        // The capability probe must verify the fixture, not the return code:
        // on a Windows runner without SeCreateSymbolicLinkPrivilege the call
        // can report success while leaving nothing behind, and the caller then
        // asserts against a directory that never had the link in it.
        let created = {
            #[cfg(windows)]
            {
                std::os::windows::fs::symlink_dir(target, link).is_ok()
                    || std::os::windows::fs::symlink_file(target, link).is_ok()
            }
            #[cfg(not(windows))]
            {
                std::os::unix::fs::symlink(target, link).is_ok()
            }
        };
        created
            && fs::symlink_metadata(link)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
    }
}
