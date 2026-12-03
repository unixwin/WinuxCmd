//! Directory comparison for `diff` (GNU diffutils 3.10 `dir.c`) and the
//! `-x`/`-X` exclusion test (gnulib `exclude.c` with `EXCLUDE_WILDCARDS`:
//! full `fnmatch` patterns, `[...]` classes included, case-folded under
//! `--ignore-file-name-case`).

use std::cmp::Ordering;

use winux_core::tr;

use super::{file_name_concat, Cmp, Desc, Fatal, Session, PROG};
use crate::find::fnm::fnmatch;
use crate::{fs_win, fsutil};

/// gnulib `excluded_file_name` for one directory entry name.
fn excluded(s: &Session<'_, '_, '_>, name: &str) -> bool {
    s.opts
        .excluded
        .iter()
        .any(|(p, casefold)| fnmatch(p, name.as_bytes(), *casefold))
}

/// GNU `dir_read`: the entry names of DIR except `.`, `..` and excluded
/// names (unsorted). A nonexistent side reads as empty.
fn dir_read(s: &Session<'_, '_, '_>, dir: &str, nonexistent: bool) -> Result<Vec<String>, String> {
    if nonexistent {
        return Ok(Vec::new());
    }
    let rd = std::fs::read_dir(fs_win::api_path(s.ctx, dir))
        .map_err(|e| fsutil::reason(&e).to_string())?;
    let mut names = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|e| fsutil::reason(&e).to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." || excluded(s, &name) {
            continue;
        }
        names.push(name);
    }
    Ok(names)
}

fn casecmp(a: &str, b: &str) -> Ordering {
    let fold = |s: &str| {
        s.bytes()
            .map(|c| c.to_ascii_lowercase())
            .collect::<Vec<u8>>()
    };
    fold(a).cmp(&fold(b))
}

/// GNU `compare_names` (C-locale collation: byte order, or ASCII
/// case-insensitive order under `--ignore-file-name-case`).
fn compare_names(ignore_case: bool, a: &str, b: &str) -> Ordering {
    if ignore_case {
        return casecmp(a, b);
    }
    a.as_bytes().cmp(b.as_bytes())
}

/// GNU `compare_names_for_qsort`: ties broken by `file_name_cmp`.
fn compare_for_sort(ignore_case: bool, a: &str, b: &str) -> Ordering {
    if ignore_case {
        let d = casecmp(a, b);
        if d != Ordering::Equal {
            return d;
        }
    }
    a.as_bytes().cmp(b.as_bytes())
}

/// GNU `dir_loop`: is side I of CMP one of its own ancestors?
fn dir_loop(cmp: &Cmp<'_>, i: usize) -> bool {
    let id = match cmp.file[i].stat.id {
        Some(id) => id,
        None => return false,
    };
    let mut p = cmp.parent;
    while let Some(parent) = p {
        if parent.file[i].stat.id == Some(id) {
            return true;
        }
        p = parent.parent;
    }
    false
}

/// GNU `diff_dirs`: compare the entries of two directories in sorted
/// order, recursing through `compare_files`.
pub(super) fn diff_dirs(s: &mut Session<'_, '_, '_>, cmp: &Cmp<'_>) -> Result<u32, Fatal> {
    let nonexistent = [
        cmp.file[0].desc == Desc::Nonexistent,
        cmp.file[1].desc == Desc::Nonexistent,
    ];
    if (nonexistent[0] || dir_loop(cmp, 0)) && (nonexistent[1] || dir_loop(cmp, 1)) {
        let name = &cmp.file[usize::from(nonexistent[0])].name;
        let ctx = s.ctx;
        let msg = tr!(
            ctx,
            "command.diff.error.directory_loop",
            "{name}: recursive directory loop",
            name = name
        );
        let _ = writeln!(s.io.stderr, "{PROG}: {msg}");
        return Ok(2);
    }

    let mut val = 0u32;
    let mut names: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    for f in 0..2 {
        match dir_read(s, &cmp.file[f].name, nonexistent[f]) {
            Ok(n) => names[f] = n,
            Err(reason) => {
                let _ = writeln!(s.io.stderr, "{PROG}: {}: {reason}", cmp.file[f].name);
                val = 2;
            }
        }
    }
    if val != 0 {
        return Ok(val);
    }

    let ignore_case = s.opts.ignore_file_name_case;
    for list in names.iter_mut() {
        list.sort_by(|a, b| compare_for_sort(ignore_case, a, b));
    }

    let mut pos = [0usize, 0usize];
    // -S: at the top level, skip names before the starting file.
    if cmp.parent.is_none() {
        if let Some(start) = s.opts.starting_file.clone() {
            for f in 0..2 {
                while pos[f] < names[f].len()
                    && compare_names(ignore_case, &names[f][pos[f]], &start) == Ordering::Less
                {
                    pos[f] += 1;
                }
            }
        }
    }

    while pos[0] < names[0].len() || pos[1] < names[1].len() {
        let nameorder = if pos[0] >= names[0].len() {
            Ordering::Greater
        } else if pos[1] >= names[1].len() {
            Ordering::Less
        } else {
            compare_names(ignore_case, &names[0][pos[0]], &names[1][pos[1]])
        };

        // Prefer an exact (case-sensitive) match when names only match
        // case-insensitively.
        if nameorder == Ordering::Equal && ignore_case {
            let raw_order = names[0][pos[0]].as_bytes().cmp(names[1][pos[1]].as_bytes());
            if raw_order != Ordering::Equal {
                let greater_side = usize::from(raw_order == Ordering::Less);
                let lesser_side = 1 - greater_side;
                let greater_name = names[greater_side][pos[greater_side]].clone();
                let start = pos[lesser_side];
                let mut k = start + 1;
                while k < names[lesser_side].len()
                    && compare_names(true, &names[lesser_side][k], &greater_name) == Ordering::Equal
                {
                    let c = names[lesser_side][k]
                        .as_bytes()
                        .cmp(greater_name.as_bytes());
                    if c != Ordering::Less {
                        if c == Ordering::Equal {
                            names[lesser_side][start..=k].rotate_right(1);
                        }
                        break;
                    }
                    k += 1;
                }
            }
        }

        let name0 = if nameorder == Ordering::Greater {
            None
        } else {
            pos[0] += 1;
            Some(names[0][pos[0] - 1].clone())
        };
        let name1 = if nameorder == Ordering::Less {
            None
        } else {
            pos[1] += 1;
            Some(names[1][pos[1] - 1].clone())
        };
        let v = s.compare_files(Some(cmp), name0.as_deref(), name1.as_deref())?;
        val = val.max(v);
    }
    Ok(val)
}

/// GNU `find_dir_file_pathname`: DIR/FILE, matching FILE's case-folded
/// spelling in DIR under `--ignore-file-name-case`.
pub(super) fn find_dir_file_pathname(s: &mut Session<'_, '_, '_>, dir: &str, file: &str) -> String {
    let mut matched: Option<String> = None;
    if s.opts.ignore_file_name_case {
        if let Ok(names) = dir_read(s, dir, false) {
            for n in names {
                if compare_names(true, &n, file) == Ordering::Equal {
                    if n == file {
                        matched = Some(n);
                        break;
                    }
                    if matched.is_none() {
                        matched = Some(n);
                    }
                }
            }
        }
    }
    file_name_concat(dir, matched.as_deref().unwrap_or(file))
}
