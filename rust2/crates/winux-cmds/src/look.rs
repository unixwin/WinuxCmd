//! `look` — util-linux look.c (2.39.3) semantics, ported for WinuxCmd 2.0 (#1488).
//!
//! Displays the lines of a sorted dictionary FILE that begin with STRING.
//! The search is a binary search followed by a short linear scan (look.c:
//! `binary_search` + `linear_search` + `print_from`), so FILE must be sorted
//! with the same `-d`/`-f` options look itself runs with.
//!
//! Contract notes (all cited against util-linux 2.39.3 misc-utils/look.c and
//! probed through `/usr/bin/look` from util-linux 2.39.3):
//!
//! * `compare()` truncates the *dictionary line* to `stringlen` bytes and
//!   `strncmp`s it against the already-normalized key. A line matches when
//!   the truncated comparison is EQUAL, so `-d`/`-f` normalisation applies to
//!   the FILE side only — the key is normalized once in `look()` and the
//!   terminator is applied to the key there too, not to the line.
//! * With `-d`, ignored characters are DELETED (they are not folded to
//!   blanks). `look -d 'ab c'` does therefore not match `ab c`; `look -d ab`
//!   matches `abc`, `ab c` and `ab-c` alike (probed).
//! * `-t` keeps the key up to and INCLUDING the terminator (`*++p = '\0'`),
//!   so `look -t : 'ab:2'` and `look -t : 'ab:zzz'` both print `ab:1`/`ab:2`.
//! * `\r` is an ordinary byte: it is neither a line separator nor stripped,
//!   so a CRLF dictionary line is printed with its `\r` intact (probed).
//! * `-t` takes only the FIRST byte of its argument (`termchar = *optarg`);
//!   util-linux 2.39.3 performs no validation, so `-t :x` behaves as `-t :`.
//! * getopt_long and the GNU permutation apply: options may follow operands,
//!   unambiguous long prefixes (`--alpa`) resolve, `--help`/`--version`
//!   short-circuit at the point they are seen.
//! * Zero or more than two operands is `look: bad usage` + `Try 'look
//!   --help'`, exit 1. Exactly one operand turns `-d` and `-f` on by default
//!   and reads WORDLIST (or the compiled-in dictionary path).
//! * An empty dictionary is `look: FILE: Invalid argument` (r_assert of the
//!   zero-size mmap), exit 1 — reported before the search runs.
//! * Exit status: 0 when at least one line was printed, 1 when none was.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use winux_core::tr;
use winux_core::{usage_error, CmdResult, Ctx, Io};

/// Compiled-in dictionary (util-linux pathnames.h `_PATH_WORDS`). Windows has
/// no such file; the port keeps the name so WORDLIST-less invocations report
/// the same missing path.
const PATH_WORDS: &str = "/usr/share/dict/words";

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('a'),
        long: "alternative",
        takes_value: false,
    },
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
        short: Some('t'),
        long: "terminate",
        takes_value: true,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
    OptSpec {
        short: Some('h'),
        long: "help",
        takes_value: false,
    },
];

// `--help` body verbatim from `env look --help` under WSL util-linux 2.39.3.
const LOOK_HELP_BODY: &str = r#"
Usage:
 look [options] <string> [<file>...]

Display lines beginning with a specified string.

Options:
 -a, --alternative        use the alternative dictionary
 -d, --alphanum           compare only blanks and alphanumeric characters
 -f, --ignore-case        ignore case differences when comparing
 -t, --terminate <char>   define the string-termination character

 -h, --help               display this help
 -V, --version            display version

For more details see look(1).
"#;

const LOOK_VERSION: &str = "look from util-linux 2.39.3\n";

/// `-d` filter of `look()`: alphanumerics and blanks survive, everything
/// else is DELETED (look.c drops ignored bytes rather than folding them).
fn normalize_drop(s: &[u8]) -> Vec<u8> {
    s.iter()
        .copied()
        .filter(|&b| b.is_ascii_alphanumeric() || b == b' ' || b == b'\t')
        .collect()
}

