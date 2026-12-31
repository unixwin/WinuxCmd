//! Direct-invocation glob contract (1.x utils/wildcard.cppm glob_expand):
//! a wildcard operand expands over the named directory; '.'/'..' never
//! match; an unmatched pattern yields None so the caller keeps it literal
//! (the GNU glob default: unmatched patterns stay literal so diagnostics
//! stay useful). A literal existing path with no '[' is NOT globbed (the
//! 1.x literal-first rule). Shared by the applets that glob positional
//! operands (touch, stat, ls).
//!
//! Matching follows the bash/glibc pathname-expansion rules (FNM_PERIOD):
//! a leading '.' in a name is matched only by a literal '.' as the first
//! pattern character of that segment — '*', '?' and bracket expressions
//! (even ones containing '.') never match it. Patterns may carry
//! wildcards in intermediate segments (`d[12]\*.txt`), which recurse
//! per directory level.

use std::path::PathBuf;

use crate::fs_win;
use winux_core::Ctx;

pub fn contains_wildcard(s: &str) -> bool {
    s.contains('*') || s.contains('?') || s.contains('[')
}

/// POSIX fnmatch subset for ONE path segment ('*', '?', '[class]' with
/// '!' negation and ranges; a ']' right after '[' or '[!' is a literal
/// class member). `leading` tracks whether the next name char is the
/// segment's first, where FNM_PERIOD applies.
fn wildcard_match(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    fn m(p: &[char], n: &[char], leading: bool) -> bool {
        if p.is_empty() {
            return n.is_empty();
        }
        match p[0] {
            '*' => {
                if leading && !n.is_empty() && n[0] == '.' {
                    // '*' cannot consume the leading dot; matching empty
                    // still hands `leading` to the next pattern token.
                    return m(&p[1..], n, true);
                }
                let mut i = 0usize;
                loop {
                    if m(&p[1..], &n[i..], false) {
                        return true;
                    }
                    if i >= n.len() {
                        return false;
                    }
                    i += 1;
                }
            }
            '?' => {
                !n.is_empty() && !(leading && n[0] == '.') && m(&p[1..], &n[1..], false)
            }
            '[' => {
                if n.is_empty() || (leading && n[0] == '.') {
                    return false;
                }
                let c = n[0];
                let mut i = 1usize;
                let negated = if p.get(i) == Some(&'!') {
                    i += 1;
                    true
                } else {
                    false
                };
                // a ']' immediately after '[' or '[!' is a literal member
                if p.get(i) == Some(&']') {
                    i += 1;
                }
                let close = match p[i..].iter().position(|&x| x == ']') {
                    Some(j) => i + j,
                    // unterminated '[' is a literal, never a class
                    None => return false,
                };
                let body = &p[1 + negated as usize..close];
                let mut hit = false;
                let mut k = 0usize;
                while k < body.len() {
                    if k + 2 < body.len() && body[k + 1] == '-' && body[k + 2] != ']' {
                        if c >= body[k] && c <= body[k + 2] {
                            hit = true;
                        }
                        k += 3;
                    } else {
                        if c == body[k] {
                            hit = true;
                        }
                        k += 1;
                    }
                }
                if negated {
                    hit = !hit;
                }
                hit && m(&p[close + 1..], &n[1..], false)
            }
            c => !n.is_empty() && n[0] == c && m(&p[1..], &n[1..], false),
        }
    }
    m(&p, &n, true)
}

// Use the same Linux namespace for directory enumeration and the final open.
fn glob_path(ctx: &Ctx, name: &str) -> PathBuf {
    if cfg!(target_os = "linux") {
        crate::fsutil::resolve(ctx, name)
    } else {
        PathBuf::from(fs_win::api_path(ctx, name))
    }
}

fn is_separator(c: char) -> bool {
    c == '/' || (c == '\\' && !cfg!(target_os = "linux"))
}

/// Split a pattern into its root prefix (drive `C:`, a leading
/// separator, or a UNC `\\server\share`) and the remaining segments.
fn split_glob_root(pattern: &str) -> (&str, &str) {
    if cfg!(target_os = "linux") {
        return match pattern.strip_prefix('/') {
            Some(rest) => ("/", rest),
            None => ("", pattern),
        };
    }
    let b = pattern.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        if b.len() >= 3 && (b[2] == b'/' || b[2] == b'\\') {
            return (&pattern[..3], &pattern[3..]);
        }
        return (&pattern[..2], &pattern[2..]);
    }
    if pattern.starts_with("\\\\") || pattern.starts_with("//") {
        // UNC: \\server\share is the root — consume two more segments.
        let rest = &pattern[2..];
        if let Some(i) = rest.find(['/', '\\']) {
            let after_server = &rest[i + 1..];
            if let Some(j) = after_server.find(['/', '\\']) {
                return (&pattern[..2 + i + 1 + j + 1], &after_server[j + 1..]);
            }
        }
        return (pattern, "");
    }
    if b.first().is_some_and(|c| *c == b'/' || *c == b'\\') {
        return (&pattern[..1], &pattern[1..]);
    }
    ("", pattern)
}

