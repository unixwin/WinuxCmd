//! `getopt` — parse command options (util-linux enhanced & compatible modes, #1488).
//!
//! Pure `std`, explicit `Io`/`Ctx`, zero globals.
//!
//! util-linux 2.39.3 getopt.c reads its own options with getopt_long
//! ("+ao:l:n:qQs:TuhV") and acts on each one as getopt_long returns it, so
//! the first terminating event in argv order decides the run (#1956):
//! -T/--test exits 4, -h/--help and -V/--version print and exit 0, an
//! unknown -s/--shell value or an empty -l/--longoptions name exits 2, and
//! so does an option error (`getopt -T --help` is 4, `getopt --help -T` is
//! the help). The parameters are then parsed with glibc getopt_long
//! (getopt_long_only under -a); [`parse_long`] follows glibc's
//! process_long_option for the long options.

use std::ffi::OsString;

use crate::argopt;
use winux_core::{usage_error, CmdResult, Ctx, Io};

/// getopt(3) reported an error while parsing the parameters.
const GETOPT_EXIT_CODE: u32 = 1;
/// A problem with getopt(1)'s own options.
const PARAMETER_EXIT_CODE: u32 = 2;
/// -T/--test: this is the enhanced getopt.
const TEST_EXIT_CODE: u32 = 4;

/// -h and the driver's --help (the C++ dispatcher answers --help in the
/// product with the registration metadata).
const HELP: &str = "Usage: getopt [options] <optstring> <parameters>
Parse command options and print a normalized list.
";
const VERSION: &str = "getopt (WinuxCmd) 1.0\n";

/// getopt.c's own long options in its longopts order (the order glibc
/// lists ambiguity candidates in), each with the letter getopt_long
/// returns for it.
const OWN_LONG: [(&str, char); 11] = [
    ("options", 'o'),
    ("longoptions", 'l'),
    ("quiet", 'q'),
    ("quiet-output", 'Q'),
    ("shell", 's'),
    ("test", 'T'),
    ("unquoted", 'u'),
    ("help", 'h'),
    ("alternative", 'a'),
    ("name", 'n'),
    ("version", 'V'),
];
/// The short letters of "+ao:l:n:qQs:TuhV", and those taking a value.
const OWN_SHORT: &str = "aolnqQsTuhV";
const OWN_SHORT_VALUE: &str = "olns";

