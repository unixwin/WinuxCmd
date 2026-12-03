//! `tzset` — Cygwin/MSYS2 `tzset` semantics (winsup/utils/tzset.c), ported
//! for WinuxCmd 2.0 (#1488) and brought to the oracle in #2010.
//!
//! Oracle: MSYS2 `tzset.exe` 3.6.3 (the Git-for-Windows build), probed
//! byte-for-byte for every face below; its `main` was disassembled to pin
//! the lookup order and the Win32 calls.
//!
//! * Options go through Cygwin's BSD `getopt_long` (optstring "hV", long
//!   options `help`/`version`): GNU-style permutation (stopped at the first
//!   operand when `POSIXLY_CORRECT` is set), unique-prefix abbreviations,
//!   `--` ends the options. `-h`/`--help` writes the usage to stdout (rc 0),
//!   `-V`/`--version` the version block (rc 0); whichever comes first in
//!   argv order wins and nothing after it is examined.
//! * getopt diagnostics are the BSD spellings (`tzset: unknown option -- x`,
//!   `option doesn't take an argument -- vers`, `ambiguous option -- `)
//!   followed by "Try `tzset --help' for more information.", rc 1.
//! * Any operand is a usage error: the full usage text on stderr, rc 1. (The
//!   1.x body accepted eleven zone names and echoed `TZ=<zone>`.)
//! * Without operands the IANA zone of the current Windows time zone is
//!   printed bare — no `TZ=` prefix, the documented use is
//!   `export TZ=$(tzset)`. `TimeZoneKeyName` of
//!   `GetDynamicTimeZoneInformation` is looked up in the CLDR table
//!   ([`tzmap`]), preferring the row of the user's country
//!   (`GetUserGeoID(GEOCLASS_NATION)` + `GetGeoInfoW(GEO_ISO2)`, else
//!   `LOCALE_SISO3166CTRYNAME` of the user default locale) over the
//!   territory-neutral default row; both comparisons are case-insensitive
//!   (`wcscasecmp`). A key the table lacks is `tzset: can't find matching
//!   POSIX timezone for Windows timezone "KEY"`, rc 1; a failing
//!   `GetDynamicTimeZoneInformation` is a silent rc 1.

use std::ffi::OsString;
use std::io::Write;

use winux_core::{tr, CmdResult, Ctx, Io};

mod tzmap;

/// Cygwin `usage()`: the format string ends in "\n\n", so the text closes
/// with an empty line (stdout for -h/--help, stderr for an operand).
const TZSET_HELP: &str = "\
Usage: tzset [OPTION]

Print POSIX-compatible timezone ID from current Windows timezone setting

Options:
  -h, --help               output usage information and exit.
  -V, --version            output version information and exit.

Use tzset to set your TZ variable. In POSIX-compatible shells like bash,
dash, mksh, or zsh:

      export TZ=$(tzset)

In csh-compatible shells like tcsh:

      setenv TZ `tzset`

";

// `tzset` is a Cygwin utility, not a GNU coreutils program, so it must not
// borrow `gnuhelp::coreutils_version` (that would claim it ships in
// coreutils 9.4). Cygwin's `print_version` takes the DLL version and the
// build year; these are the probed MSYS2 3.6.3 bytes (built 2025).
const TZSET_VERSION: &str = "\
tzset (cygwin) 3.6.3\n\
POSIX-timezone generator\n\
Copyright (C) 2012 - 2025 Cygwin Authors\n\
This is free software; see the source for copying conditions.  There is NO\n\
warranty; not even for MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.\n";

/// The Windows facts the zone answer is computed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneFacts {
    /// `DYNAMIC_TIME_ZONE_INFORMATION.TimeZoneKeyName`, e.g.
    /// `China Standard Time`.
    pub key: String,
    /// The user's ISO 3166 alpha-2 country (`CN`); empty when Windows
    /// reports none.
    pub country: String,
}

/// Cygwin's long option table: `{"help", no_argument, NULL, 'h'}` and
/// `{"version", no_argument, NULL, 'V'}`.
const LONG_OPTIONS: [(&str, char); 2] = [("help", 'h'), ("version", 'V')];

/// A BSD `getopt_long` diagnostic (the text after `tzset: `).
#[derive(Debug, PartialEq, Eq)]
enum GetoptError {
    /// `unknown option -- %c` / `unknown option -- %s` (the whole token
    /// after `--`, `=value` included).
    Unknown(String),
    /// `option doesn't take an argument -- %.*s` (the name as typed).
    NoArgument(String),
    /// `ambiguous option -- %.*s`.
    Ambiguous(String),
}