fn join_display(disp: &str, name: &str) -> String {
    if disp.is_empty() {
        name.to_string()
    } else if disp.ends_with(is_separator) {
        // A root prefix already carries its separator ("C:\", "//server/share/");
        // appending another '/' spelled matched names "C:\/Users/..." (shred
        // had to collapse that boundary locally). Join directly like 1.x's
        // `std::filesystem::path::operator/`.
        format!("{disp}{name}")
    } else {
        format!("{disp}/{name}")
    }
}

/// Expand one segment level: `disp` is the display/fs spelling of the
/// directory to enumerate ("" = the context cwd), `segs` the remaining
/// pattern segments. Literal segments join directly — the filesystem
/// boundary resolves existence and case — while wildcard segments read
/// the directory and fnmatch each entry name.
fn expand_segment(ctx: &Ctx, disp: &str, segs: &[&str], out: &mut Vec<String>) {
    let seg = segs[0];
    let last = segs.len() == 1;
    if !contains_wildcard(seg) {
        let child = join_display(disp, seg);
        if last {
            if glob_path(ctx, &child).exists() {
                out.push(child);
            }
        } else {
            expand_segment(ctx, &child, &segs[1..], out);
        }
        return;
    }
    let fsdir = if disp.is_empty() {
        ctx.cwd.clone()
    } else {
        glob_path(ctx, disp)
    };
    let Ok(entries) = std::fs::read_dir(&fsdir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." || !wildcard_match(seg, &name) {
            continue;
        }
        let child = join_display(disp, &name);
        if last {
            out.push(child);
        } else {
            expand_segment(ctx, &child, &segs[1..], out);
        }
    }
}