#[derive(Copy, Clone, PartialEq, Eq)]
enum ArgKind {
    None,
    Required,
    Optional,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Shell {
    Bash,
    Tcsh,
}

struct LongOption {
    name: String,
    kind: ArgKind,
}

struct Config {
    name: String,
    optstring: String,
    longopts: Vec<LongOption>,
    quiet: bool,
    quiet_output: bool,
    unquoted: bool,
    alternative: bool,
    shell: Shell,
    args: Vec<String>,
}

/// getopt(1)'s own options as the scan gathers them.
#[derive(Default)]
struct Own {
    optstring: Option<String>,
    longopts: Vec<LongOption>,
    name: Option<String>,
    quiet: bool,
    quiet_output: bool,
    unquoted: bool,
    alternative: bool,
    shell: Option<Shell>,
}

/// How getopt.c's own-option loop ended.
enum OwnEnd {
    /// Every own option read; the rest of argv starts at this index.
    Params(usize),
    /// -h/--help.
    Help,
    /// -V/--version.
    Version,
    /// Exit with this status; any diagnostic is already written.
    Exit(u32),
}

/// util-linux add_long_options(): names split on ", \t\n", a trailing
/// "::" marks an optional and ":" a required argument; false for an empty
/// name (`-l :`), which getopt.c rejects on the spot.
fn add_long_options(list: &mut Vec<LongOption>, spec: &str) -> bool {
    for raw in spec.split([',', ' ', '\t', '\n']) {
        if raw.is_empty() {
            continue;
        }
        let (name, kind) = if let Some(n) = raw.strip_suffix("::") {
            (n, ArgKind::Optional)
        } else if let Some(n) = raw.strip_suffix(':') {
            (n, ArgKind::Required)
        } else {
            (raw, ArgKind::None)
        };
        if name.is_empty() {
            return false;
        }
        list.push(LongOption {
            name: name.to_owned(),
            kind,
        });
    }
    true
}

fn shell_quote(text: &str, shell: Shell) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    out.push('\'');
    for ch in text.chars() {
        if shell == Shell::Tcsh {
            match ch {
                '\\' => {
                    out.push_str("\\\\");
                    continue;
                }
                '!' => {
                    out.push_str("'\\!'");
                    continue;
                }
                '\n' => {
                    out.push_str("\\n");
                    continue;
                }
                c if c.is_ascii_whitespace() => {
                    out.push_str("'\\");
                    out.push(c);
                    out.push('\'');
                    continue;
                }
                _ => {}
            }
        }
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn quote_arg(text: &str, unquoted: bool, shell: Shell) -> String {
    if unquoted {
        text.to_owned()
    } else {
        shell_quote(text, shell)
    }
}

/// glibc's short-option lookup: the first `c` in the optstring (after its
/// ordering prefix), never ':' or ';'; a following ':' marks a required
/// and "::" an optional argument.
fn short_kind(optchars: &str, c: char) -> Option<ArgKind> {
    if c == ':' || c == ';' || !c.is_ascii() {
        return None;
    }
    let bytes = optchars.as_bytes();
    let at = bytes.iter().position(|&b| char::from(b) == c)?;
    Some(match (bytes.get(at + 1), bytes.get(at + 2)) {
        (Some(b':'), Some(b':')) => ArgKind::Optional,
        (Some(b':'), _) => ArgKind::Required,
        _ => ArgKind::None,
    })
}

fn parse_shell(name: &str) -> Option<Shell> {
    match name {
        "bash" | "sh" => Some(Shell::Bash),
        "tcsh" | "csh" => Some(Shell::Tcsh),
        _ => None,
    }
}

/// getopt_long's match of an own long option: an exact name wins, else
/// the one name `name` abbreviates. Err is glibc's candidate list: empty
/// when nothing matches, the quoted names when it is ambiguous.
fn resolve_own_long(name: &str) -> Result<char, String> {
    if let Some(&(_, c)) = OWN_LONG.iter().find(|(long, _)| *long == name) {
        return Ok(c);
    }
    let hits: Vec<&(&str, char)> = OWN_LONG
        .iter()
        .filter(|(long, _)| long.starts_with(name))
        .collect();
    if let [&(_, c)] = hits.as_slice() {
        return Ok(c);
    }
    let names: Vec<String> = hits.iter().map(|(long, _)| format!("'--{long}'")).collect();
    Err(names.join(" "))
}

fn own_long_name(c: char) -> &'static str {
    OWN_LONG
        .iter()
        .find(|&&(_, letter)| letter == c)
        .map_or("", |&(name, _)| name)
}

/// An own-option error as getopt_long and errtryhelp() print it
/// (`getopt: MSG` plus the try-help line), with getopt.c's status.
fn own_error(io: &mut Io, ctx: &Ctx, msg: &str) -> OwnEnd {
    let _ = usage_error(ctx, io, "getopt", msg);
    OwnEnd::Exit(PARAMETER_EXIT_CODE)
}

/// getopt.c main()'s switch for one own option: record it, or end the run.
fn act(c: char, value: String, own: &mut Own, io: &mut Io, ctx: &Ctx) -> Option<OwnEnd> {
    match c {
        'a' => own.alternative = true,
        'o' => own.optstring = Some(value),
        'l' => {
            if !add_long_options(&mut own.longopts, &value) {
                let msg = "empty long option after -l or --long argument";
                return Some(own_error(io, ctx, msg));
            }
        }
        'n' => own.name = Some(value),
        'q' => own.quiet = true,
        'Q' => own.quiet_output = true,
        's' => match parse_shell(&value) {
            Some(shell) => own.shell = Some(shell),
            None => {
                let msg = "unknown shell after -s or --shell argument";
                return Some(own_error(io, ctx, msg));
            }
        },
        'T' => return Some(OwnEnd::Exit(TEST_EXIT_CODE)),
        'u' => own.unquoted = true,
        'h' => return Some(OwnEnd::Help),
        'V' => return Some(OwnEnd::Version),
        _ => {}
    }
    None
}

/// getopt.c main()'s own-option loop (#1956): getopt_long over argv with
/// "+ao:l:n:qQs:TuhV", each option acted on as it arrives, the scan ending
/// at `--` or at the first non-option (the leading '+').
fn scan_own(args: &[String], own: &mut Own, io: &mut Io, ctx: &Ctx) -> OwnEnd {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            return OwnEnd::Params(i + 1);
        }
        if arg.len() < 2 || !arg.starts_with('-') {
            return OwnEnd::Params(i);
        }
        i += 1;
        if let Some(body) = arg.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (body, None),
            };
            let c = match resolve_own_long(name) {
                Ok(c) => c,
                Err(possibilities) => {
                    // glibc names the whole token, "=value" included
                    let msg = if possibilities.is_empty() {
                        argopt::unrecognized_option(ctx, arg)
                    } else {
                        argopt::ambiguous_option(ctx, arg, &possibilities)
                    };
                    return own_error(io, ctx, &msg);
                }
            };
            let long = format!("--{}", own_long_name(c));
            let value = match (OWN_SHORT_VALUE.contains(c), inline) {
                (false, Some(_)) => {
                    return own_error(io, ctx, &argopt::option_no_argument(ctx, &long));
                }
                (false, None) => String::new(),
                (true, Some(v)) => v.to_owned(),
                (true, None) => match args.get(i) {
                    Some(v) => {
                        i += 1;
                        v.clone()
                    }
                    None => {
                        let msg = argopt::option_requires_argument(ctx, &long);
                        return own_error(io, ctx, &msg);
                    }
                },
            };
            if let Some(end) = act(c, value, own, io, ctx) {
                return end;
            }
            continue;
        }
        let cluster: Vec<char> = arg[1..].chars().collect();
        for (k, &c) in cluster.iter().enumerate() {
            if !OWN_SHORT.contains(c) {
                return own_error(io, ctx, &argopt::invalid_option(ctx, &c.to_string()));
            }
            if !OWN_SHORT_VALUE.contains(c) {
                if let Some(end) = act(c, String::new(), own, io, ctx) {
                    return end;
                }
                continue;
            }
            let value = if k + 1 < cluster.len() {
                cluster[k + 1..].iter().collect()
            } else if let Some(v) = args.get(i) {
                i += 1;
                v.clone()
            } else {
                let msg = argopt::short_option_requires_argument(ctx, &c.to_string());
                return own_error(io, ctx, &msg);
            };
            if let Some(end) = act(c, value, own, io, ctx) {
                return end;
            }
            break;
        }
    }
    OwnEnd::Params(i)
}

