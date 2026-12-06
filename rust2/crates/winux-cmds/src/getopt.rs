//! `getopt` — parse command options (util-linux enhanced & compatible modes, #1488).
//!
//! Pure `std`, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::io::Write;

use crate::argopt::{self, OptSpec};
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('o'), long: "options", takes_value: true },
    OptSpec { short: Some('l'), long: "longoptions", takes_value: true },
    OptSpec { short: Some('n'), long: "name", takes_value: true },
    OptSpec { short: Some('q'), long: "quiet", takes_value: false },
    OptSpec { short: Some('Q'), long: "quiet-output", takes_value: false },
    OptSpec { short: Some('s'), long: "shell", takes_value: true },
    OptSpec { short: Some('T'), long: "test", takes_value: false },
    OptSpec { short: Some('u'), long: "unquoted", takes_value: false },
    OptSpec { short: Some('a'), long: "alternative", takes_value: false },
    // -V is version, as util-linux 2.39.3 documents in the help body below
    // (`-V, --version  display version`). Short-only so --version keeps
    // resolving through argopt's virtual option.
    OptSpec {
        short: Some('V'),
        long: "",
        takes_value: false,
    },
];

/// util-linux release the port's output is pinned to (measured: `getopt
/// --version` on the oracle prints exactly `getopt from util-linux 2.39.3`).
const UTIL_LINUX_VERSION: &str = "2.39.3";

// `getopt --help` verbatim from util-linux 2.39.3 `getopt --help` under WSL
// (Ubuntu 24.04, 2026-12-05), leading blank line included.
const GETOPT_HELP: &str = r#"
Usage:
 getopt <optstring> <parameters>
 getopt [options] [--] <optstring> <parameters>
 getopt [options] -o|--options <optstring> [options] [--] <parameters>

Parse command options.

Options:
 -a, --alternative             allow long options starting with single -
 -l, --longoptions <longopts>  the long options to be recognized
 -n, --name <progname>         the name under which errors are reported
 -o, --options <optstring>     the short options to be recognized
 -q, --quiet                   disable error reporting by getopt(3)
 -Q, --quiet-output            no normal output
 -s, --shell <shell>           set quoting conventions to those of <shell>
 -T, --test                    test for getopt(1) version
 -u, --unquoted                do not quote the output

 -h, --help                    display this help
 -V, --version                 display version

For more details see getopt(1).
"#;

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
    longoptions: Vec<String>,
    quiet: bool,
    quiet_output: bool,
    unquoted: bool,
    alternative: bool,
    shell: Shell,
    args: Vec<String>,
}

fn parse_long_options(specs: &[String]) -> Option<Vec<LongOption>> {
    let mut result = Vec::new();
    for spec in specs {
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
                return None;
            }
            result.push(LongOption {
                name: name.to_owned(),
                kind,
            });
        }
    }
    Some(result)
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

fn option_kind(optstring: &str, option: char) -> Option<ArgKind> {
    let bytes = optstring.as_bytes();
    let target = option as u32;
    if target > 127 {
        return None;
    }
    let b = target as u8;
    for i in 0..bytes.len() {
        if bytes[i] != b {
            continue;
        }
        if i + 1 < bytes.len() && bytes[i + 1] == b':' {
            if i + 2 < bytes.len() && bytes[i + 2] == b':' {
                return Some(ArgKind::Optional);
            }
            return Some(ArgKind::Required);
        }
        return Some(ArgKind::None);
    }
    None
}

fn find_long_option<'a>(
    longopts: &'a [LongOption],
    name: &str,
) -> (Option<&'a LongOption>, Vec<&'a str>) {
    let mut match_opt: Option<&'a LongOption> = None;
    let mut exact = false;
    let mut ambiguous = Vec::new();
    for opt in longopts {
        if opt.name == name {
            return (Some(opt), Vec::new());
        }
        if opt.name.starts_with(name) {
            ambiguous.push(opt.name.as_str());
            if match_opt.is_some() {
                exact = false;
            } else {
                match_opt = Some(opt);
                exact = true;
            }
        }
    }
    if exact {
        (match_opt, Vec::new())
    } else {
        (None, ambiguous)
    }
}

fn parse_shell(name: &str) -> Option<Shell> {
    match name {
        "bash" | "sh" => Some(Shell::Bash),
        "tcsh" | "csh" => Some(Shell::Tcsh),
        _ => None,
    }
}