/// Outcome of the `getopt_long` loop in Cygwin's `main`.
#[derive(Debug, PartialEq, Eq)]
enum Scan {
    Help,
    Version,
    Error(GetoptError),
    /// Options are exhausted; `operands` is `optind < argc`.
    Done {
        operands: bool,
    },
}

/// One long option token (without its leading `--`) the way BSD
/// `parse_long_options` resolves it: an exact name wins, otherwise a unique
/// prefix; two prefix candidates with different values are ambiguous (only
/// the empty name — `--=x` — can reach that with this table).
fn match_long(token: &str) -> Result<char, GetoptError> {
    let (name, has_value) = match token.find('=') {
        Some(eq) => (&token[..eq], true),
        None => (token, false),
    };
    let mut found = None;
    let mut ambiguous = false;
    for (long, val) in LONG_OPTIONS {
        if !long.starts_with(name) {
            continue;
        }
        if long.len() == name.len() {
            found = Some(val);
            ambiguous = false;
            break;
        }
        if found.is_none() {
            found = Some(val);
        } else {
            ambiguous = true;
        }
    }
    if ambiguous {
        return Err(GetoptError::Ambiguous(name.to_string()));
    }
    match found {
        None => Err(GetoptError::Unknown(token.to_string())),
        Some(_) if has_value => Err(GetoptError::NoArgument(name.to_string())),
        Some(val) => Ok(val),
    }
}

/// The option loop. Every option tzset knows terminates the program and
/// every other one is an error, so the first option token in argv order
/// (after permutation) decides; a short cluster is decided by its first
/// character for the same reason.
fn scan(args: &[OsString], posixly_correct: bool) -> Scan {
    let mut operands = false;
    for (i, arg) in args.iter().enumerate() {
        let arg = arg.to_string_lossy();
        if arg == "--" {
            return Scan::Done {
                operands: operands || i + 1 < args.len(),
            };
        }
        let Some(body) = arg.strip_prefix('-').filter(|b| !b.is_empty()) else {
            // A non-option, `-` included: permuted past, or the end of the
            // options under POSIXLY_CORRECT.
            if posixly_correct {
                return Scan::Done { operands: true };
            }
            operands = true;
            continue;
        };
        let opt = match body.strip_prefix('-') {
            Some(long) => match match_long(long) {
                Ok(val) => val,
                Err(e) => return Scan::Error(e),
            },
            None => {
                // `body` is non-empty; its first character decides.
                let c = body.chars().next().unwrap_or_default();
                if c != 'h' && c != 'V' {
                    return Scan::Error(GetoptError::Unknown(c.to_string()));
                }
                c
            }
        };
        return if opt == 'h' {
            Scan::Help
        } else {
            Scan::Version
        };
    }
    Scan::Done { operands }
}

/// Cygwin's `tzmap` scan: the first row of a key is its territory-neutral
/// default; a later row of the same key whose territory is the user's
/// country replaces it.
fn lookup(key: &str, country: &str) -> Option<&'static str> {
    let mut default = None;
    for &(win_key, territory, zone) in tzmap::TZMAP {
        if win_key.eq_ignore_ascii_case(key) {
            if territory.eq_ignore_ascii_case(country) {
                return Some(zone);
            }
            default = default.or(Some(zone));
        } else if default.is_some() {
            break;
        }
    }
    default
}

pub fn tzset_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    tzset_with_facts(args, io, ctx, &host_zone_facts)
}