/// glibc process_long_option's verdict on one parameter.
enum Long<'a> {
    /// The option and its argument (None: no argument given).
    Found(&'a LongOption, Option<String>),
    /// getopt_long_only found no long option, but the text starts with an
    /// option letter: parse the parameter as a short cluster instead.
    Short,
    /// getopt(3) prints this and returns '?'.
    Error(String),
}

/// glibc process_long_option for a parameter whose text after `prefix`
/// ("--", or "-" under -a) is `body` (#1956). An exact name wins, else the
/// single name `body` abbreviates (two or more are ambiguous); an option
/// without an argument rejects "=value" ("doesn't allow an argument", the
/// option is then not printed), a required one takes "=value" or the next
/// parameter. The unrecognized and ambiguous texts keep the whole token,
/// "=value" included; every text carries the prefix as written.
fn parse_long<'a>(
    cfg: &'a Config,
    optchars: &str,
    body: &str,
    prefix: &str,
    i: &mut usize,
    ctx: &Ctx,
) -> Long<'a> {
    let (name, inline) = match body.split_once('=') {
        Some((n, v)) => (n, Some(v)),
        None => (body, None),
    };
    let found = match cfg.longopts.iter().find(|o| o.name == name) {
        Some(opt) => opt,
        None => {
            let hits: Vec<&LongOption> = cfg
                .longopts
                .iter()
                .filter(|o| o.name.starts_with(name))
                .collect();
            match hits.as_slice() {
                [only] => *only,
                [] => {
                    // getopt_long_only: "-xyz" naming no long option is a
                    // short cluster when x is an option letter.
                    let letter = body.chars().next().is_some_and(|c| optchars.contains(c));
                    if prefix == "-" && letter {
                        return Long::Short;
                    }
                    let token = format!("{prefix}{body}");
                    return Long::Error(argopt::unrecognized_option(ctx, &token));
                }
                _ => {
                    let names: Vec<String> = hits
                        .iter()
                        .map(|o| format!("'{prefix}{}'", o.name))
                        .collect();
                    let token = format!("{prefix}{body}");
                    return Long::Error(argopt::ambiguous_option(ctx, &token, &names.join(" ")));
                }
            }
        }
    };
    let option = format!("{prefix}{}", found.name);
    match (found.kind, inline) {
        (ArgKind::None, Some(_)) => Long::Error(argopt::option_no_argument(ctx, &option)),
        (ArgKind::None | ArgKind::Optional, None) => Long::Found(found, None),
        (_, Some(v)) => Long::Found(found, Some(v.to_owned())),
        (ArgKind::Required, None) => match cfg.args.get(*i) {
            Some(v) => {
                *i += 1;
                Long::Found(found, Some(v.clone()))
            }
            None => Long::Error(argopt::option_requires_argument(ctx, &option)),
        },
    }
}

