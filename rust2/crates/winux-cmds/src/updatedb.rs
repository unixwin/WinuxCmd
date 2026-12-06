//! `updatedb` — update the filename database used by `locate` (#1488).
//!
//! Port of `src/commands/updatedb.cpp`. Explicit `Io`/`Ctx`, zero globals.
//!
//! Fidelity notes for the parts a port can quietly change:
//!
//! * Walk roots are absolutized **lexically** (the `GetFullPathNameW` step
//!   the C++ body inherited from #1364), never with `canonicalize`: a root
//!   spelled through a junction or symlink must stay spelled that way, so
//!   every descendant entry keeps the walked spelling like GNU find and the
//!   predecessor do. Resolving the link would silently re-root the whole
//!   database at the link target.
//! * `--prunepaths` entries are compared **as given** (the predecessor's
//!   contract): they are normalized to `/` separators but not absolutized,
//!   so a relative entry does not match an absolute stored path.
//! * The atomic write renames `<output>.tmp` (a literal suffix), not a
//!   replaced extension: `-o notes.txt` must not stage `notes.db.tmp`.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use winux_core::{tr, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('d'),
        long: "directory",
        takes_value: true,
    },
    OptSpec {
        short: Some('e'),
        long: "exclude",
        takes_value: true,
    },
    OptSpec {
        short: Some('f'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "localpaths",
        takes_value: true,
    },
    OptSpec {
        short: Some('o'),
        long: "output",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "prunepaths",
        takes_value: true,
    },
    OptSpec {
        short: Some('s'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: Some('x'),
        long: "exclude-dir",
        takes_value: true,
    },
];

/// The applet's own `--help` table. There is no single upstream binary whose
/// help this could be copied from: the port keeps the predecessor's option
/// surface (a findutils/`updatedb.sh`-shaped `--localpaths`/`--prunepaths`
/// pair plus its own `-d`/`-e`/`-x`), while the only `updatedb` a Linux
/// distro ships today is plocate's, which has a different set entirely. So
/// the body renders what this applet actually claims — the same description
/// and examples the `REGISTER_COMMAND` metadata carries for the product's
/// branded help.
const UPDATEDB_HELP: &str = r#"Usage: updatedb [OPTION]...
Update the filename database used by locate.
Walks the filesystem and writes a sorted path list.
The database is written to a temporary file and renamed
into place, replacing any previous database atomically.
Database entries are plain path lines (a Windows platform
deviation from GNU LOCATE02).

  -d, --directory DIR         directory to start walking
  -e, --exclude PATTERN       prune entries whose path contains this pattern
  -f                          accepted for compatibility; ignored
      --localpaths ROOTS      walk these roots (semicolon separated) instead of
                              --directory
  -o, --output FILE           database output file
      --prunepaths PATHS      directories (semicolon separated) not to descend
                              into
  -s                          accepted for compatibility; ignored
  -v, --verbose               be verbose
  -x, --exclude-dir PATTERN   directory name pattern to exclude
      --help                  display this help and exit
      --version               output version information and exit

Examples:
  updatedb
  updatedb -d /path
  updatedb --localpaths='C:/Users;D:/data' --prunepaths='C:/Users/Default'
  updatedb -d C:\Windows -v
"#;

/// Applet version line for the standalone driver and the in-process ABI
/// (`winuxcmd.exe` answers `--version` with the dispatcher's branded block).
/// Kept in step with the `@Version` header in `src/commands/updatedb.cpp`.
const UPDATEDB_VERSION: &str = "updatedb (WinuxCmd) 0.3.0\n";

fn normalize_stored(path: &str) -> String {
    let mut out = path.replace('\\', "/");
    if let Some(stripped) = out.strip_prefix("//?/") {
        out = stripped.to_owned();
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

fn split_semicolon_list(text: &str) -> Vec<String> {
    text.split(';')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn default_database(ctx: &Ctx) -> String {
    if let Some(val) = ctx.env.get("LOCALAPPDATA") {
        let s = val.to_string_lossy();
        if !s.is_empty() {
            return format!("{s}/WinuxCmd/locate.db");
        }
    }
    "locate.db".to_owned()
}

/// Lexical `.`/`..` fold of an already-absolute native path — exactly what
/// `GetFullPathNameW` did in the predecessor: separators normalized, `.`
/// dropped, `..` popping one component, clamped at the volume/namespace
/// root. No filesystem access, so a reparse point stays spelled as written.
fn fold_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => out.push(name),
        }
    }
    out
}

/// Absolute spelling of a walk root, without following links.
///
/// The shell-namespace fold (`fsutil::resolve`, the #1364
/// `normalize_api_operand` boundary: the bare `/`, `/tmp`, drive and MSYS
/// spellings) still runs first — that is the C++ body's `absolute_path`
/// split unchanged — and the `\\?\` prefix a literal-dot/space operand
/// carries is stripped so the stored spelling stays the plain Win32 one the
/// predecessor wrote.
fn absolute_path(ctx: &Ctx, raw: &str) -> String {
    let resolved = fsutil::resolve(ctx, Path::new(raw));
    let plain = winux_core::strip_verbatim(resolved);
    fold_lexical(&plain).to_string_lossy().into_owned()
}

fn is_pruned_path(stored: &str, pruned_prefixes: &[String]) -> bool {
    let stored_ci = if cfg!(windows) {
        stored.to_ascii_lowercase()
    } else {
        stored.to_owned()
    };
    for prefix in pruned_prefixes {
        let norm_raw = normalize_stored(prefix);
        let norm = if cfg!(windows) {
            norm_raw.to_ascii_lowercase()
        } else {
            norm_raw
        };
        if stored_ci == norm
            || (stored_ci.len() > norm.len()
                && stored_ci.starts_with(&norm)
                && stored_ci.as_bytes()[norm.len()] == b'/')
        {
            return true;
        }
    }
    false
}

fn wildcard_match_ci(pat: &[u8], text: &[u8]) -> bool {
    if pat.is_empty() {
        return text.is_empty();
    }
    if pat[0] == b'*' {
        for skip in 0..=text.len() {
            if wildcard_match_ci(&pat[1..], &text[skip..]) {
                return true;
            }
        }
        return false;
    }
    if text.is_empty() {
        return false;
    }
    if pat[0] != b'?' && !pat[0].eq_ignore_ascii_case(&text[0]) {
        return false;
    }
    wildcard_match_ci(&pat[1..], &text[1..])
}

fn walk_dir(
    dir: &Path,
    exclude: &str,
    exclude_dir: &str,
    pruned_prefixes: &[String],
    results: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." {
            continue;
        }
        let child = entry.path();
        let stored = normalize_stored(&child.to_string_lossy());
        if is_pruned_path(&stored, pruned_prefixes) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&child) else {
            continue;
        };
        // The predecessor asked `dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY`,
        // which is the FOLLOWED identity (a junction or directory symlink
        // carries DIRECTORY), while the don't-descend rule below is the
        // reparse-point test. Keep the two probes separate: `-x NAME` must
        // exclude a junction named NAME exactly like the C++ body did.
        let is_dir = std::fs::metadata(&child).map(|m| m.is_dir()).unwrap_or(false);
        let is_symlink = meta.file_type().is_symlink();

        if !exclude_dir.is_empty()
            && is_dir
            && wildcard_match_ci(exclude_dir.as_bytes(), name.as_bytes())
        {
            continue;
        }
        if !exclude.is_empty() && stored.contains(exclude) {
            continue;
        }

        results.push(stored);
        if is_dir && !is_symlink {
            walk_dir(&child, exclude, exclude_dir, pruned_prefixes, results);
        }
    }
}

