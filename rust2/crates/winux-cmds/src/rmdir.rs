//! `rmdir` — GNU coreutils semantics (probed against coreutils 9.4).
//!
//! Removes empty directories; failures print
//! `rmdir: failed to remove 'X': reason` and the aggregate status is 1.
//! `--ignore-fail-on-non-empty` suppresses exactly the non-empty failures.
//! `-p` also walks the operand's lexical parents upward, stopping at the
//! first failure (reported as `failed to remove directory 'X'`).
//! `-v` prints `rmdir: removing directory, 'X'` (comma!) **to stdout**
//! before each removal attempt. Empty operands fail like missing paths.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::fsutil::{reason, resolve};
use winux_core::{quoteaf, usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('p'),
        long: "parents",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "ignore-fail-on-non-empty",
        takes_value: false,
    },
    // [GNU] --path: deprecated hidden alias for -p/--parents (#1075).
    OptSpec {
        short: None,
        long: "path",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "verbose",
        takes_value: false,
    },
];

pub fn rmdir_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("rmdir", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if p.has("help") || p.has("version") {
        return Ok(0);
    }
    if p.positionals.is_empty() {
        let _ = usage_error(ctx, io, "rmdir", &crate::messages::missing_operand(ctx));
        return Ok(1);
    }
    let parents = p.has("parents") || p.has("path");
    let ignore_nonempty = p.has("ignore-fail-on-non-empty");
    let verbose = p.has("verbose");

    let mut failed = false;
    {
        let out = &mut *io.stdout;
        for operand in &p.positionals {
            let name = operand.to_string_lossy().into_owned();
            if verbose {
                let _ = writeln!(out, "rmdir: removing directory, {}", quoteaf(&name));
            }
            if let Err(kind) = remove_one(ctx, &name) {
                if !(ignore_nonempty && kind == FailKind::NonEmpty) {
                    let path = resolve(ctx, &name);
                    let e = fail_error(&path, kind);
                    let _ = writeln!(
                        io.stderr,
                        "rmdir: failed to remove {}: {}",
                        quoteaf(&name),
                        reason(&e)
                    );
                    failed = true;
                }
                continue;
            }
            if parents {
                let mut cur = name.trim_end_matches(['/', '\\']);
                while let Some(sep_idx) = cur.rfind(['/', '\\']) {
                    let mut end = sep_idx;
                    let bytes = cur.as_bytes();
                    while end > 0 && (bytes[end - 1] == b'/' || bytes[end - 1] == b'\\') {
                        end -= 1;
                    }
                    if end == 0 {
                        break;
                    }
                    let parent = &cur[..end];
                    // Stop at '.' / '..' or bare drive prefix ('C:') per GNU remove_parents
                    if parent == "."
                        || parent == ".."
                        || (parent.len() == 2
                            && parent.as_bytes()[0].is_ascii_alphabetic()
                            && parent.as_bytes()[1] == b':')
                    {
                        break;
                    }
                    if verbose {
                        let _ = writeln!(out, "rmdir: removing directory, {}", quoteaf(parent));
                    }
                    if let Err(kind) = remove_one(ctx, parent) {
                        if !(ignore_nonempty && kind == FailKind::NonEmpty) {
                            let path = resolve(ctx, parent);
                            let e = fail_error(&path, kind);
                            let _ = writeln!(
                                io.stderr,
                                "rmdir: failed to remove directory {}: {}",
                                quoteaf(parent),
                                reason(&e)
                            );
                            failed = true;
                        }
                        break;
                    }
                    cur = parent;
                }
            }
        }
    }
    Ok(if failed { 1 } else { 0 })
}

#[derive(Clone, Copy, PartialEq)]
enum FailKind {
    NotFound,
    NonEmpty,
    NotADirectory,
    Other,
}