fn run(cfg: &Config, io: &mut Io, ctx: &Ctx) -> u32 {
    let mut optstr = cfg.optstring.as_str();
    let mut stop_at_first = false;
    let mut return_in_order = false;
    let posixly = ctx.env.get("POSIXLY_CORRECT").is_some();

    if let Some(rest) = optstr.strip_prefix('+') {
        stop_at_first = true;
        optstr = rest;
    } else if let Some(rest) = optstr.strip_prefix('-') {
        if posixly {
            stop_at_first = true;
        } else {
            return_in_order = true;
            optstr = rest;
        }
    } else if posixly {
        stop_at_first = true;
    }
    // [glibc] a leading ':' silences getopt(3) and stays in the optstring.
    let optchars = optstr;
    let silent = optchars.starts_with(':');

    let report_err = |io: &mut Io, msg: &str| {
        if !cfg.quiet && !silent {
            let _ = writeln!(io.stderr, "{}: {msg}", cfg.name);
        }
    };

    let mut exit_code = 0u32;
    let mut out = String::new();
    let mut deferred: Vec<String> = Vec::new();
    let mut scan_done = false;
    let mut i = 0usize;

    while i < cfg.args.len() {
        let arg = &cfg.args[i];
        if scan_done {
            deferred.push(arg.clone());
            i += 1;
            continue;
        }
        if arg == "--" {
            scan_done = true;
            i += 1;
            continue;
        }
        if arg.len() < 2 || !arg.starts_with('-') {
            if return_in_order {
                out.push(' ');
                out.push_str(&quote_arg(arg, cfg.unquoted, cfg.shell));
            } else {
                deferred.push(arg.clone());
            }
            if stop_at_first {
                scan_done = true;
            }
            i += 1;
            continue;
        }
        i += 1;

        // [glibc] "--name" is always a long option; getopt_long_only (-a)
        // tries "-name" too, unless it is a lone option letter ("-f").
        let lone_letter = arg.len() == 2 && arg[1..].chars().all(|c| optchars.contains(c));
        let long = if let Some(body) = arg.strip_prefix("--") {
            Some((body, "--"))
        } else if cfg.alternative && !lone_letter {
            Some((&arg[1..], "-"))
        } else {
            None
        };
        if let Some((body, prefix)) = long {
            match parse_long(cfg, optchars, body, prefix, &mut i, ctx) {
                Long::Found(opt, value) => {
                    out.push_str(" --");
                    out.push_str(&opt.name);
                    if opt.kind != ArgKind::None {
                        let value = value.unwrap_or_default();
                        out.push(' ');
                        out.push_str(&quote_arg(&value, cfg.unquoted, cfg.shell));
                    }
                    continue;
                }
                Long::Error(msg) => {
                    report_err(io, &msg);
                    exit_code = GETOPT_EXIT_CODE;
                    continue;
                }
                Long::Short => {}
            }
        }

        let chars: Vec<char> = arg[1..].chars().collect();
        let mut pos = 0usize;
        while pos < chars.len() {
            let opt_ch = chars[pos];
            pos += 1;
            let Some(kind) = short_kind(optchars, opt_ch) else {
                report_err(io, &argopt::invalid_option(ctx, &opt_ch.to_string()));
                exit_code = GETOPT_EXIT_CODE;
                continue;
            };
            if kind == ArgKind::None {
                out.push_str(" -");
                out.push(opt_ch);
                continue;
            }
            let value: String = if pos < chars.len() {
                chars[pos..].iter().collect()
            } else if kind == ArgKind::Required {
                match cfg.args.get(i) {
                    Some(v) => {
                        i += 1;
                        v.clone()
                    }
                    None => {
                        let letter = opt_ch.to_string();
                        report_err(io, &argopt::short_option_requires_argument(ctx, &letter));
                        exit_code = GETOPT_EXIT_CODE;
                        break;
                    }
                }
            } else {
                String::new()
            };
            out.push_str(" -");
            out.push(opt_ch);
            out.push(' ');
            out.push_str(&quote_arg(&value, cfg.unquoted, cfg.shell));
            break;
        }
    }

    if !cfg.quiet_output {
        out.push_str(" --");
        for op in deferred {
            out.push(' ');
            out.push_str(&quote_arg(&op, cfg.unquoted, cfg.shell));
        }
        let _ = writeln!(io.stdout, "{out}");
    }
    exit_code
}