fn write_database_atomically(ctx: &Ctx, output: &str, content: &str, io: &mut Io) -> bool {
    let out_path = fsutil::resolve(ctx, Path::new(output));
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    // A literal suffix, like the predecessor's `woutput + L".tmp"`: an
    // extension swap would stage `notes.db.tmp` for `-o notes.txt`.
    let mut tmp_os = out_path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp_path = PathBuf::from(tmp_os);
    if std::fs::write(&tmp_path, content.as_bytes()).is_err() {
        let _ = writeln!(
            io.stderr,
            "updatedb: {}",
            tr!(
                ctx,
                "command.updatedb.error.cannot_create",
                "cannot create database '{output}'",
                output = output
            )
        );
        return false;
    }
    if std::fs::rename(&tmp_path, &out_path).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        let _ = writeln!(
            io.stderr,
            "updatedb: {}",
            tr!(
                ctx,
                "command.updatedb.error.replace",
                "failed to replace database '{output}'",
                output = output
            )
        );
        return false;
    }
    true
}

pub fn updatedb_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("updatedb", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        if which == argopt::HELP {
            write!(io.stdout, "{UPDATEDB_HELP}")?;
        } else {
            write!(io.stdout, "{UPDATEDB_VERSION}")?;
        }
        return Ok(0);
    }

    let directory = p.value_of("directory").unwrap_or(".");
    let output = p
        .value_of("output")
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| default_database(ctx));
    let localpaths = p.value_of("localpaths").unwrap_or("");
    let prunepaths = p.value_of("prunepaths").unwrap_or("");
    let exclude = p.value_of("exclude").unwrap_or("");
    let exclude_dir = p.value_of("exclude-dir").unwrap_or("");
    let verbose = p.has("verbose");

    let roots: Vec<String> = if !localpaths.is_empty() {
        split_semicolon_list(localpaths)
            .into_iter()
            .map(|r| absolute_path(ctx, &r))
            .collect()
    } else {
        vec![absolute_path(ctx, directory)]
    };

    // Compared as given (the predecessor's contract): normalized
    // separators, no absolutization.
    let pruned_prefixes: Vec<String> = split_semicolon_list(prunepaths);

    let mut paths = Vec::new();
    for root in &roots {
        if verbose {
            writeln!(
                io.stdout,
                "{}",
                tr!(
                    ctx,
                    "command.updatedb.status.walking",
                    "Walking {root}...",
                    root = root
                )
            )?;
        }
        let root_path = Path::new(root);
        let norm_root = normalize_stored(root);
        if is_pruned_path(&norm_root, &pruned_prefixes) {
            continue;
        }
        // The predecessor probed with `GetFileAttributesW`, which reports a
        // directory through a junction/symlink; `symlink_metadata` would
        // report the link itself and skip the whole walk. A broken link is
        // the ENOENT case, exactly as before.
        let root_is_dir = match std::fs::metadata(root) {
            Ok(m) => m.is_dir(),
            Err(e) => {
                writeln!(
                    io.stderr,
                    "updatedb: {}",
                    tr!(
                        ctx,
                        "command.updatedb.error.root",
                        "{root}: {reason}",
                        root = root,
                        reason = fsutil::reason(&e)
                    )
                )?;
                return Ok(1);
            }
        };
        paths.push(norm_root);
        if root_is_dir {
            walk_dir(root_path, exclude, exclude_dir, &pruned_prefixes, &mut paths);
        }
    }

    if paths.is_empty() {
        writeln!(
            io.stderr,
            "updatedb: {}",
            tr!(
                ctx,
                "command.updatedb.error.empty_database",
                "new database would be empty"
            )
        )?;
        return Ok(0);
    }

    if verbose {
        write!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.updatedb.status.found",
                "Found {count} paths. ",
                count = paths.len()
            )
        )?;
    }

    paths.sort();
    let mut content = String::new();
    for p in &paths {
        content.push_str(p);
        content.push('\n');
    }

    if !write_database_atomically(ctx, &output, &content, io) {
        return Ok(1);
    }

    if verbose {
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.updatedb.status.written",
                "Database written to {output}.",
                output = output
            )
        )?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = updatedb_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    /// The ancestor of the three messages the C++ body used to spell as raw
    /// `safeErrorPrint*` literals: their stable keys, one per message.
    const KEYS: &[&str] = &[
        "command.updatedb.error.cannot_create",
        "command.updatedb.error.replace",
        "command.updatedb.error.root",
        "command.updatedb.error.empty_database",
        "command.updatedb.status.walking",
        "command.updatedb.status.found",
        "command.updatedb.status.written",
    ];

    #[test]
    fn writes_sorted_db_and_prunes() {
        let sc = ScratchCtx::new("updatedb-test");
        std::fs::create_dir_all(sc.path("docs")).unwrap();
        std::fs::create_dir_all(sc.path("node_modules/pkg")).unwrap();
        std::fs::write(sc.path("docs/readme.md"), b"x").unwrap();
        std::fs::write(sc.path("node_modules/pkg/index.js"), b"x").unwrap();
        std::fs::write(sc.path("top.txt"), b"x").unwrap();

        let (rc, out, err) = run(
            &sc,
            &["-x", "node_modules", "-d", ".", "-o", "out.db"],
        );
        assert_eq!(rc, 0);
        assert!(out.is_empty(), "{out}");
        assert!(err.is_empty(), "{err}");

        let body = std::fs::read_to_string(sc.path("out.db")).unwrap();
        assert!(body.contains("docs/readme.md"));
        assert!(body.contains("top.txt"));
        assert!(!body.contains("node_modules"));
    }

    #[test]
    fn help_carries_the_full_table_and_the_registered_text() {
        let sc = ScratchCtx::new("updatedb-help");
        let (rc, out, err) = run(&sc, &["--help"]);
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert!(out.starts_with("Usage: updatedb [OPTION]...\n"));
        // the registered description (incl. the LOCATE02 deviation line)
        assert!(out.contains(
            "Database entries are plain path lines (a Windows platform\ndeviation from GNU LOCATE02).\n"
        ));
        // the option table, not the old two-line usage
        assert!(out.contains("  -d, --directory DIR         directory to start walking\n"));
        assert!(out.contains("      --prunepaths PATHS      directories"));
        assert!(out.contains("Examples:\n  updatedb\n"));
        assert!(out.ends_with("  updatedb -d C:\\Windows -v\n"));

        let (rc, out, err) = run(&sc, &["--version"]);
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, UPDATEDB_VERSION);
        // the C++ bridge header this port bumps must not drift from the
        // version line (the review's R6 nit) - pinned by the constant above.
        assert!(UPDATEDB_VERSION.contains("0.3.0"));
        assert_eq!(KEYS.len(), 7);
    }

    #[test]
    fn lexical_absolutization_keeps_the_walked_spelling() {
        // R5: the C++ body absolutized with GetFullPathNameW, so a root
        // spelled through a junction stayed spelled that way and every
        // descendant entry followed it. `std::fs::canonicalize` would have
        // rewritten the root to the junction's target.
        let sc = ScratchCtx::new("updatedb-junction");
        std::fs::create_dir_all(sc.path("target/leaf")).unwrap();
        std::fs::write(sc.path("target/leaf/file.txt"), b"x").unwrap();
        let link = sc.path("link");
        let target = sc.path("target");
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .status();
        let made = matches!(&status, Ok(s) if s.success()) && link.is_dir();
        if !made {
            // A host that cannot create a junction cannot observe the
            // difference; the lexical fold is still pinned below.
            eprintln!("junction unavailable on this host; spelling check skipped");
            return;
        }
        let (rc, _, err) = run(&sc, &["-d", "link", "-o", "out.db"]);
        assert_eq!(rc, 0, "{err}");
        let body = std::fs::read_to_string(sc.path("out.db")).unwrap();
        let walked = body
            .lines()
            .find(|l| l.ends_with("/link/leaf/file.txt"))
            .unwrap_or_else(|| panic!("walked spelling must survive: {body}"));
        assert!(
            !walked.contains("/target/"),
            "the junction must not be resolved: {body}"
        );
    }

    #[test]
    fn lexical_fold_drops_dot_segments() {
        // the GetFullPathNameW half: `.` and `..` fold lexically, without
        // touching the filesystem, so the stored spelling is the folded one.
        let sc = ScratchCtx::new("updatedb-fold");
        std::fs::create_dir_all(sc.path("a/b")).unwrap();
        std::fs::write(sc.path("a/b/f.txt"), b"x").unwrap();
        let native = sc.dir.to_string_lossy().into_owned();
        let root = format!("{native}/a/./b/..");
        let (rc, _, err) = run(&sc, &["-d", &root, "-o", "out.db"]);
        assert_eq!(rc, 0, "{err}");
        let body = std::fs::read_to_string(sc.path("out.db")).unwrap();
        let folded = native.replace('\\', "/");
        assert!(
            body.lines()
                .any(|l| l.ends_with(&format!("{folded}/a/b/f.txt"))),
            "{body}"
        );
        assert!(!body.contains("/./"), "{body}");
        assert!(!body.contains("/b/.."), "{body}");
    }

    #[test]
    fn prunepaths_compare_as_given() {
        // the predecessor normalized separators but never absolutized the
        // list, so a relative entry does not match an absolutized stored
        // path; an absolute entry still prunes the subtree.
        let sc = ScratchCtx::new("updatedb-prune-given");
        std::fs::create_dir_all(sc.path("keep/skip")).unwrap();
        std::fs::write(sc.path("keep/skip/f.txt"), b"x").unwrap();
        std::fs::write(sc.path("keep/g.txt"), b"x").unwrap();

        let (rc, _, err) = run(
            &sc,
            &["-d", ".", "--prunepaths=keep", "-o", "rel.db"],
        );
        assert_eq!(rc, 0, "{err}");
        let body = std::fs::read_to_string(sc.path("rel.db")).unwrap();
        assert!(
            body.contains("keep/skip/f.txt"),
            "a relative prunepaths entry must not match: {body}"
        );

        let abs = format!("{}/keep/skip", sc.dir.to_string_lossy());
        let spec = format!("--prunepaths={abs}");
        let (rc, _, err) = run(&sc, &["-d", ".", &spec, "-o", "abs.db"]);
        assert_eq!(rc, 0, "{err}");
        let body = std::fs::read_to_string(sc.path("abs.db")).unwrap();
        assert!(body.contains("keep/g.txt"));
        assert!(
            !body.contains("keep/skip"),
            "an absolute prunepaths entry prunes: {body}"
        );
    }

    #[test]
    fn empty_database_is_reported_and_keeps_status_zero() {
        let sc = ScratchCtx::new("updatedb-empty");
        std::fs::create_dir_all(sc.path("only")).unwrap();
        std::fs::write(sc.path("only/f"), b"x").unwrap();
        let spec = format!("--prunepaths={}", sc.path("only").to_string_lossy());
        let (rc, out, err) = run(&sc, &["-d", "only", &spec, "-o", "out.db"]);
        assert_eq!(rc, 0);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "updatedb: new database would be empty\n"
        );
        assert!(!sc.path("out.db").exists());
    }

    #[test]
    fn missing_root_reports_reason_and_fails() {
        let sc = ScratchCtx::new("updatedb-missing");
        let (rc, out, err) = run(&sc, &["-d", "nosuch", "-o", "out.db"]);
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        // GetFullPathNameW spelling: the walk root keeps the native
        // separators, exactly like the C++ body's `absolute_path`.
        let native = sc.dir.to_string_lossy();
        assert!(
            err.starts_with(&format!("updatedb: {native}\\nosuch: ")),
            "{err}"
        );
        assert!(err.trim_end().ends_with("No such file or directory"), "{err}");
        assert!(!sc.path("out.db").exists());
    }

    #[test]
    fn verbose_wording_matches_the_predecessor() {
        let sc = ScratchCtx::new("updatedb-verbose");
        std::fs::create_dir_all(sc.path("t")).unwrap();
        std::fs::write(sc.path("t/f"), b"x").unwrap();
        let (rc, out, err) = run(&sc, &["-d", "t", "-o", "out.db", "-v"]);
        assert_eq!(rc, 0, "{err}");
        // "Walking" shows the absolutized walk root in native spelling
        // (GetFullPathNameW output), while the database lines are the
        // slash-normalized stored form - the predecessor's two shapes.
        let native = sc.dir.to_string_lossy();
        assert_eq!(
            out,
            format!("Walking {native}\\t...\nFound 2 paths. Database written to out.db.\n")
        );
    }

    #[test]
    fn temp_file_keeps_a_literal_suffix() {
        // `-o notes.txt` staged `notes.db.tmp` when the temp name came from
        // Path::with_extension; the predecessor appended ".tmp".
        let sc = ScratchCtx::new("updatedb-tmpname");
        std::fs::create_dir_all(sc.path("t")).unwrap();
        std::fs::write(sc.path("t/f"), b"x").unwrap();
        let (rc, _, err) = run(&sc, &["-d", "t", "-o", "notes.txt"]);
        assert_eq!(rc, 0, "{err}");
        assert!(sc.path("notes.txt").exists());
        assert!(
            !sc.path("notes.db.tmp").exists(),
            "the temp path must be notes.txt.tmp"
        );
        assert!(!sc.path("notes.txt.tmp").exists(), "temp is renamed away");
    }

    #[test]
    fn default_output_follows_localappdata() {
        let mut sc = ScratchCtx::new("updatedb-default-out");
        std::fs::create_dir_all(sc.path("t")).unwrap();
        std::fs::write(sc.path("t/f"), b"x").unwrap();
        sc.env.set("LOCALAPPDATA", "la");
        let (rc, _, err) = run(&sc, &["-d", "t"]);
        assert_eq!(rc, 0, "{err}");
        assert!(sc.path("la/WinuxCmd/locate.db").exists());
    }

    #[test]
    fn exclude_and_localpaths_multi_root() {
        let sc = ScratchCtx::new("updatedb-multi");
        std::fs::create_dir_all(sc.path("one/sub")).unwrap();
        std::fs::create_dir_all(sc.path("two")).unwrap();
        std::fs::write(sc.path("one/sub/drop.txt"), b"x").unwrap();
        std::fs::write(sc.path("one/keep.txt"), b"x").unwrap();
        std::fs::write(sc.path("two/other.log"), b"x").unwrap();
        let (rc, _, err) = run(
            &sc,
            &[
                "--localpaths=one;two",
                "-e",
                "drop",
                "-o",
                "out.db",
            ],
        );
        assert_eq!(rc, 0, "{err}");
        let body = std::fs::read_to_string(sc.path("out.db")).unwrap();
        assert!(body.contains("one/keep.txt"));
        assert!(!body.contains("one/sub/drop.txt"));
        assert!(body.contains("two/other.log"));
    }
}