/// ASCII case fold, used for `-f` on both the key and the compared prefix.
fn fold_byte(b: u8) -> u8 {
    b.to_ascii_lowercase()
}

/// One line of the dictionary as the C side sees it: a byte range that stops
/// at (not before) the next `\n`. A final line without a terminator is still
/// a line (look.c bounds the scan with `back`, not with `\n`), and its `raw`
/// slice is what `print_from` copies out verbatim.
struct Line<'a> {
    raw: &'a [u8],
    /// True when the line was newline-terminated in the file; the final
    /// unterminated line is printed without an added `\n`.
    terminated: bool,
}

fn lines(data: &[u8]) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < data.len() {
        match data[start..].iter().position(|&b| b == b'\n') {
            Some(rel) => {
                out.push(Line {
                    raw: &data[start..start + rel],
                    terminated: true,
                });
                start += rel + 1;
            }
            None => {
                out.push(Line {
                    raw: &data[start..],
                    terminated: false,
                });
                break;
            }
        }
    }
    out
}

/// look.c `compare()`: compare at most `key.len()` normalized bytes of the
/// line against the key. `Equal` therefore means "the line begins with the
/// key" under the active `-d`/`-f` view of the line. A buffer is reused
/// across the search so a large dictionary does not allocate per probe.
fn compare_line_into(
    buf: &mut Vec<u8>,
    line: &[u8],
    key: &[u8],
    dflag: bool,
    fflag: bool,
) -> std::cmp::Ordering {
    buf.clear();
    for &b in line {
        if buf.len() == key.len() {
            break;
        }
        if dflag && !(b.is_ascii_alphanumeric() || b == b' ' || b == b'\t') {
            continue;
        }
        buf.push(if fflag { fold_byte(b) } else { b });
    }
    buf.as_slice().cmp(key)
}