fn prescan_test_or_bad_shell(args: &[OsString]) -> Option<u32> {
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].to_string_lossy();
        if arg == "--" {
            break;
        }
        if arg == "-T" || arg == "--test" {
            return Some(4);
        }
        if arg == "-s" || arg == "--shell" {
            if i + 1 >= args.len() || parse_shell(&args[i + 1].to_string_lossy()).is_none() {
                return Some(2);
            }
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--shell=") {
            if parse_shell(val).is_none() {
                return Some(2);
            }
            i += 1;
            continue;
        }
        if arg.starts_with("--") {
            if matches!(arg.as_ref(), "--options" | "--longoptions" | "--name") {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            let bytes = arg.as_bytes();
            for j in 1..bytes.len() {
                let c = bytes[j] as char;
                if c == 'T' {
                    return Some(4);
                }
                if matches!(c, 'o' | 'l' | 'n' | 's') {
                    let val = if j + 1 < bytes.len() {
                        arg[j + 1..].to_owned()
                    } else if i + 1 < args.len() {
                        i += 1;
                        args[i].to_string_lossy().into_owned()
                    } else {
                        String::new()
                    };
                    if c == 's' && (val.is_empty() || parse_shell(&val).is_none()) {
                        return Some(2);
                    }
                    break;
                }
            }
        }
        i += 1;
    }
    None
}

fn split_at_first_positional(args: &[OsString]) -> usize {
    let mut i = 0usize;
    while i < args.len() {
        let s = args[i].to_string_lossy();
        if s == "--" {
            return i + 1;
        }
        if s.starts_with("--") {
            let takes_sep = !s.contains('=')
                && matches!(s.as_ref(), "--options" | "--longoptions" | "--name" | "--shell");
            i += if takes_sep { 2 } else { 1 };
            continue;
        }
        if s.starts_with('-') && s.len() > 1 {
            let mut consumes_next = false;
            let bytes = s.as_bytes();
            for idx in 1..bytes.len() {
                if matches!(bytes[idx], b'o' | b'l' | b'n' | b's') {
                    if idx + 1 == bytes.len() {
                        consumes_next = true;
                    }
                    break;
                }
            }
            i += if consumes_next { 2 } else { 1 };
            continue;
        }
        return i;
    }
    args.len()
}