pub fn getopt_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // [util-linux] compatible mode: GETOPT_COMPATIBLE, or a first argument
    // not starting with '-' is the optstring (its leading '-'/'+' dropped)
    // and the output is unquoted.
    let compatible = ctx.env.get("GETOPT_COMPATIBLE").is_some();
    if compatible || args.first().is_some_and(|a| !a.starts_with('-')) {
        let Some(first) = args.first() else {
            writeln!(io.stdout, " --")?;
            return Ok(0);
        };
        let cfg = Config {
            name: "getopt".to_owned(),
            optstring: first.trim_start_matches(['-', '+']).to_owned(),
            longopts: Vec::new(),
            quiet: false,
            quiet_output: false,
            unquoted: true,
            alternative: false,
            shell: Shell::Bash,
            args: args[1..].to_vec(),
        };
        return Ok(run(&cfg, io, ctx));
    }

    let mut own = Own::default();
    let next = match scan_own(&args, &mut own, io, ctx) {
        OwnEnd::Params(next) => next,
        OwnEnd::Help => {
            io.stdout.write_all(HELP.as_bytes())?;
            return Ok(0);
        }
        OwnEnd::Version => {
            io.stdout.write_all(VERSION.as_bytes())?;
            return Ok(0);
        }
        OwnEnd::Exit(status) => return Ok(status),
    };
    // Without -o the optstring is the first argument after the own
    // options; everything after it, a `--` included, is parameters.
    let (optstring, first_param) = match own.optstring.take() {
        Some(optstring) => (optstring, next),
        None => match args.get(next) {
            Some(optstring) => (optstring.clone(), next + 1),
            None => {
                usage_error(ctx, io, "getopt", "missing optstring argument")?;
                return Ok(PARAMETER_EXIT_CODE);
            }
        },
    };
    let cfg = Config {
        name: own.name.unwrap_or_else(|| "getopt".to_owned()),
        optstring,
        longopts: own.longopts,
        quiet: own.quiet,
        quiet_output: own.quiet_output,
        unquoted: own.unquoted,
        alternative: own.alternative,
        shell: own.shell.unwrap_or(Shell::Bash),
        args: args[first_param..].to_vec(),
    };
    Ok(run(&cfg, io, ctx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn parses_short_and_compatible_modes() {
        let sc = ScratchCtx::new("getopt-test");
        let mut io = MemIo::new("");
        let rc = getopt_cmd(
            &[
                OsString::from("-o"),
                OsString::from("ab:c"),
                OsString::from("--"),
                OsString::from("-a"),
                OsString::from("-b"),
                OsString::from("value"),
                OsString::from("file"),
            ],
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), " -a -b 'value' -- 'file'\n");

        let mut io_compat = MemIo::new("");
        let rc_c = getopt_cmd(
            &[
                OsString::from("ab:c"),
                OsString::from("-a"),
                OsString::from("-b"),
                OsString::from("value"),
                OsString::from("file"),
            ],
            &mut io_compat.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc_c, 0);
        assert_eq!(io_compat.out(), " -a -b value -- file\n");

        let mut io_t = MemIo::new("");
        let rc_t = getopt_cmd(&[OsString::from("-T")], &mut io_t.split(), &sc.ctx()).unwrap();
        assert_eq!(rc_t, 4);
    }

    const TRY: &str = "Try 'getopt --help' for more information.\n";

    fn run_getopt(args: &[&str]) -> (u32, String, String) {
        let sc = ScratchCtx::new("getopt-test");
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = getopt_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    /// Run `args` (split on spaces; `''` is an empty argument) and compare
    /// status, stdout and stderr (probed util-linux 2.39.3, glibc 2.39).
    fn expect(args: &str, status: u32, out: &str, err: &str) {
        let argv: Vec<&str> = args
            .split(' ')
            .map(|a| if a == "''" { "" } else { a })
            .collect();
        let want = (status, out.to_owned(), err.to_owned());
        assert_eq!(run_getopt(&argv), want, "{args}");
    }

    // #1956 gap 1: getopt.c acts on each own option as getopt_long returns
    // it, so -T, an unknown shell or an empty long option name before a
    // help/version request decides the run.
    #[test]
    fn first_terminating_own_option_wins() {
        for args in [
            "-T --help",
            "--test --help",
            "--te --help",
            "-aT --help",
            "-qT --help",
            "-T --version",
            "-T -V",
            "-T -h",
            "-Th",
            "-T -x",
            "-T --bogus",
            "-o a -T -- -a",
        ] {
            expect(args, 4, "", "");
        }
        let shell = format!("getopt: unknown shell after -s or --shell argument\n{TRY}");
        for args in [
            "-s bogus --help",
            "--shell=bogus --help",
            "-sbogus --help",
            "--sh bogus",
            "-s sh -s bogus -T",
        ] {
            expect(args, 2, "", &shell);
        }
        let empty = format!("getopt: empty long option after -l or --long argument\n{TRY}");
        expect("-l : --help", 2, "", &empty);
        expect("-l a,:: -o a -- x", 2, "", &empty);
        // an earlier option error, help or version wins over -T
        let invalid = format!("getopt: invalid option -- 'x'\n{TRY}");
        expect("-x -T", 2, "", &invalid);
        expect("--help -T", 0, HELP, "");
        expect("-hT", 0, HELP, "");
        expect("-V -T", 0, VERSION, "");
        // a value is no option: -o T and -n T leave the help in charge
        expect("-o T --help", 0, HELP, "");
        expect("-n T -h", 0, HELP, "");
    }

    // getopt_long's own diagnostics: abbreviations, ambiguity, values, and
    // where the optstring and the parameters start.
    #[test]
    fn own_option_errors_follow_getopt_long() {
        let quiet = "'--quiet' '--quiet-output'";
        let cases = [
            (
                "--q -o a -- x",
                format!("option '--q' is ambiguous; possibilities: {quiet}"),
            ),
            (
                "--test=x",
                "option '--test' doesn't allow an argument".to_owned(),
            ),
            ("--bogus=1", "unrecognized option '--bogus=1'".to_owned()),
            ("--sh", "option '--shell' requires an argument".to_owned()),
            ("-o", "option requires an argument -- 'o'".to_owned()),
            ("-a", "missing optstring argument".to_owned()),
        ];
        for (args, msg) in cases {
            expect(args, 2, "", &format!("getopt: {msg}\n{TRY}"));
        }
        // the optstring may follow `--`; after it come the parameters, in
        // which another `--` ends option parsing
        expect("-- -T", 0, " --\n", "");
        expect("-a ab -- -x", 0, " -- '-x'\n", "");
        expect("-o ab -- -- -a", 0, " -- '-a'\n", "");
    }

    // #1956 gap 2: glibc process_long_option. "=value" on an option without
    // an argument is "doesn't allow an argument" (status 1, the option is
    // not printed); unrecognized and ambiguous texts keep the whole token.
    #[test]
    fn long_option_values_follow_process_long_option() {
        let no_arg = "getopt: option '--alpha' doesn't allow an argument\n";
        expect("-o '' -l alpha -- --alpha=x y", 1, " -- 'y'\n", no_arg);
        expect("-o '' -l alpha -- --alp=x", 1, " --\n", no_arg);
        expect("-o '' -l alpha -- --alpha=", 1, " --\n", no_arg);
        expect("-o a -l alpha -- --alpha=x -a", 1, " -a --\n", no_arg);
        expect(
            "-o '' -l alpha,beta: -- --alpha= --beta=1 z",
            1,
            " --beta '1' -- 'z'\n",
            no_arg,
        );
        expect("-Q -o '' -l alpha -- --alpha=x y", 1, "", no_arg);
        expect("-q -o '' -l alpha -- --alpha=x y", 1, " -- 'y'\n", "");
        expect("-o : -l alpha -- --alpha=x y", 1, " -- 'y'\n", "");
        expect(
            "-n prog -o '' -l alpha -- --alpha=x",
            1,
            " --\n",
            "prog: option '--alpha' doesn't allow an argument\n",
        );
        expect(
            "-o '' -l alpha,beta:: -- --beta --beta=2 --alpha",
            0,
            " --beta '' --beta '2' --alpha --\n",
            "",
        );
        expect(
            "-o '' -l alpha -- --bogus=x",
            1,
            " --\n",
            "getopt: unrecognized option '--bogus=x'\n",
        );
        expect(
            "-o '' -l alpha,alpine -- --al=x",
            1,
            " --\n",
            "getopt: option '--al=x' is ambiguous; possibilities: '--alpha' '--alpine'\n",
        );
        expect(
            "-o '' -l alpha,alpha -- --alp",
            1,
            " --\n",
            "getopt: option '--alp' is ambiguous; possibilities: '--alpha' '--alpha'\n",
        );
        expect(
            "-o '' -l foo -- --=x",
            1,
            " --\n",
            "getopt: option '--foo' doesn't allow an argument\n",
        );
    }

    // Under -a (getopt_long_only) "-name" is a long option too, spelled
    // with its single '-' in every text, and a lone option letter or an
    // option-letter start without a long match stays a short cluster.
    #[test]
    fn alternative_mode_follows_getopt_long_only() {
        let no_arg = "getopt: option '-alpha' doesn't allow an argument\n";
        expect("-a -o '' -l alpha -- -alpha=x y", 1, " -- 'y'\n", no_arg);
        expect("-a -o '' -l alpha -- -alp=x", 1, " --\n", no_arg);
        expect(
            "-a -o '' -l alpha: -- -alpha",
            1,
            " --\n",
            "getopt: option '-alpha' requires an argument\n",
        );
        expect(
            "-a -o '' -l alpha,alpine -- -al=x",
            1,
            " --\n",
            "getopt: option '-al=x' is ambiguous; possibilities: '-alpha' '-alpine'\n",
        );
        expect(
            "-a -o '' -l alpha -- -bogus=x",
            1,
            " --\n",
            "getopt: unrecognized option '-bogus=x'\n",
        );
        expect(
            "-a -o '' -- -x",
            1,
            " --\n",
            "getopt: unrecognized option '-x'\n",
        );
        expect("-a -o f -l foo -- -f", 0, " -f --\n", "");
        expect("-a -o b -l foo -- -f", 0, " --foo --\n", "");
        expect(
            "-a -o x -- -xy",
            1,
            " -x --\n",
            "getopt: invalid option -- 'y'\n",
        );
    }

    // glibc short options: ':' and ';' are never option letters, and a
    // `-n ''` name prefixes the diagnostics with nothing.
    #[test]
    fn short_option_details_follow_glibc() {
        expect(
            "-o a:b -- -: -ba",
            1,
            " -b --\n",
            "getopt: invalid option -- ':'\ngetopt: option requires an argument -- 'a'\n",
        );
        expect(
            "-o a;b -- -;",
            1,
            " --\n",
            "getopt: invalid option -- ';'\n",
        );
        expect("-n '' -o a -- -x", 1, " --\n", ": invalid option -- 'x'\n");
    }
}
