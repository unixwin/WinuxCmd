//! `locate` — find files by name in a filename database (#1488).
//!
//! Port of `src/commands/locate.cpp` (mlocate 0.26 option set + plain-line
//! database format; the help/version bodies are mlocate 0.26-5's). Explicit
//! `Io`/`Ctx`, zero globals.
//!
//! Option surface: every option the mlocate help table advertises is
//! accepted, including the spellings the replaced C++ body never declared —
//! `-q/--quiet`, `-n` (the documented `-l` synonym), `-H` (the documented
//! `-P` synonym), and the two regexp modes
//! (`-r, --regexp REGEXP` = basic, `--regex` = extended). The help text and
//! the parser therefore advertise the same surface.
//!
//! Every runtime message goes through `tr!` with a stable
//! `command.locate.*` key and an English fallback.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;

use winux_core::{tr, try_help, CmdResult, Ctx, Io};
use winux_regex::{Regex, Syntax};

use crate::argopt::{self, OptSpec};
use crate::find::fnm::fnmatch;
use crate::fsutil;

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('0'),
        long: "null",
        takes_value: false,
    },
    OptSpec {
        short: Some('A'),
        long: "all",
        takes_value: false,
    },
    OptSpec {
        short: Some('b'),
        long: "basename",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "count",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "database",
        takes_value: true,
    },
    OptSpec {
        short: Some('e'),
        long: "existing",
        takes_value: false,
    },
    OptSpec {
        short: Some('E'),
        long: "non-existing",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore-case",
        takes_value: false,
    },
    OptSpec {
        short: Some('l'),
        long: "limit",
        takes_value: true,
    },
    // `-n LIMIT` is the second spelling mlocate documents for the same
    // option ("-l, --limit, -n LIMIT"). Short-only so `--limit` keeps
    // resolving to exactly one long name (two specs sharing a long name
    // would make every `--lim` abbreviation ambiguous); the handler reads
    // whichever key the spelling recorded.
    OptSpec {
        short: Some('n'),
        long: "",
        takes_value: true,
    },
    OptSpec {
        short: Some('L'),
        long: "follow",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "mmap",
        takes_value: false,
    },
    OptSpec {
        short: Some('P'),
        long: "nofollow",
        takes_value: false,
    },
    // `-H` is the second spelling mlocate documents for `-P`
    // ("-P, --nofollow, -H"); short-only for the same reason as `-n`.
    OptSpec {
        short: Some('H'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "print",
        takes_value: false,
    },
    // mlocate's longopts table has two distinct entries here: "regexp"
    // (short 'r', required_argument) selects basic regexps and supplies
    // the pattern itself, "regex" (no short) makes the positional patterns
    // extended regexps.
    OptSpec {
        short: Some('r'),
        long: "regexp",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "regex",
        takes_value: false,
    },
    OptSpec {
        short: Some('q'),
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: Some('S'),
        long: "statistics",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "stdio",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "wholename",
        takes_value: false,
    },
    // -V is version, as both mlocate 0.26 (the help body below) and plocate
    // 1.1.19 accept it (probed: `locate -V` rc 0 on both). Short-only so
    // --version keeps resolving through the shared virtual option.
    OptSpec {
        short: Some('V'),
        long: "",
        takes_value: false,
    },
];