/// [`tzset_cmd`] with the Windows time zone facts injected; `facts` is only
/// consulted once the options and operands have been accepted.
pub fn tzset_with_facts(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    facts: &dyn Fn() -> Option<ZoneFacts>,
) -> CmdResult {
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    match scan(args, posixly_correct) {
        Scan::Help => {
            io.stdout.write_all(TZSET_HELP.as_bytes())?;
            return Ok(0);
        }
        Scan::Version => {
            io.stdout.write_all(TZSET_VERSION.as_bytes())?;
            return Ok(0);
        }
        Scan::Error(e) => {
            let msg = match e {
                GetoptError::Unknown(option) => tr!(
                    ctx,
                    "command.tzset.error.unknown_option",
                    "unknown option -- {option}",
                    option = option
                ),
                GetoptError::NoArgument(option) => tr!(
                    ctx,
                    "command.tzset.error.option_no_argument",
                    "option doesn't take an argument -- {option}",
                    option = option
                ),
                GetoptError::Ambiguous(option) => tr!(
                    ctx,
                    "command.tzset.error.ambiguous_option",
                    "ambiguous option -- {option}",
                    option = option
                ),
            };
            writeln!(io.stderr, "tzset: {msg}")?;
            let hint = tr!(
                ctx,
                "command.tzset.try_help",
                "Try `{prog} --help' for more information.",
                prog = "tzset"
            );
            writeln!(io.stderr, "{hint}")?;
            return Ok(1);
        }
        Scan::Done { operands: true } => {
            io.stderr.write_all(TZSET_HELP.as_bytes())?;
            return Ok(1);
        }
        Scan::Done { operands: false } => {}
    }

    let Some(facts) = facts() else {
        return Ok(1);
    };
    match lookup(&facts.key, &facts.country) {
        Some(zone) => {
            writeln!(io.stdout, "{zone}")?;
            Ok(0)
        }
        None => {
            let msg = tr!(
                ctx,
                "command.tzset.error.no_posix_zone",
                "can't find matching POSIX timezone for Windows timezone \"{zone}\"",
                zone = facts.key
            );
            writeln!(io.stderr, "tzset: {msg}")?;
            Ok(1)
        }
    }
}