/// Direct-invocation glob contract (1.x utils glob_expand): a wildcard
/// operand expands over the named directory; '.'/'..' never match; an
/// unmatched pattern yields None so the caller keeps it literal (the GNU
/// glob default: unmatched patterns stay literal so diagnostics stay
/// useful). A literal existing path with no '[' is NOT globbed (the
/// 1.x literal-first rule).
///
/// On Windows the operand is folded to the native dialect BEFORE the root split
/// (1.x wildcard.cppm glob_expand's `normalize_api_operand_w`, #1230):
/// [`split_glob_root`] only understands native roots ("C:\", "\\server",
/// a leading separator), so a POSIX-spelled absolute pattern like
/// "/c/Users/*" fell through to the UNC arm, became "//c/Users/*", and the
/// read_dir of that spelling failed — the pattern came back unmatched and
/// the caller reverted to the literal operand (the shred-lane hole,
/// unixwin/WinuxCmd#1973). Folding here fixes every caller at once instead
/// of each command re-spelling its operands. The fold is identity for
/// relative and already-native patterns, so their expansion and display
/// spelling are unchanged.
///
/// When `ctx.host.expand_wildcards()` is `false` (for example, when invoked
/// in-process by a POSIX shell that already performed pathname expansion),
/// this returns `None` unconditionally so quoted or unmatched wildcards are
/// never expanded a second time.
pub fn glob_expand_in(ctx: &Ctx, pattern: &str) -> Option<Vec<String>> {
    if !ctx.host.expand_wildcards() || !contains_wildcard(pattern) {
        return None;
    }
    #[cfg(not(target_os = "linux"))]
    let pattern: &str = &winux_core::path::normalize_operand(ctx.env, &ctx.cwd, pattern);
    let has_class = pattern.contains('[');
    if !has_class && glob_path(ctx, pattern).exists() {
        return None; // literal path wins
    }
    let (root, rest) = split_glob_root(pattern);
    let segs: Vec<&str> = rest.split(is_separator).filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    expand_segment(ctx, root, &segs, &mut out);
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use winux_core::test_support::ScratchCtx;

    fn names(v: &[String]) -> Vec<String> {
        let mut out: Vec<String> = v
            .iter()
            .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string())
            .collect();
        out.sort();
        out
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_patterns_keep_literal_components() {
        let sc = ScratchCtx::new("glob-linux");
        let ctx = sc.ctx();
        for dir in ["in:put", "c:dir", r"part\two", "part\\"] {
            std::fs::create_dir(sc.path(dir)).unwrap();
            let file = format!("{dir}/a.txt");
            std::fs::write(sc.path(&file), "a").unwrap();
            let pattern = format!("{dir}/*.txt");
            assert_eq!(glob_expand_in(&ctx, &pattern), Some(vec![file.clone()]));
            let absolute = sc.path(&pattern);
            assert_eq!(
                glob_expand_in(&ctx, absolute.to_str().unwrap()),
                Some(vec![sc.path(&file).to_string_lossy().into_owned()])
            );
        }
    }

    /// #1973: a POSIX-style absolute pattern ("/c/...") must expand. The
    /// root split only knows native roots, so before the entry-point fold
    /// the pattern became "//c/..." and the read_dir failed, leaving the
    /// literal pattern for the caller — the hole shred hit first.
    #[test]
    fn posix_absolute_pattern_expands() {
        let sc = ScratchCtx::new("glob-posix");
        std::fs::write(sc.path("a1.txt"), "1").unwrap();
        std::fs::write(sc.path("a2.txt"), "2").unwrap();
        std::fs::write(sc.path("b.log"), "3").unwrap();
        let ctx = sc.ctx();

        let pattern = format!("{}/a*.txt", sc.posix());
        let got = glob_expand_in(&ctx, &pattern).expect("POSIX absolute pattern must expand");
        assert_eq!(names(&got), ["a1.txt", "a2.txt"]);
        // The expanded spelling stays usable: api_path resolves each match.
        for p in &got {
            assert!(Path::new(&fs_win::api_path(&ctx, p)).exists(), "{p}");
        }

        // A wildcard in an intermediate segment recurses the same way
        // once the root is native.
        let sc2 = ScratchCtx::new("glob-posix-deep");
        std::fs::create_dir_all(sc2.path("g1")).unwrap();
        std::fs::write(sc2.path("g1/a1.txt"), "1").unwrap();
        std::fs::write(sc2.path("g1/a2.txt"), "2").unwrap();
        let ctx2 = sc2.ctx();
        let deep = format!("{}/g?/a*.txt", sc2.posix());
        let got = glob_expand_in(&ctx2, &deep).expect("intermediate wildcard must recurse");
        assert_eq!(names(&got), ["a1.txt", "a2.txt"]);
    }

    /// The other drive-dialect spellings the operand boundary owns
    /// (/cygdrive/X, /mnt/X) fold through the same entry point.
    #[test]
    fn other_drive_dialects_expand() {
        let sc = ScratchCtx::new("glob-cygdrive");
        std::fs::write(sc.path("c1.txt"), "1").unwrap();
        let ctx = sc.ctx();
        let native = sc.dir.to_string_lossy().replace('\\', "/");
        let b = native.as_bytes();
        let drive = (b[0] as char).to_ascii_lowercase();
        let tail = &native[2..]; // starts with '/'

        for prefix in ["/cygdrive", "/mnt"] {
            let pattern = format!("{prefix}/{drive}{tail}/c*.txt");
            let got =
                glob_expand_in(&ctx, &pattern).unwrap_or_else(|| panic!("{pattern} must expand"));
            assert_eq!(names(&got), ["c1.txt"], "{pattern}");
        }
    }

    /// Behaviour that must NOT change: a pattern with no metacharacter is
    /// the caller's literal operand, a relative pattern still expands, and
    /// an unmatched pattern still yields None (the literal fallback).
    #[test]
    fn literal_relative_and_unmatched_keep_their_contract() {
        let sc = ScratchCtx::new("glob-contract");
        std::fs::write(sc.path("a1.txt"), "1").unwrap();
        std::fs::write(sc.path("a2.txt"), "2").unwrap();
        let ctx = sc.ctx();

        // No metacharacter -> None even when the file exists.
        assert_eq!(glob_expand_in(&ctx, "a1.txt"), None);
        assert_eq!(
            glob_expand_in(&ctx, &format!("{}/a1.txt", sc.posix())),
            None
        );

        // Relative patterns keep working, under the plain spelling.
        let got = glob_expand_in(&ctx, "a*.txt").expect("relative pattern must expand");
        assert_eq!(names(&got), ["a1.txt", "a2.txt"]);
        // ...and keep their relative display spelling (no cwd prefix).
        assert!(got.iter().all(|p| p.starts_with("a") && !p.contains('/')));

        // Unmatched patterns stay None in every dialect.
        assert_eq!(glob_expand_in(&ctx, "zz*.txt"), None);
        assert_eq!(
            glob_expand_in(&ctx, &format!("{}/zz*.txt", sc.posix())),
            None
        );
        assert_eq!(
            glob_expand_in(&ctx, &format!("{}/zz/*.txt", sc.posix())),
            None
        );
    }

    #[test]
    fn host_opt_out_disables_wildcard_expansion() {
        let sc = ScratchCtx::new("glob-host-opt-out");
        std::fs::write(sc.path("a1.txt"), "1").unwrap();
        std::fs::write(sc.path("a2.txt"), "2").unwrap();
        let host = winux_core::host::MapHost {
            expand_wildcards: false,
            ..winux_core::host::MapHost::default()
        };
        let ctx = Ctx::with_host(sc.dir.clone(), &sc.env, &host);

        assert_eq!(glob_expand_in(&ctx, "a*.txt"), None);
        assert_eq!(
            glob_expand_in(&ctx, &format!("{}/a*.txt", sc.posix())),
            None
        );
    }
}