fn run(cfg: &Config, io: &mut Io, ctx: &Ctx) -> u32 {
    let Some(longopts) = parse_long_options(&cfg.longoptions) else {
        let _ = writeln!(io.stderr, "getopt: empty long option after -l or --long argument");
        let _ = writeln!(io.stderr, "Try 'getopt --help' for more information.");
        return 2;
    };

    let mut optstr = cfg.optstring.as_str();
    let mut stop_at_first = false;
    let mut return_in_order = false;
    let mut silent = false;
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
    if let Some(rest) = optstr.strip_prefix(':') {
        silent = true;
        optstr = rest;
    }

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

        let double_dash = arg.starts_with("--");
        if double_dash || (cfg.alternative && arg.len() > 2) {
            if !longopts.is_empty() || double_dash {
                let body = if double_dash { &arg[2..] } else { &arg[1..] };
                let (lname, inline_val) = match body.split_once('=') {
                    Some((l, v)) => (l, Some(v)),
                    None => (body, None),
                };
                let (matched, ambiguous) = find_long_option(&longopts, lname);
                if let Some(opt) = matched {
                    let mut value = String::new();
                    let mut emit = true;
                    if opt.kind != ArgKind::None {
                        if let Some(iv) = inline_val {
                            value = iv.to_owned();
                        } else if opt.kind == ArgKind::Required {
                            if i + 1 >= cfg.args.len() {
                                report_err(io, &format!("option '--{}' requires an argument", opt.name));
                                exit_code = 1;
                                emit = false;
                            } else {
                                i += 1;
                                value = cfg.args[i].clone();
                            }
                        }
                    }
                    if emit {
                        out.push(' ');
                        out.push_str("--");
                        out.push_str(&opt.name);
                        if opt.kind != ArgKind::None {
                            out.push(' ');
                            out.push_str(&quote_arg(&value, cfg.unquoted, cfg.shell));
                        }
                    }
                    i += 1;
                    continue;
                }
                if ambiguous.len() > 1 {
                    let mut msg = format!("option '--{lname}' is ambiguous; possibilities:");
                    for a in ambiguous {
                        msg.push_str(&format!(" '--{a}'"));
                    }
                    report_err(io, &msg);
                    exit_code = 1;
                    i += 1;
                    continue;
                }
                if double_dash {
                    report_err(io, &format!("unrecognized option '--{lname}'"));
                    exit_code = 1;
                    i += 1;
                    continue;
                }
            }
        }

        let chars: Vec<char> = arg[1..].chars().collect();
        let mut pos = 0usize;
        while pos < chars.len() {
            let opt_ch = chars[pos];
            let Some(kind) = option_kind(optstr, opt_ch) else {
                report_err(io, &format!("invalid option -- '{opt_ch}'"));
                exit_code = 1;
                pos += 1;
                continue;
            };
            if kind == ArgKind::None {
                out.push(' ');
                out.push('-');
                out.push(opt_ch);
                pos += 1;
                continue;
            }
            let mut value = String::new();
            if pos + 1 < chars.len() {
                value = chars[pos + 1..].iter().collect();
            } else if kind == ArgKind::Required {
                if i + 1 >= cfg.args.len() {
                    report_err(io, &format!("option requires an argument -- '{opt_ch}'"));
                    exit_code = 1;
                    break;
                }
                i += 1;
                value = cfg.args[i].clone();
            }
            out.push(' ');
            out.push('-');
            out.push(opt_ch);
            out.push(' ');
            out.push_str(&quote_arg(&value, cfg.unquoted, cfg.shell));
            break;
        }
        i += 1;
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
    let compat = ctx.env.get("GETOPT_COMPATIBLE").is_some()
        || args
            .first()
            .map(|a| {
                let s = a.to_string_lossy();
                s.is_empty() || !s.starts_with('-')
            })
            .unwrap_or(false);

    if compat {
        if args.is_empty() {
            writeln!(io.stdout, " --")?;
            return Ok(0);
        }
        let first = args[0].to_string_lossy();
        let optstr = first.trim_start_matches(['-', '+']).to_owned();
        let cfg = Config {
            name: "getopt".to_owned(),
            optstring: optstr,
            longoptions: Vec::new(),
            quiet: false,
            quiet_output: false,
            unquoted: true,
            alternative: false,
            shell: Shell::Bash,
            args: args[1..]
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
        };
        return Ok(run(&cfg, io, ctx));
    }

    let split = split_at_first_positional(args).min(args.len());
    let mut p = match argopt::parse("getopt", &args[..split], OPTS, io, ctx, 2) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    p.positionals.extend_from_slice(&args[split..]);

    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        if which == argopt::HELP {
            write!(io.stdout, "{GETOPT_HELP}")?;
        } else {
            writeln!(io.stdout, "getopt from util-linux {UTIL_LINUX_VERSION}")?;
        }
        return Ok(0);
    }
    // -V is version (the help table lists it next to --version).
    if p.has("V") {
        writeln!(io.stdout, "getopt from util-linux {UTIL_LINUX_VERSION}")?;
        return Ok(0);
    }

    if let Some(verdict) = prescan_test_or_bad_shell(args) {
        if verdict == 2 {
            writeln!(io.stderr, "getopt: unknown shell after -s or --shell argument")?;
            writeln!(io.stderr, "Try 'getopt --help' for more information.")?;
        }
        return Ok(verdict);
    }

    let name = p
        .value_of("name")
        .filter(|s| !s.is_empty())
        .unwrap_or("getopt")
        .to_owned();
    let shell = match p.value_of("shell") {
        Some(s) => match parse_shell(s) {
            Some(sh) => sh,
            None => {
                writeln!(io.stderr, "getopt: unknown shell after -s or --shell argument")?;
                writeln!(io.stderr, "Try 'getopt --help' for more information.")?;
                return Ok(2);
            }
        },
        None => Shell::Bash,
    };

    let longoptions: Vec<String> = p
        .values
        .iter()
        .filter(|(k, _)| k == "longoptions")
        .map(|(_, v)| v.clone())
        .collect();

    let (optstring, first_arg) = if let Some(o) = p.value_of("options") {
        (o.to_owned(), 0usize)
    } else if let Some(first_pos) = p.positionals.first() {
        (first_pos.to_string_lossy().into_owned(), 1usize)
    } else {
        writeln!(io.stderr, "getopt: missing optstring argument")?;
        writeln!(io.stderr, "Try 'getopt --help' for more information.")?;
        return Ok(2);
    };

    let mut idx = first_arg;
    if idx < p.positionals.len() && p.positionals[idx] == "--" {
        idx += 1;
    }
    let rem_args: Vec<String> = p.positionals[idx..]
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    let cfg = Config {
        name,
        optstring,
        longoptions,
        quiet: p.has("quiet"),
        quiet_output: p.has("quiet-output"),
        unquoted: p.has("unquoted"),
        alternative: p.has("alternative"),
        shell,
        args: rem_args,
    };

    Ok(run(&cfg, io, ctx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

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

    #[test]
    fn version_switches_match_util_linux() {
        // util-linux 2.39.3 prints `getopt from util-linux 2.39.3` for both
        // --version and -V, and the help body for -h/--help.
        let sc = ScratchCtx::new("getopt-version");
        for argv in [["--version"], ["-V"]] {
            let mut io = MemIo::new("");
            let rc = getopt_cmd(&os(&argv), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(
                io.out(),
                format!("getopt from util-linux {UTIL_LINUX_VERSION}\n")
            );
        }
        for argv in [["--help"], ["-h"]] {
            let mut io = MemIo::new("");
            let rc = getopt_cmd(&os(&argv), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), GETOPT_HELP);
        }
    }
}