#[cfg(windows)]
fn host_zone_facts() -> Option<ZoneFacts> {
    #[repr(C)]
    struct SystemTime {
        _fields: [u16; 8],
    }
    /// DYNAMIC_TIME_ZONE_INFORMATION; only the key name is read.
    #[repr(C)]
    struct DynamicTimeZoneInformation {
        _bias: i32,
        _standard_name: [u16; 32],
        _standard_date: SystemTime,
        _standard_bias: i32,
        _daylight_name: [u16; 32],
        _daylight_date: SystemTime,
        _daylight_bias: i32,
        time_zone_key_name: [u16; 128],
        _dynamic_daylight_time_disabled: u8,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDynamicTimeZoneInformation(info: *mut DynamicTimeZoneInformation) -> u32;
        fn GetUserGeoID(geo_class: u32) -> i32;
        fn GetGeoInfoW(location: i32, geo_type: u32, data: *mut u16, cch: i32, lang: u16) -> i32;
        fn GetLocaleInfoW(locale: u32, lc_type: u32, data: *mut u16, cch: i32) -> i32;
    }
    const TIME_ZONE_ID_INVALID: u32 = 0xFFFF_FFFF;
    const GEOCLASS_NATION: u32 = 16;
    const GEOID_NOT_AVAILABLE: i32 = -1;
    const GEO_ISO2: u32 = 4;
    const LOCALE_USER_DEFAULT: u32 = 0x0400;
    const LOCALE_SISO3166CTRYNAME: u32 = 0x005A;

    fn utf16_z(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    let mut tz = DynamicTimeZoneInformation {
        _bias: 0,
        _standard_name: [0; 32],
        _standard_date: SystemTime { _fields: [0; 8] },
        _standard_bias: 0,
        _daylight_name: [0; 32],
        _daylight_date: SystemTime { _fields: [0; 8] },
        _daylight_bias: 0,
        time_zone_key_name: [0; 128],
        _dynamic_daylight_time_disabled: 0,
    };
    // SAFETY: `tz` is a correctly laid out, writable
    // DYNAMIC_TIME_ZONE_INFORMATION for the duration of the call.
    if unsafe { GetDynamicTimeZoneInformation(&mut tz) } == TIME_ZONE_ID_INVALID {
        return None;
    }

    let mut country = [0u16; 10];
    let cch = country.len() as i32;
    // SAFETY: plain value calls; `country` holds `cch` writable UTF-16
    // units and both APIs NUL-terminate within that size.
    unsafe {
        let geo = GetUserGeoID(GEOCLASS_NATION);
        if geo != GEOID_NOT_AVAILABLE {
            GetGeoInfoW(geo, GEO_ISO2, country.as_mut_ptr(), cch, 0);
        }
        if country[0] == 0 {
            GetLocaleInfoW(
                LOCALE_USER_DEFAULT,
                LOCALE_SISO3166CTRYNAME,
                country.as_mut_ptr(),
                cch,
            );
        }
    }
    Some(ZoneFacts {
        key: utf16_z(&tz.time_zone_key_name),
        country: utf16_z(&country),
    })
}

#[cfg(not(windows))]
fn host_zone_facts() -> Option<ZoneFacts> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn facts(key: &str, country: &str) -> Option<ZoneFacts> {
        Some(ZoneFacts {
            key: key.to_string(),
            country: country.to_string(),
        })
    }

    fn run_with(
        sc: &ScratchCtx,
        args: &[&str],
        probe: &dyn Fn() -> Option<ZoneFacts>,
    ) -> (u32, String, String) {
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = tzset_with_facts(&os_args, &mut io.split(), &ctx, probe).unwrap();
        (rc, io.out(), io.err())
    }

    /// Options and operands must be judged before the zone probe runs.
    fn run(args: &[&str]) -> (u32, String, String) {
        let sc = ScratchCtx::new("tzset-test");
        run_with(&sc, args, &|| panic!("zone probe reached for {args:?}"))
    }

    fn run_zone(key: &str, country: &str) -> (u32, String, String) {
        let sc = ScratchCtx::new("tzset-zone");
        run_with(&sc, &[], &|| facts(key, country))
    }

    const TRY: &str = "Try `tzset --help' for more information.\n";

    #[test]
    fn operands_are_a_usage_error_on_stderr() {
        // #2010 (e)/(g): the oracle rejects every operand, known zone names
        // included, with the full usage text on stderr and rc 1.
        for args in [
            &["UTC"][..],
            &["Asia/Shanghai"],
            &["Invalid/Zone"],
            &["-"],
            &[""],
            &["--", "x"],
            &["a", "b"],
        ] {
            let (rc, out, err) = run(args);
            assert_eq!((rc, out.as_str()), (1, ""), "{args:?}");
            assert_eq!(err, TZSET_HELP, "{args:?}");
        }
    }

    #[test]
    fn help_is_the_cygwin_usage_with_its_trailing_empty_line() {
        // #2010 (d): Cygwin's usage format ends in "\n\n".
        assert!(TZSET_HELP.ends_with("      setenv TZ `tzset`\n\n"));
        for flag in ["-h", "--help", "--hel", "--h"] {
            let (rc, out, err) = run(&[flag]);
            assert_eq!((rc, err.as_str()), (0, ""), "{flag}");
            assert_eq!(out, TZSET_HELP, "{flag}");
        }
    }

    #[test]
    fn version_is_cygwin_shaped() {
        // tzset is a Cygwin utility: `--version` must not impersonate a GNU
        // coreutils program.
        for flag in ["-V", "--version", "--v", "--vers"] {
            let (rc, out, err) = run(&[flag]);
            assert_eq!((rc, err.as_str()), (0, ""), "{flag}");
            assert_eq!(out, TZSET_VERSION, "{flag}");
        }
        assert!(TZSET_VERSION.starts_with("tzset (cygwin) 3.6.3\n"));
        assert!(!TZSET_VERSION.contains("GNU coreutils"));
    }

    #[test]
    fn getopt_diagnostics_are_the_bsd_spellings() {
        for (args, msg) in [
            (&["-x"][..], "unknown option -- x"),
            (&["-:"], "unknown option -- :"),
            (&["--bogus"], "unknown option -- bogus"),
            (&["--bogus=1"], "unknown option -- bogus=1"),
            (&["--vers=x"], "option doesn't take an argument -- vers"),
            (&["--help="], "option doesn't take an argument -- help"),
            (&["--=x"], "ambiguous option -- "),
        ] {
            let (rc, out, err) = run(args);
            assert_eq!((rc, out.as_str()), (1, ""), "{args:?}");
            assert_eq!(err, format!("tzset: {msg}\n{TRY}"), "{args:?}");
        }
    }

    #[test]
    fn the_first_option_in_argv_order_decides() {
        let (rc, out, _) = run(&["-hx"]);
        assert_eq!((rc, out.as_str()), (0, TZSET_HELP));
        let (rc, _, err) = run(&["-xh"]);
        assert_eq!((rc, err), (1, format!("tzset: unknown option -- x\n{TRY}")));
        let (rc, out, _) = run(&["-Vh"]);
        assert_eq!((rc, out.as_str()), (0, TZSET_VERSION));
        let (rc, out, _) = run(&["-h", "foo"]);
        assert_eq!((rc, out.as_str()), (0, TZSET_HELP));
        // GNU-style permutation: options after an operand still count.
        let (rc, out, _) = run(&["foo", "-V"]);
        assert_eq!((rc, out.as_str()), (0, TZSET_VERSION));
        let (rc, _, err) = run(&["foo", "--bogus"]);
        assert_eq!(
            (rc, err),
            (1, format!("tzset: unknown option -- bogus\n{TRY}"))
        );
        // `--` ends the options: what follows is an operand.
        let (rc, _, err) = run(&["--", "-V"]);
        assert_eq!((rc, err.as_str()), (1, TZSET_HELP));
    }

    #[test]
    fn posixly_correct_stops_at_the_first_operand() {
        let mut sc = ScratchCtx::new("tzset-posix");
        sc.env.set("POSIXLY_CORRECT", "1");
        let (rc, out, err) = run_with(&sc, &["foo", "-V"], &|| panic!("probe"));
        assert_eq!((rc, out.as_str(), err.as_str()), (1, "", TZSET_HELP));
        let (rc, out, _) = run_with(&sc, &["-V", "foo"], &|| panic!("probe"));
        assert_eq!((rc, out.as_str()), (0, TZSET_VERSION));
    }

    #[test]
    fn no_operand_prints_the_bare_iana_zone() {
        // #2010 (f): no `TZ=` prefix (`export TZ=$(tzset)` must not produce
        // `TZ=TZ=...`), and the CLDR name (`Etc/UTC`, not `UTC`).
        assert_eq!(
            run_zone("UTC", "CN"),
            (0, "Etc/UTC\n".into(), String::new())
        );
        assert_eq!(run_zone("UTC", "ZZ").1, "Etc/UTC\n");
        assert_eq!(run_zone("China Standard Time", "CN").1, "Asia/Shanghai\n");
    }

    #[test]
    fn dashdash_alone_reaches_the_zone_probe() {
        let sc = ScratchCtx::new("tzset-dd");
        let (rc, out, err) = run_with(&sc, &["--"], &|| facts("UTC", ""));
        assert_eq!((rc, out.as_str(), err.as_str()), (0, "Etc/UTC\n", ""));
    }

    #[test]
    fn the_users_country_selects_the_territory_row() {
        for (key, country, zone) in [
            ("China Standard Time", "HK", "Asia/Hong_Kong"),
            ("China Standard Time", "MO", "Asia/Macau"),
            // No row for the country: the territory-neutral default.
            ("China Standard Time", "US", "Asia/Shanghai"),
            ("China Standard Time", "", "Asia/Shanghai"),
            ("W. Europe Standard Time", "CH", "Europe/Zurich"),
            ("W. Europe Standard Time", "FR", "Europe/Berlin"),
            ("Pacific Standard Time", "CA", "America/Vancouver"),
            ("Eastern Standard Time", "CA", "America/Toronto"),
            ("GMT Standard Time", "IE", "Europe/Dublin"),
            ("Dateline Standard Time", "", "Etc/GMT+12"),
            // wcscasecmp on both the key and the country.
            ("china standard time", "hk", "Asia/Hong_Kong"),
        ] {
            assert_eq!(
                run_zone(key, country),
                (0, format!("{zone}\n"), String::new()),
                "{key}/{country}"
            );
        }
    }

    #[test]
    fn an_unmapped_key_is_reported() {
        let (rc, out, err) = run_zone("Mars Standard Time", "US");
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(
            err,
            "tzset: can't find matching POSIX timezone for Windows timezone \
             \"Mars Standard Time\"\n"
        );
    }

    #[test]
    fn a_failed_zone_query_is_a_silent_failure() {
        let sc = ScratchCtx::new("tzset-none");
        let (rc, out, err) = run_with(&sc, &[], &|| None);
        assert_eq!((rc, out.as_str(), err.as_str()), (1, "", ""));
    }

    #[test]
    fn table_rows_are_grouped_with_the_default_first() {
        assert_eq!(tzmap::TZMAP.len(), 514);
        let mut seen: Vec<&str> = Vec::new();
        let mut prev = "";
        for &(key, territory, zone) in tzmap::TZMAP {
            if key != prev {
                assert!(!seen.contains(&key), "{key} rows are not contiguous");
                assert_eq!(territory, "", "{key} does not start with its default");
                seen.push(key);
                prev = key;
            }
            assert!(!zone.is_empty() && !zone.contains(' '), "{key}/{territory}");
        }
        assert_eq!(seen.len(), 141);
    }

    #[test]
    fn host_probe_answers_a_bare_zone_or_the_table_miss() {
        let sc = ScratchCtx::new("tzset-host");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let rc = tzset_cmd(&[], &mut io.split(), &ctx).unwrap();
        let (out, err) = (io.out(), io.err());
        if rc == 0 {
            assert!(err.is_empty());
            assert!(out.ends_with('\n') && out.lines().count() == 1, "{out:?}");
            assert!(!out.starts_with("TZ=") && !out.contains(' '), "{out:?}");
        } else {
            assert!(out.is_empty());
            assert!(
                err.is_empty() || err.starts_with("tzset: can't find"),
                "{err:?}"
            );
        }
    }
}
