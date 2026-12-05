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
use winux_core::{abs_path, strip_verbatim, tr, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('a'), long: "all", takes_value: false },
    OptSpec { short: Some('d'), long: "", takes_value: false },
    OptSpec { short: Some('L'), long: "", takes_value: true },
    OptSpec { short: Some('f'), long: "", takes_value: false },
    OptSpec { short: Some('I'), long: "", takes_value: true },
    OptSpec { short: Some('P'), long: "", takes_value: true },
    OptSpec { short: Some('C'), long: "", takes_value: false },
    OptSpec { short: Some('s'), long: "", takes_value: false },
    OptSpec { short: Some('t'), long: "", takes_value: false },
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
  -t              sort files by last modification time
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
    sort_by_time: bool,
}

struct FileInfo {
    name: String,
    full_path: PathBuf,
    is_dir: bool,
    is_hidden: bool,
    size: u64,
    mod_time: SystemTime,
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

fn format_size(size: u64) -> String {
    if size < 1024 {
        format!("{size}B")
    } else if size < 1024 * 1024 {
        format!("{}K", size / 1024)
    } else if size < 1024 * 1024 * 1024 {
        format!("{}M", size / (1024 * 1024))
    } else {
        format!("{}G", size / (1024 * 1024 * 1024))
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
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let is_hidden = is_hidden_entry(&name, &meta);
        if is_hidden && !cfg.show_all {
            continue;
        }
        if !cfg.exclude_pattern.is_empty() && wildcard_match(&cfg.exclude_pattern, &name) {
            continue;
        }
        if !cfg.include_pattern.is_empty() && !wildcard_match(&cfg.include_pattern, &name) {
            continue;
        }
        let is_dir = meta.is_dir();
        if !is_dir && cfg.dirs_only {
            continue;
        }
        let mod_time = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        entries.push(FileInfo {
            name,
            full_path: item.path(),
            is_dir,
            is_hidden,
            size: meta.len(),
            mod_time,
        });
    }
    if cfg.sort_by_time {
        entries.sort_by(|a, b| b.mod_time.cmp(&a.mod_time).then_with(|| a.name.cmp(&b.name)));
    } else {
        entries.sort_by(|a, b| a.name.cmp(&b.name));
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
        let size_part = if cfg.show_size {
            format!("[{}] ", format_size(entry.size))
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
            if cfg.max_depth.map_or(true, |max_d| depth + 1 < max_d) {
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

pub fn tree_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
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

    let max_depth = match p.value_of("L") {
        Some(v) => match v.parse::<isize>() {
            Ok(n) if n >= 0 => Some(n as usize),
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
    let colorize = p.has("C") && winux_core::StdioMeta::pipe().is_tty(1) && output_file.is_none();

    let cfg = Config {
        show_all: p.has("all"),
        dirs_only: p.has("d"),
        max_depth,
        full_path: p.has("f"),
        exclude_pattern: p.value_of("I").unwrap_or("").to_string(),
        include_pattern: p.value_of("P").unwrap_or("").to_string(),
        colorize,
        show_size: p.has("s"),
        sort_by_time: p.has("t"),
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

        let Ok(meta) = fs::metadata(&resolved) else {
            writeln!(
                out,
                "tree: {}",
                tr!(
                    ctx,
                    "command.tree.error.cannot_access",
                    "cannot access '{path}': No such file or directory",
                    path = spelling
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
        // Level < 0). The port matches the non-numeric half today; -L 0 is
        // gate row tr08 (note) because the port still accepts it.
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
    }
}
