//! `look` — display lines beginning with a given string (util-linux 2.39.3 semantics).

use std::ffi::OsString;
use std::path::Path;

use crate::argopt::{self, OptSpec};
use crate::fsutil::resolve;
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('d'),
        long: "alphanum",
        takes_value: false,
    },
    OptSpec {
        short: Some('f'),
        long: "ignore-case",
        takes_value: false,
    },
    OptSpec {
        short: Some('a'),
        long: "alternative",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "terminate",
        takes_value: true,
    },
];

const LOOK_HELP_BODY: &str = "\
Usage: look [OPTION]... STRING [FILE]
Display lines beginning with STRING.  Performs a binary search, so
FILE must be sorted.  With no FILE, a default dictionary is used
(not available on Windows, so an explicit FILE is required).

  -a, --alternative     use alternative dictionary order
  -d, --alphanum        compare only alphanumeric and blanks
  -f, --ignore-case     ignore case when comparing
  -t, --terminate=CHAR  terminate string at CHAR
      --help            display this help and exit
  -V, --version         output version information and exit

";

fn norm_byte(b: u8, alphanum: bool, ignore_case: bool) -> u8 {
    let mut c = if ignore_case {
        b.to_ascii_lowercase()
    } else {
        b
    };
    if alphanum && !c.is_ascii_alphanumeric() && c != b' ' && c != b'\t' {
        c = b' ';
    }
    c
}

fn key_for_compare(s: &[u8], terminator: Option<u8>, alphanum: bool, ignore_case: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &b in s {
        let nb = norm_byte(b, alphanum, ignore_case);
        out.push(nb);
        if terminator == Some(nb) {
            break;
        }
    }
    out
}

fn open_error_reason(err: &std::io::Error, path: &Path) -> &'static str {
    if std::fs::metadata(path).is_ok_and(|m| m.is_dir()) {
        "Is a directory"
    } else if err.kind() == std::io::ErrorKind::PermissionDenied {
        "Permission denied"
    } else {
        "No such file or directory"
    }
}

pub fn look_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("look", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    LOOK_HELP_BODY,
                    gnuhelp::footer("look", "look invocation")
                )?;
                0
            }
            _ => {
                writeln!(io.stdout, "look (WinuxCmd) 2.0")?;
                0
            }
        });
    }

    if p.positionals.is_empty() {
        let _ = writeln!(io.stderr, "look: missing operand");
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "look"));
        return Ok(1);
    }

    let raw_key = p.positionals[0].to_string_lossy().into_owned();
    let file_operand = if p.positionals.len() >= 2 {
        p.positionals[1].to_string_lossy().into_owned()
    } else {
        let _ = writeln!(io.stderr, "look: no dictionary file given");
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "look"));
        return Ok(1);
    };

    let alphanum = p.has("alphanum");
    let ignore_case = p.has("ignore-case");
    let terminator = p
        .value_of("terminate")
        .and_then(|s| s.as_bytes().first().copied())
        .map(|b| norm_byte(b, alphanum, ignore_case));

    let resolved = resolve(ctx, Path::new(&file_operand));
    if std::fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
        let _ = writeln!(io.stderr, "look: {file_operand}: Is a directory");
        return Ok(1);
    }
    let data = match std::fs::read(&resolved) {
        Ok(d) => d,
        Err(e) => {
            let reason = open_error_reason(&e, &resolved);
            let _ = writeln!(io.stderr, "look: {file_operand}: {reason}");
            return Ok(1);
        }
    };

    let mut lines: Vec<&[u8]> = Vec::new();
    let mut start = 0usize;
    while start < data.len() {
        if let Some(rel) = data[start..].iter().position(|&b| b == b'\n') {
            let mut end = start + rel;
            if end > start && data[end - 1] == b'\r' {
                end -= 1;
            }
            lines.push(&data[start..end]);
            start = start + rel + 1;
        } else {
            lines.push(&data[start..]);
            break;
        }
    }

    if lines.is_empty() {
        return Ok(1);
    }

    let key = key_for_compare(raw_key.as_bytes(), terminator, alphanum, ignore_case);
    let mut lo = 0usize;
    let mut hi = lines.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let cmp = key_for_compare(lines[mid], terminator, alphanum, ignore_case);
        if cmp < key {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }

    let mut printed = 0usize;
    for &line in &lines[lo..] {
        let cmp = key_for_compare(line, terminator, alphanum, ignore_case);
        if !cmp.starts_with(&key) {
            if key.is_empty() && !cmp.is_empty() {
                // empty key matches every line
            } else {
                break;
            }
        }
        if cmp.starts_with(&key) {
            io.stdout.write_all(line)?;
            io.stdout.write_all(b"\n")?;
            printed += 1;
        }
    }

    Ok(if printed > 0 { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = look_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn basic_and_ignore_case() {
        let sc = ScratchCtx::new("look-basic");
        std::fs::write(sc.path("words"), "Apple\nbanana\ncherry\ndelta\n").unwrap();
        let (r, out, err) = run_in(&sc, &["ban", "words"]);
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert_eq!(out, "banana\n");

        let (r, out, _) = run_in(&sc, &["-f", "app", "words"]);
        assert_eq!(r, 0);
        assert_eq!(out, "Apple\n");

        let (r, out, _) = run_in(&sc, &["-f", "delt", "words"]);
        assert_eq!(r, 0);
        assert_eq!(out, "delta\n");

        let (r, out, _) = run_in(&sc, &["missing", "words"]);
        assert_eq!(r, 1);
        assert!(out.is_empty());
    }

    #[test]
    fn error_surfaces() {
        let sc = ScratchCtx::new("look-err");
        let (r, _, err) = run_in(&sc, &[]);
        assert_eq!(r, 1);
        assert!(err.contains("missing operand"));

        let (r, _, err) = run_in(&sc, &["abc"]);
        assert_eq!(r, 1);
        assert!(err.contains("no dictionary file given"));

        let (r, _, err) = run_in(&sc, &["abc", "no_such_file"]);
        assert_eq!(r, 1);
        assert!(err.contains("No such file or directory"));
    }
}