// `locate --help` verbatim from mlocate 0.26-5 `locate --help` (the
// Debian/Ubuntu locate implementation this port's option set follows: the
// installed WSL `locate` is a plocate symlink, whose help lists a different
// option set). The body starts at `Usage:` and ends with the bug-report
// line.
const LOCATE_HELP: &str = r#"Usage: locate [OPTION]... [PATTERN]...
Search for entries in a mlocate database.

  -A, --all              only print entries that match all patterns
  -b, --basename         match only the base name of path names
  -c, --count            only print number of found entries
  -d, --database DBPATH  use DBPATH instead of default database (which is
                         /var/lib/mlocate/mlocate.db)
  -e, --existing         only print entries for currently existing files
  -L, --follow           follow trailing symbolic links when checking file
                         existence (default)
  -h, --help             print this help
  -i, --ignore-case      ignore case distinctions when matching patterns
  -l, --limit, -n LIMIT  limit output (or counting) to LIMIT entries
  -m, --mmap             ignored, for backward compatibility
  -P, --nofollow, -H     don't follow trailing symbolic links when checking file
                         existence
  -0, --null             separate entries with NUL on output
  -S, --statistics       don't search for entries, print statistics about each
                         used database
  -q, --quiet            report no error messages about reading databases
  -r, --regexp REGEXP    search for basic regexp REGEXP instead of patterns
      --regex            patterns are extended regexps
  -s, --stdio            ignored, for backward compatibility
  -V, --version          print version information
  -w, --wholename        match whole path name (default)

Report bugs to mitr@redhat.com.
"#;

/// `locate --version` verbatim from mlocate 0.26 (the implementation the
/// port's option set and help body follow; plocate prints a different banner,
/// see the oracle-note in the gate table). Both accept `-V`.
const LOCATE_VERSION: &str = r#"mlocate 0.26
Copyright (C) 2007 Red Hat, Inc. All rights reserved.
This software is distributed under the GPL v.2.

This program is provided with NO WARRANTY, to the extent permitted by law.
"#;

/// How a pattern is interpreted, mirroring mlocate's
/// `conf_match_regexp`/`conf_match_regexp_basic` pair.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MatchMode {
    /// fnmatch for metacharacter patterns, plain substring otherwise.
    Pattern,
    /// `-r`/`--regexp`: basic regular expressions.
    BasicRegexp,
    /// `--regex`: extended regular expressions.
    ExtendedRegexp,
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

fn split_db_lines(data: &str) -> Vec<String> {
    data.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

fn basename_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// mlocate's "is this a simple pattern" test:
/// `strpbrk(pattern, "*?[\\") == NULL`. Only those four bytes route a
/// pattern into fnmatch; a `]` on its own is an ordinary character.
fn contains_metacharacter(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b'*' | b'?' | b'[' | b'\\'))
}

/// The limit, from either documented spelling: `-l`/`--limit` records under
/// the long key `limit`, and the short-only `-n` alias records under the
/// short character `"n"` (argopt keys a short-only value spec by its short
/// character, #2032 — before that fix it recorded under `""`, which is why
/// the empty key is still accepted for a branch that predates it).
/// `events` keeps argv order, so the last spelling wins, exactly like
/// mlocate's assignment order.
fn limit_value(p: &argopt::Parsed) -> Option<&str> {
    p.events
        .iter()
        .rev()
        .find(|e| e.value.is_some() && (e.key == "limit" || e.key == "n" || e.key.is_empty()))
        .and_then(|e| e.value.as_deref())
}

fn compile_regexes(
    ctx: &Ctx,
    io: &mut Io,
    patterns: &[String],
    mode: MatchMode,
    ignore_case: bool,
) -> Option<Vec<Regex>> {
    let syntax = if mode == MatchMode::BasicRegexp {
        Syntax::Basic
    } else {
        Syntax::Extended
    };
    let mut compiled = Vec::with_capacity(patterns.len());
    for pat in patterns {
        let re = if ignore_case {
            Regex::compile_ignore_case(syntax, pat)
        } else {
            Regex::compile(syntax, pat)
        };
        match re {
            Ok(re) => compiled.push(re),
            Err(e) => {
                // mlocate: error (EXIT_FAILURE, 0, "invalid regexp `%s': %s").
                let _ = writeln!(
                    io.stderr,
                    "locate: {}",
                    tr!(
                        ctx,
                        "command.locate.error.invalid_regexp",
                        "invalid regexp `{pattern}': {reason}",
                        pattern = pat,
                        reason = e.message()
                    )
                );
                let _ = writeln!(io.stderr, "{}", try_help(ctx, "locate"));
                return None;
            }
        }
    }
    Some(compiled)
}