/// look.c `binary_search`: leave `lo` at a line at or before the first match.
fn binary_search(ls: &[Line<'_>], key: &[u8], dflag: bool, fflag: bool) -> usize {
    let mut buf = Vec::with_capacity(key.len());
    let mut lo = 0usize;
    let mut hi = ls.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if compare_line_into(&mut buf, ls[mid].raw, key, dflag, fflag) == std::cmp::Ordering::Less {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// True when `operand` names an existing directory. look.c maps the whole
/// file, so this is the ENODEV case described at the read site above.
fn is_directory_operand(ctx: &Ctx, operand: &str) -> bool {
    // A trailing slash never resolves to a regular file on Linux either
    // (ENOTDIR), and must not be classified as "No such device".
    if operand.is_empty() || operand.ends_with('/') {
        return false;
    }
    std::fs::metadata(crate::fsutil::resolve(ctx, operand))
        .map(|m| m.is_dir())
        .unwrap_or(false)
}

pub fn look_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("look", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };

    // getopt order: the first `--help`/`--version` encountered wins, even
    // when further options or operands follow (util-linux permutes).
    if let Some(which) = p
        .order
        .iter()
        .find(|o| o.as_str() == argopt::HELP || o.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            argopt::HELP => {
                write!(io.stdout, "{LOOK_HELP_BODY}")?;
                0
            }
            _ => {
                write!(io.stdout, "{LOOK_VERSION}")?;
                0
            }
        });
    }

    let mut dflag = p.has("alphanum");
    let mut fflag = p.has("ignore-case");
    let _alternative = p.has("alternative");
    let termchar = p
        .value_of("terminate")
        .and_then(|v| v.as_bytes().first().copied())
        .filter(|&b| b != 0);

    // look.c `main()` operand switch. One operand turns -d/-f on by default
    // and selects the dictionary through WORDLIST.
    let (key_raw, file) = match p.positionals.len() {
        2 => (
            p.positionals[0].to_string_lossy().into_owned(),
            p.positionals[1].to_string_lossy().into_owned(),
        ),
        1 => {
            dflag = true;
            fflag = true;
            let file = ctx
                .env
                .get("WORDLIST")
                .map(std::path::PathBuf::from)
                // getenv() && !access(file, R_OK): an unreadable WORDLIST
                // silently falls back to the compiled-in path.
                .filter(|p| std::fs::File::open(p).is_ok())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| PATH_WORDS.to_string());
            (p.positionals[0].to_string_lossy().into_owned(), file)
        }
        _ => {
            let msg = tr!(ctx, "command.look.error.bad_usage", "bad usage");
            let _ = usage_error(ctx, io, "look", &msg);
            return Ok(1);
        }
    };
    // -a only swaps the dictionary path (PATH_WORDS_ALT), which does not
    // exist on Windows; the flag is accepted and has no other effect.

    // look.c: `if (termchar != '\0' && (p = strchr(string, termchar))) *++p = 0`
    // — the key keeps the terminator and stops right after it.
    let mut key = key_raw.into_bytes();
    if let Some(term) = termchar {
        if let Some(pos) = key.iter().position(|&b| b == term) {
            key.truncate(pos + 1);
        }
    }

    // Reformat the key once, exactly as look() does before comparing.
    if dflag {
        key = normalize_drop(&key);
    }
    if fflag {
        key.iter_mut().for_each(|b| *b = fold_byte(*b));
    }

    let data = match crate::fsutil::read_operand_all(ctx, &file) {
        Ok(b) => b,
        Err(e) => {
            // look.c reports `err(EXIT_FAILURE, "%s", file)` for whichever of
            // open(2)/fstat(2)/mmap(2) failed. A directory operand OPENS fine
            // on Linux and only dies at `mmap(PROT_READ, MAP_SHARED)` with
            // ENODEV, so util-linux 2.39.3 prints "No such device" — not the
            // EISDIR that the read(2)-based ports (cat, tac) report for the
            // same operand. Probed: `look a adir` -> "look: adir: No such
            // device", rc 1, while `cat adir` says "Is a directory".
            let reason = if is_directory_operand(ctx, &file) {
                tr!(ctx, "command.look.error.no_such_device", "No such device")
            } else {
                crate::fsutil::gnu_open_reason(ctx, &file, &e, false)
            };
            writeln!(io.stderr, "look: {file}: {reason}")?;
            return Ok(1);
        }
    };

    // mmap() of a zero-size file fails with EINVAL, and look.c reports it
    // before any search: `look: FILE: Invalid argument`.
    if data.is_empty() {
        let msg = tr!(
            ctx,
            "command.look.error.invalid_argument",
            "Invalid argument"
        );
        writeln!(io.stderr, "look: {file}: {msg}")?;
        return Ok(1);
    }

    let ls = lines(&data);
    let start = binary_search(&ls, &key, dflag, fflag);

    let mut printed = 0usize;
    let mut buf = Vec::with_capacity(key.len());
    for line in &ls[start..] {
        match compare_line_into(&mut buf, line.raw, &key, dflag, fflag) {
            std::cmp::Ordering::Equal => {}
            // look.c `linear_search`: anything ordered after the first
            // non-matching line means the key is absent.
            _ => break,
        }
        // print_from copies the raw line through its `\n` inclusive; a final
        // line without one is printed as-is (`\r` is an ordinary byte).
        io.stdout.write_all(line.raw)?;
        if line.terminated {
            io.stdout.write_all(b"\n")?;
        }
        printed += 1;
    }
    io.stdout.flush()?;

    Ok(if printed > 0 { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(args: &[&str], dict: Option<&[u8]>) -> (u32, String, String, ScratchCtx) {
        let sc = ScratchCtx::new("look");
        let cmd: Vec<OsString> = match dict {
            Some(bytes) => {
                std::fs::write(sc.path("dict"), bytes).unwrap();
                args.iter()
                    .map(|a| {
                        if *a == "@DICT@" {
                            OsString::from(sc.path("dict").to_string_lossy().into_owned())
                        } else {
                            OsString::from(a)
                        }
                    })
                    .collect()
            }
            None => args.iter().map(OsString::from).collect(),
        };
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let r = look_cmd(&cmd, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err(), sc)
    }

    #[test]
    fn binary_search_and_flags() {
        let (r, out, _, _) = run(
            &["-f", "cha", "@DICT@"],
            Some(b"alpha\nbravo\nCharlie\ndelta\n"),
        );
        assert_eq!((r, out.as_str()), (0, "Charlie\n"));
        let (r, out, _, _) = run(&["delt", "@DICT@"], Some(b"alpha\nbravo\ncharlie\ndelta\n"));
        assert_eq!((r, out.as_str()), (0, "delta\n"));
        let (r, out, _, _) = run(&["zzz", "@DICT@"], Some(b"alpha\nbravo\n"));
        assert_eq!((r, out.as_str()), (1, ""));
    }

    #[test]
    fn alphanum_deletes_rather_than_folds() {
        // Probed util-linux 2.39.3: `-d ab` matches abc/ab c/ab-c; a spaced key
        // does not, because the line side drops the blank and the key keeps it.
        let dict = b"abc\nab c\nab-c\n";
        let (r, out, _, _) = run(&["-d", "ab", "@DICT@"], Some(dict));
        assert_eq!((r, out.as_str()), (0, "abc\nab c\nab-c\n"));
        let (r, out, _, _) = run(&["-d", "ab c", "@DICT@"], Some(dict));
        assert_eq!((r, out.as_str()), (1, ""));
        let (r, out, _, _) = run(&["-d", "a-b", "@DICT@"], Some(b"a-b\na1\nab\n"));
        assert_eq!((r, out.as_str()), (0, "ab\n"));
    }

    #[test]
    fn terminate_truncates_the_key_keeping_the_char() {
        let dict = b"ab:1\nab:2\nabc:9\n";
        for key in ["ab:2", "ab:zzz", "ab:"] {
            let (r, out, _, _) = run(&["-t", ":", key, "@DICT@"], Some(dict));
            assert_eq!((r, out.as_str()), (0, "ab:1\nab:2\n"), "key {key}");
        }
        // No terminator in the key: every `ab*` line matches.
        let (r, out, _, _) = run(&["-t", ":", "ab", "@DICT@"], Some(dict));
        assert_eq!((r, out.as_str()), (0, "ab:1\nab:2\nabc:9\n"));
        // Only the first byte of the argument is the terminator (no
        // validation in 2.39.3).
        let (r, out, _, _) = run(&["-t", ":x", "ab", "@DICT@"], Some(dict));
        assert_eq!((r, out.as_str()), (0, "ab:1\nab:2\nabc:9\n"));
    }

    #[test]
    fn cr_is_an_ordinary_byte() {
        // Probed: `look al cr.txt` on "alpha\r\n" prints "alpha\r\n".
        let (r, out, _, _) = run(&["al", "@DICT@"], Some(b"alpha\r\nbravo\r\n"));
        assert_eq!(r, 0);
        assert_eq!(out.as_bytes(), b"alpha\r\n");
    }

    #[test]
    fn final_line_without_newline_is_printed_verbatim() {
        let (r, out, _, _) = run(&["bra", "@DICT@"], Some(b"alpha\nbravo"));
        assert_eq!((r, out.as_str()), (0, "bravo"));
    }

    #[test]
    fn empty_dictionary_is_invalid_argument() {
        // Probed: `look a empty` -> "look: empty: Invalid argument", rc 1.
        let (r, out, err, _) = run(&["a", "@DICT@"], Some(b""));
        assert_eq!((r, out.as_str()), (1, ""));
        assert!(err.contains("look: "), "{err}");
        assert!(err.contains("Invalid argument"), "{err}");
    }

    #[test]
    fn missing_file_reports_gnu_reason() {
        let (r, out, err, _) = run(&["a", "no_such_dict"], None);
        assert_eq!((r, out.as_str()), (1, ""));
        assert!(err.contains("look: no_such_dict: "), "{err}");
    }

    #[test]
    fn usage_errors() {
        let (r, _, err, _) = run(&[], None);
        assert_eq!(r, 1);
        assert!(err.contains("look: bad usage"), "{err}");
        assert!(
            err.contains("Try 'look --help' for more information."),
            "{err}"
        );

        let (r, _, err, _) = run(&["a", "b", "c"], None);
        assert_eq!(r, 1);
        assert!(err.contains("look: bad usage"), "{err}");

        let (r, _, err, _) = run(&["-q", "a", "@DICT@"], Some(b"a\n"));
        assert_eq!(r, 1);
        assert!(err.contains("invalid option -- 'q'"), "{err}");
    }

    #[test]
    fn help_version_surface() {
        let (r, out, err, _) = run(&["--help"], None);
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert_eq!(out, LOOK_HELP_BODY);
        let (r, out, _, _) = run(&["-h"], None);
        assert_eq!((r, out.as_str()), (0, LOOK_HELP_BODY));
        let (r, out, _, _) = run(&["--version"], None);
        assert_eq!((r, out.as_str()), (0, LOOK_VERSION));
        let (r, out, _, _) = run(&["-V"], None);
        assert_eq!((r, out.as_str()), (0, LOOK_VERSION));
        // getopt permutes and short-circuits at the option.
        let (r, out, _, _) = run(&["-V", "extra"], None);
        assert_eq!((r, out.as_str()), (0, LOOK_VERSION));
        // getopt_long: `--alpa` shares no registered prefix (probed:
        // "unrecognized option"), `--alph` resolves to --alphanum and `--al`
        // is ambiguous between --alternative and --alphanum.
        let (r, out, _, _) = run(&["--alph", "a", "@DICT@"], Some(b"a\n"));
        assert_eq!((r, out.as_str()), (0, "a\n"));
        let (r, out, err, _) = run(&["--alpa", "a", "@DICT@"], Some(b"a\n"));
        assert_eq!((r, out.as_str()), (1, ""));
        assert!(err.contains("unrecognized option '--alpa'"), "{err}");
        let (r, _, err, _) = run(&["--al", "a", "@DICT@"], Some(b"a\n"));
        assert_eq!(r, 1);
        assert!(err.contains("is ambiguous"), "{err}");
    }

    #[test]
    fn directory_dictionary_is_no_such_device() {
        // look.c maps the dictionary, so a directory dies at mmap(2) with
        // ENODEV rather than at read(2) with EISDIR. Probed util-linux
        // 2.39.3: `look a adir` -> "look: adir: No such device", rc 1
        // (`cat adir` on the same operand says "Is a directory").
        let sc = ScratchCtx::new("look-dir");
        std::fs::create_dir(sc.path("adir")).unwrap();
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let args = vec![
            OsString::from("a"),
            OsString::from(sc.path("adir").to_string_lossy().into_owned()),
        ];
        assert_eq!(look_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
        assert_eq!(io.out(), "");
        assert!(io.err().contains("No such device"), "{}", io.err());
        assert!(!io.err().contains("Is a directory"), "{}", io.err());
    }

    #[test]
    fn wordlist_env_is_used_for_single_operand() {
        // Probed: WORDLIST=... look ap -> the env dictionary, -d/-f on.
        let mut sc = ScratchCtx::new("look-env");
        std::fs::write(sc.path("words"), "apple\napricot\nbanana\n").unwrap();
        sc.env.set("WORDLIST", &sc.path("words").to_string_lossy());
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let args = vec![OsString::from("ap")];
        assert_eq!(look_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.out(), "apple\napricot\n");
    }
}