fn fail_error(path: &std::path::Path, kind: FailKind) -> std::io::Error {
    match kind {
        FailKind::NotFound => std::fs::remove_dir(path).unwrap_err(),
        FailKind::NonEmpty => {
            let _ = std::fs::remove_dir(path);
            std::io::Error::from(std::io::ErrorKind::DirectoryNotEmpty)
        }
        FailKind::NotADirectory => std::io::Error::from(std::io::ErrorKind::NotADirectory),
        FailKind::Other => std::io::Error::from(std::io::ErrorKind::Other),
    }
}

fn remove_one(ctx: &Ctx, name: &str) -> Result<(), FailKind> {
    if name.is_empty() {
        return Err(FailKind::NotFound);
    }
    let path = resolve(ctx, name);
    match std::fs::symlink_metadata(&path) {
        Err(_) => Err(FailKind::NotFound),
        Ok(md) => {
            if !md.is_dir() {
                return Err(FailKind::NotADirectory);
            }
            match std::fs::remove_dir(&path) {
                Ok(()) => Ok(()),
                Err(e) => match e.kind() {
                    std::io::ErrorKind::NotFound => Err(FailKind::NotFound),
                    std::io::ErrorKind::DirectoryNotEmpty => Err(FailKind::NonEmpty),
                    _ => Err(FailKind::Other),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn remove_and_fail_paths() {
        let sc = ScratchCtx::new("rmdir");
        let ctx = sc.ctx();
        std::fs::create_dir(sc.path("d")).unwrap();
        let mut io = MemIo::new("");
        let args = ["d".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(!sc.path("d").exists());

        // missing
        let mut io = MemIo::new("");
        let args = ["d".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(io.err().contains("No such file or directory"));

        // non-empty
        std::fs::create_dir(sc.path("d2")).unwrap();
        std::fs::write(sc.path("d2/x"), "1").unwrap();
        let mut io = MemIo::new("");
        let args = ["d2".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(io.err().contains("Directory not empty"));

        // ignore-fail-on-non-empty
        let mut io = MemIo::new("");
        let args = ["--ignore-fail-on-non-empty".into(), "d2".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert_eq!(io.err(), "");
    }

    #[test]
    fn parents_chain() {
        let sc = ScratchCtx::new("rmdirp");
        let ctx = sc.ctx();
        std::fs::create_dir_all(sc.path("a/b/c")).unwrap();
        let mut io = MemIo::new("");
        let args = ["-p".into(), "a/b/c".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
        assert!(!sc.path("a").exists());

        // ancestor failure stops the walk with status 1
        std::fs::create_dir_all(sc.path("x/y")).unwrap();
        std::fs::write(sc.path("x/keep"), "1").unwrap();
        let mut io = MemIo::new("");
        let args = ["-p".into(), "x/y".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
        assert!(io.err().contains("Directory not empty"));
        assert!(sc.path("x").exists());
    }

    #[test]
    fn verbose_stdout_format() {
        let sc = ScratchCtx::new("rmdirv");
        let ctx = sc.ctx();
        std::fs::create_dir(sc.path("dv")).unwrap();
        let mut io = MemIo::new("");
        let args = ["-v".into(), "dv".into()];
        super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(io.out(), "rmdir: removing directory, 'dv'\n");
    }

    #[test]
    fn parents_dot_prefix_and_backslash() {
        let sc = ScratchCtx::new("rmdirp-dot");
        let ctx = sc.ctx();
        std::fs::create_dir_all(sc.path("d1/d2")).unwrap();
        let mut io = MemIo::new("");
        let args = ["-p".into(), "./d1/d2".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0, "stderr={}", io.err());
        assert!(!sc.path("d1").exists());

        std::fs::create_dir_all(sc.path("b1/b2")).unwrap();
        let mut io = MemIo::new("");
        let args = ["-p".into(), "b1\\b2".into()];
        let r = super::rmdir_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0, "stderr={}", io.err());
        assert!(!sc.path("b1").exists());
    }
}