pub fn locate_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("locate", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        if which == argopt::HELP {
            write!(io.stdout, "{LOCATE_HELP}")?;
        } else {
            write!(io.stdout, "{LOCATE_VERSION}")?;
        }
        return Ok(0);
    }
    if p.has("V") {
        write!(io.stdout, "{LOCATE_VERSION}")?;
        return Ok(0);
    }

    let null_sep = p.has("null");
    let all = p.has("all");
    let count = p.has("count");
    let existing = p.has("existing");
    let non_existing = p.has("non-existing");
    let ignore_case = p.has("ignore-case");
    let quiet = p.has("quiet");
    let statistics = p.has("statistics");
    let basename = p.flag_last(&["basename", "wholename"]) == Some("basename");

    let limit: Option<u64> = if let Some(raw) = limit_value(&p) {
        if raw.starts_with('-') {
            writeln!(
                io.stderr,
                "locate: {}",
                tr!(
                    ctx,
                    "command.locate.error.invalid_negative_limit",
                    "invalid negative limit"
                )
            )?;
            return Ok(1);
        }
        match raw.parse::<u64>() {
            Ok(v) => Some(v),
            Err(_) => {
                writeln!(
                    io.stderr,
                    "locate: {}",
                    tr!(
                        ctx,
                        "command.locate.error.invalid_limit_argument",
                        "invalid argument '{arg}' for '--limit'",
                        arg = raw
                    )
                )?;
                return Ok(1);
            }
        }
    } else {
        None
    };

    let positionals: Vec<String> = p
        .positionals
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    // -r/--regexp supplies its patterns as option arguments, in argv order;
    // every occurrence appends one.
    let regexp_patterns: Vec<String> = p
        .values
        .iter()
        .filter(|(k, _)| k == "regexp")
        .map(|(_, v)| v.clone())
        .collect();

    let mode = if !regexp_patterns.is_empty() {
        // mlocate: "--regexp REGEXP  search for basic regexp REGEXP instead
        // of patterns" — the option argument IS the pattern list, so a
        // positional operand is a usage error.
        if !positionals.is_empty() {
            writeln!(
                io.stderr,
                "locate: {}",
                tr!(
                    ctx,
                    "command.locate.error.non_option_with_regexp",
                    "non-option arguments are not allowed with --regexp"
                )
            )?;
            writeln!(io.stderr, "{}", try_help(ctx, "locate"))?;
            return Ok(1);
        }
        MatchMode::BasicRegexp
    } else if p.has("regex") {
        // mlocate: "--regex  patterns are extended regexps".
        MatchMode::ExtendedRegexp
    } else {
        MatchMode::Pattern
    };

    let patterns: Vec<String> = if mode == MatchMode::BasicRegexp {
        regexp_patterns
    } else {
        positionals
    };

    if patterns.is_empty() && !statistics {
        writeln!(
            io.stderr,
            "locate: {}",
            tr!(ctx, "command.locate.error.missing_operand", "missing operand")
        )?;
        writeln!(io.stderr, "{}", try_help(ctx, "locate"))?;
        return Ok(1);
    }

    let mut regexes = Vec::new();
    if mode != MatchMode::Pattern {
        match compile_regexes(ctx, io, &patterns, mode, ignore_case) {
            Some(re) => regexes = re,
            None => return Ok(1),
        }
    }

    if limit == Some(0) {
        if count {
            writeln!(io.stdout, "0")?;
        }
        return Ok(0);
    }

    let sep = if cfg!(windows) { ';' } else { ':' };
    let (user_selected, elements): (bool, Vec<String>) = if let Some(db) = p.value_of("database") {
        (
            true,
            db.split(sep)
                .map(|e| {
                    if e.is_empty() || e == "." {
                        default_database(ctx)
                    } else {
                        e.to_owned()
                    }
                })
                .collect(),
        )
    } else if let Some(env) = ctx.env.get("LOCATE_PATH") {
        let spec = env.to_string_lossy();
        (
            true,
            spec.split(sep)
                .map(|e| {
                    if e.is_empty() || e == "." {
                        default_database(ctx)
                    } else {
                        e.to_owned()
                    }
                })
                .collect(),
        )
    } else {
        (false, vec![default_database(ctx)])
    };

    let mut accepted = 0u64;
    let mut did_stdin = false;
    let mut limit_reached = false;
    let mut output = String::new();

    for element in elements {
        if limit_reached {
            break;
        }
        let db_lines = if element == "-" {
            if did_stdin {
                // [mlocate] handle_dbpath_entry: "can not read two databases
                // from standard input" is an unconditional exit.
                writeln!(
                    io.stderr,
                    "locate: {}",
                    tr!(
                        ctx,
                        "command.locate.warning.stdin_twice",
                        "warning: the locate database can only be read from stdin once."
                    )
                )?;
                return Ok(0);
            }
            did_stdin = true;
            let mut buf = String::new();
            let _ = io.stdin.read_to_string(&mut buf);
            split_db_lines(&buf)
        } else {
            let resolved = fsutil::resolve(ctx, Path::new(&element));
            match std::fs::read_to_string(&resolved) {
                Ok(data) => split_db_lines(&data),
                Err(e) => {
                    if user_selected {
                        // -q/--quiet: "report no error messages about reading
                        // databases" — the diagnostic is suppressed, the
                        // failure status is not.
                        if !quiet {
                            writeln!(
                                io.stderr,
                                "locate: {}",
                                tr!(
                                    ctx,
                                    "command.locate.error.database",
                                    "'{database}': {reason}",
                                    database = element,
                                    reason = fsutil::reason(&e)
                                )
                            )?;
                        }
                        // A user-selected database that cannot be read is a
                        // failure (mlocate 0.26 and plocate both exit 1), but
                        // -S only reports statistics, so it stays 0 after the
                        // diagnostic (mlocate -S -d nosuch.db is rc 0).
                        return Ok(if statistics { 0 } else { 1 });
                    }
                    break;
                }
            }
        };

        if statistics {
            let label = if element == "-" {
                "<stdin>"
            } else {
                element.as_str()
            };
            writeln!(
                io.stdout,
                "{}",
                tr!(
                    ctx,
                    "command.locate.report.database",
                    "Database: {database}",
                    database = label
                )
            )?;
            writeln!(
                io.stdout,
                "{}",
                tr!(
                    ctx,
                    "command.locate.report.entries",
                    "Entries: {entries}",
                    entries = db_lines.len()
                )
            )?;
        }

        for line in &db_lines {
            let target = if basename {
                basename_of(line)
            } else {
                line.as_str()
            };
            let matched = if patterns.is_empty() {
                true
            } else {
                let mut ok = all;
                for (idx, pat) in patterns.iter().enumerate() {
                    let m = match mode {
                        MatchMode::BasicRegexp | MatchMode::ExtendedRegexp => {
                            regexes[idx].find_at_bytes(target.as_bytes(), 0).is_some()
                        }
                        MatchMode::Pattern => {
                            if contains_metacharacter(pat) {
                                // GNU fnmatch with flags 0 (no FNM_PATHNAME, so
                                // '*' spans '/'), FNM_CASEFOLD under -i. The
                                // shared find matcher implements the gnulib
                                // bracket syntax: ranges, [!...]/[^...]
                                // negation and [:class:] names.
                                fnmatch(pat.as_bytes(), target.as_bytes(), ignore_case)
                            } else if ignore_case {
                                target
                                    .to_ascii_lowercase()
                                    .contains(&pat.to_ascii_lowercase())
                            } else {
                                target.contains(pat.as_str())
                            }
                        }
                    };
                    if m && !all {
                        ok = true;
                        break;
                    }
                    if !m && all {
                        ok = false;
                        break;
                    }
                }
                ok
            };

            if !matched {
                continue;
            }
            if existing && !fsutil::resolve(ctx, Path::new(line)).exists() {
                continue;
            }
            if non_existing && fsutil::resolve(ctx, Path::new(line)).exists() {
                continue;
            }
            accepted += 1;
            if !count && !statistics {
                output.push_str(line);
                output.push(if null_sep { '\0' } else { '\n' });
            }
            if let Some(lim) = limit {
                if accepted >= lim {
                    limit_reached = true;
                    break;
                }
            }
        }
    }

    if count {
        writeln!(io.stdout, "{accepted}")?;
    } else if !statistics {
        write!(io.stdout, "{output}")?;
    }

    if statistics || accepted > 0 {
        Ok(0)
    } else {
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = locate_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out().to_string(), io.err().to_string())
    }

    fn db(sc: &ScratchCtx, body: &str) {
        std::fs::write(sc.path("test.db"), body).unwrap();
    }

    #[test]
    fn locates_substring_glob_and_count() {
        let sc = ScratchCtx::new("locate-test");
        db(
            &sc,
            "C:/proj/src/main.rs\nC:/proj/docs/README.md\nC:/proj/tests/a.rs\n",
        );

        let (rc, out, _) = run(&sc, &["-d", "test.db", "*.rs"]);
        assert_eq!(rc, 0);
        assert!(out.contains("main.rs"));
        assert!(out.contains("a.rs"));
        assert!(!out.contains("README.md"));

        let (rc_c, out_c, _) = run(&sc, &["-d", "test.db", "-i", "-c", "readme"]);
        assert_eq!(rc_c, 0);
        assert_eq!(out_c, "1\n");
    }

    #[test]
    fn version_short_and_unreadable_database_exit_like_mlocate() {
        // Both mlocate 0.26 and plocate 1.1.19 accept `-V` as version.
        let sc = ScratchCtx::new("locate-ver");
        let (rc, out, _) = run(&sc, &["-V"]);
        assert_eq!(rc, 0);
        assert_eq!(out, LOCATE_VERSION);

        // A user-selected database that cannot be read exits 1 (was 0, a real
        // divergence from both oracles); -S still exits 0 after the
        // diagnostic because it only reports statistics.
        let (rc_m, _, err_m) = run(&sc, &["-d", "nosuch.db", "pat"]);
        assert_eq!(rc_m, 1);
        assert!(err_m.contains("locate: 'nosuch.db':"), "{err_m}");

        let (rc_s, _, _) = run(&sc, &["-S", "-d", "nosuch.db"]);
        assert_eq!(rc_s, 0);
    }

    // ---- #1937 R3-a: fnmatch '[' character classes -----------------------
    //
    // The matcher used to have arms for '*' '?' '\' and literal only, so a
    // class pattern was routed in by contains_metacharacter and then matched
    // as literal bracket text: `*[0-9]*` could only match a path containing
    // the bytes "[0-9]". GNU fnmatch (and the predecessor's wildcard_match)
    // implement classes, so these pin the range, [!...] and [^...] forms.
    // Expected values were probed with glibc fnmatch(3), flags 0.
    #[test]
    fn glob_class_range_matches_a_digit() {
        let sc = ScratchCtx::new("locate-class-range");
        db(&sc, "C:/proj/src/main.rs\nC:/proj/src/main2.rs\n");

        let (rc, out, _) = run(&sc, &["-d", "test.db", "*[0-9]*"]);
        assert_eq!(rc, 0);
        assert!(out.contains("main2.rs"), "{out}");
        assert!(!out.contains("C:/proj/src/main.rs"), "{out}");
    }

    #[test]
    fn glob_class_bang_negation() {
        let sc = ScratchCtx::new("locate-class-bang");
        db(&sc, "C:/w/main.rs\nC:/w/main2.rs\nC:/w/mainx.rs\n");

        // [!0-9] accepts any single byte outside the range — '.' included,
        // which is why main.rs matches too.
        let (rc, out, _) = run(&sc, &["-d", "test.db", "*main[!0-9]*"]);
        assert_eq!(rc, 0);
        assert!(out.contains("main.rs"), "{out}");
        assert!(out.contains("mainx.rs"), "{out}");
        assert!(!out.contains("main2.rs"), "{out}");
    }

    #[test]
    fn glob_class_caret_negation() {
        let sc = ScratchCtx::new("locate-class-caret");
        db(&sc, "C:/w/main.rs\nC:/w/main2.rs\nC:/w/mainx.rs\n");

        let (rc, out, _) = run(&sc, &["-d", "test.db", "*main[^0-9]*"]);
        assert_eq!(rc, 0);
        assert!(out.contains("mainx.rs"), "{out}");
        assert!(!out.contains("main2.rs"), "{out}");
    }

    // ---- #1937 N1: the documented option surface is accepted ------------
    #[test]
    fn documented_options_the_help_advertises_are_accepted() {
        let sc = ScratchCtx::new("locate-surface");
        db(&sc, "C:/w/a.rs\nC:/w/b.rs\nC:/w/c.rs\n");

        // -q/--quiet: accepted; it only silences database-read messages.
        let (rc, out, err) = run(&sc, &["-q", "-d", "test.db", "rs"]);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(out.lines().count(), 3);
        let (rc, out, _) = run(&sc, &["--quiet", "-c", "-d", "test.db", "rs"]);
        assert_eq!((rc, out.as_str()), (0, "3\n"));

        // -q on an unreadable database: no diagnostic, still rc 1.
        let (rc, _, err) = run(&sc, &["-q", "-d", "nosuch.db", "pat"]);
        assert_eq!(rc, 1);
        assert!(err.is_empty(), "{err}");

        // -n LIMIT is the documented -l synonym.
        let (rc, out, _) = run(&sc, &["-n", "2", "-d", "test.db", "rs"]);
        assert_eq!(rc, 0);
        assert_eq!(out.lines().count(), 2);

        // -H is the documented -P synonym (accepted no-op here).
        let (rc, _, _) = run(&sc, &["-H", "-d", "test.db", "rs"]);
        assert_eq!(rc, 0);
    }

    #[test]
    fn regex_modes_match_their_documented_dialects() {
        let sc = ScratchCtx::new("locate-regexp");
        db(&sc, "C:/w/a.rs\nC:/w/b.md\n");

        // -r REGEXP: the option argument is a basic regexp, and it is the
        // whole pattern list.
        let (rc, out, _) = run(&sc, &["-r", "a\\.rs$", "-d", "test.db"]);
        assert_eq!(rc, 0, "{out}");
        assert_eq!(out, "C:/w/a.rs\n");

        // --regexp is its long spelling.
        let (rc, out, _) = run(&sc, &["--regexp", "b\\.md$", "-d", "test.db"]);
        assert_eq!(rc, 0, "{out}");
        assert_eq!(out, "C:/w/b.md\n");

        // --regex: extended regexps, so '(' is a group operator.
        let (rc, out, _) = run(&sc, &["--regex", "-d", "test.db", "(a|b)\\.(rs|md)"]);
        assert_eq!(rc, 0, "{out}");
        assert_eq!(out.lines().count(), 2);

        // A positional operand after --regexp is mlocate's usage error.
        let (rc, _, err) = run(&sc, &["-r", "a", "-d", "test.db", "extra"]);
        assert_eq!(rc, 1);
        assert!(err.contains("not allowed with --regexp"), "{err}");
    }
}
