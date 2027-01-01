//! `env` -- GNU coreutils semantics (probed against coreutils 9.4).
//!
//! GNU env.c parses with `getopt_long(argc, argv, "+C:iS:u:v0" plus the six
//! C whitespace characters, longopts)`. The leading `+` ends option
//! processing at the first non-option token -- an assignment or the command
//! name -- so every later `-x` belongs to the command. `-S` re-splits its
//! operand and *restarts* the whole scan from the new argument vector
//! (env.c `parse_split_string` sets `optind = 0`); options already applied
//! keep their effect. `-` alone is an operand that implies `-i`; `--` ends
//! option processing and is consumed.
//!
//! After the option loop env walks the operands in this order (env.c `main`):
//!   1. a single leading `-` operand -> `ignore_environment`;
//!   2. `-i` clears the environ ("cleaning environ" trace) and **skips `-u`
//!      validation entirely** -- GNU calls `unset_envvars()` only on the
//!      inherited block, so `env -i -u 'A=B'` exits 0 (probed 9.4);
//!   3. otherwise `-u` names are unset in argv order; a name that is empty
//!      or contains `=` is `cannot unset '...': Invalid argument`, exit 125;
//!   4. every consecutive `NAME=VALUE` operand is `putenv`'d in argv order
//!      (`setenv:` traces) -- an existing name is replaced *in place*, a new
//!      name appends, and that order is what both the printed listing and
//!      the child block carry;
//!   5. `NAME=VALUE` / command split: the first operand without `=` is the
//!      command and everything after it is that command's argv;
//!   6. `-0` with a command, and `-C`/`-a` without one, are usage errors
//!      (125 + try-help);
//!   7. no command -> print `NAME=VALUE` (`-0` makes the terminator NUL);
//!   8. otherwise `-C` (125 on failure), the debug traces, then execvp.
//!
//! Exit statuses are GNU's: 125 when env itself fails, 126 when the command
//! exists but cannot be invoked, 127 when it cannot be found, and the
//! command's own status otherwise. A not-found operand containing
//! whitespace additionally gets the shebang hint (env.c:896-899).
//!
//! # Ordering and the child environment block
//!
//! GNU putenv order is observable: `env -i B=2 A=1` prints `B=2` then `A=1`,
//! and a child's `environ` carries the same order. `std::process::Command`
//! cannot express it (its env map is a BTreeMap; measured: `ZZ,AA,MM` reaches
//! the child as `AA,MM,ZZ`), so the child is launched with `CreateProcessW`
//! and an explicitly ordered UTF-16 block. Command resolution still goes
//! through the shared, audited [`crate::childproc`] chain (PATH only, PATHEXT
//! completion, COMSPEC batch routing, `#!` scripts), evaluated against the
//! environment this invocation installs -- GNU's execvp searches the PATH env
//! is about to hand the child.
//!
//! # Documented Windows boundaries
//!
//! * A Windows environment block cannot carry an empty-name entry
//!   (`CreateProcessW` rejects the whole block), so `env '=x' cmd` keeps `=x`
//!   in env's own listing but drops it from the child block. GNU forwards it
//!   through glibc putenv.
//! * The block is UTF-16: text passes through as its UTF-16 form. Arbitrary
//!   bytes cannot round-trip through a Windows block, so non-UTF-8 values are
//!   carried lossily rather than byte-for-byte (the 1.x body used the ANSI
//!   code page; that is not reproduced here).
//! * The four signal options are accepted and ignored, as in the 1.x body:
//!   Windows has no per-process SIG_DFL/SIG_IGN dispositions to change and
//!   nothing for `--list-signal-handling` to list.
//! * `-C` does not chdir this process (the library shape forbids it); the
//!   child is launched with the directory as its working directory and a
//!   *relative* explicit command operand is resolved against it, which is the
//!   observable GNU behaviour for `env -C dir ./prog`.
//!
//! # WinuxCmd extensions kept by this port
//!
//! `-a/--argv0` and `-f/--file` are not GNU coreutils options. They are
//! retained because the product depends on them (`-a` backs the multicall
//! `argv[0]` override of #1839; `-f` the `.env` loader of #1230/#1352), and
//! a port that dropped them would break the shipped suite. `-f` values apply
//! between the inherited block and `-u`/assignments, the 1.x order.
//!
//! # i18n
//!
//! Messages that already own a catalog key go through `tr!`:
//! `command.env.error.{exec_failed,chdir_failed,shebang_hint}`,
//! `common.error.invalid_option` and `command.timeout.error.invalid_signal`.
//! The `-S` grammar diagnostics and the remaining usage lines have no key
//! yet and stay GNU-literal: minting keys here would grow
//! `scripts/i18n-drift-baseline.json`, which this lane must not edit. A
//! follow-up catalog batch can key them without changing a byte.
//!
//! The three `legacy.*` keys the retired C++ body produced are recorded as
//! `extra` in the drift baseline; they should eventually be deleted by an
//! i18n-repo PR, as with the hexdump and patch retirement records. That is a
//! follow-up, not this lane.

use std::ffi::OsString;

use crate::argopt;
use crate::childproc::{
    quote_windows_arg, resolve_child, resolve_execvp_sh_fallback, ChildLaunch, ChildResolve,
};
use crate::gnuhelp;
use winux_core::path::normalize_operand;
use winux_core::{tr, win32_env_get, CmdResult, Ctx, EnvSource, Io};

/// `env --help` body verbatim from `env env --help` under WSL coreutils
/// 9.4, minus the shared gnuhelp::footer tail. The whole rendered output
/// (body + footer) is pinned byte-for-byte against the oracle capture in
/// `tests/data/env-help.txt`, so this literal cannot drift by eye.
const ENV_HELP_BODY: &str = r#"Usage: env [OPTION]... [-] [NAME=VALUE]... [COMMAND [ARG]...]
Set each NAME to VALUE in the environment and run COMMAND.

Mandatory arguments to long options are mandatory for short options too.
  -i, --ignore-environment  start with an empty environment
  -0, --null           end each output line with NUL, not newline
  -u, --unset=NAME     remove variable from the environment
  -C, --chdir=DIR      change working directory to DIR
  -S, --split-string=S  process and split S into separate arguments;
                        used to pass multiple arguments on shebang lines
      --block-signal[=SIG]    block delivery of SIG signal(s) to COMMAND
      --default-signal[=SIG]  reset handling of SIG signal(s) to the default
      --ignore-signal[=SIG]   set handling of SIG signal(s) to do nothing
      --list-signal-handling  list non default signal handling to stderr
  -v, --debug          print verbose information for each processing step
      --help        display this help and exit
      --version     output version information and exit

A mere - implies -i.  If no COMMAND, print the resulting environment.

SIG may be a signal name like 'PIPE', or a signal number like '13'.
Without SIG, all known signals are included.  Multiple signals can be
comma-separated.  An empty SIG argument is a no-op.

Exit status:
  125  if the env command itself fails
  126  if COMMAND is found but cannot be invoked
  127  if COMMAND cannot be found
  -    the exit status of COMMAND otherwise

"#;

/// env.c's `C_ISSPACE_CHARS` (the optstring's undocumented whitespace
/// options and the `-S` separator set are the same characters).
fn is_c_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

// ---------------------------------------------------------------------------
// GNU quoting for diagnostics
// ---------------------------------------------------------------------------

/// `quote()`: always single-quoted, with `\`-escaped `'`, and C escapes for
/// the non-printing whitespace. Probed 9.4: `a'b` -> `'a\'b'`,
/// `a<TAB>b` -> `'a\tb'`, `a b` -> `'a b'`, and a literal backslash inside
/// the quotes stays single (`.\not-executable` -> `'.\not-executable'`).
fn quote(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => out.push_str("\\'"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{b}' => out.push_str("\\v"),
            '\u{c}' => out.push_str("\\f"),
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// `quoteaf()`: always quoted, but an apostrophe whose neighbours are all
/// C-and-shell safe switches to double quotes (`a'b` -> `"a'b"`), and other
/// non-printables leave the single quotes as `$'\ooo'` splices
/// (`a<TAB>b` -> `'a'$'\t''b'`). Probed 9.4 (env's `-C` diagnostic).
fn quoteaf(text: &str) -> String {
    // quotearg.c's C-and-shell compatible set: everything octal 32..126
    // except the characters that are special to either syntax (`"`, `$`,
    // `&`, `(`, `)`, `*`, `;`, `<`, `=`, `>`, `[`, `^`, `` ` ``, `|`, `\`).
    let c_and_shell_safe = |c: char| {
        matches!(c, '\u{20}'..='\u{7e}')
            && !matches!(
                c,
                '"' | '$'
                    | '&'
                    | '('
                    | ')'
                    | '*'
                    | ';'
                    | '<'
                    | '='
                    | '>'
                    | '['
                    | '^'
                    | '`'
                    | '|'
                    | '\\'
            )
    };
    if text.contains('\'') && text.chars().all(c_and_shell_safe) {
        return format!("\"{text}\"");
    }
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => out.push_str("'\\''"),
            '\t' => out.push_str("'$'\\t''"),
            '\n' => out.push_str("'$'\\n''"),
            '\r' => out.push_str("'$'\\r''"),
            '\u{b}' => out.push_str("'$'\\v''"),
            '\u{c}' => out.push_str("'$'\\f''"),
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

#[derive(Default, Debug)]
struct Config {
    ignore_environment: bool,
    null_terminated: bool,
    unset: Vec<String>,
    assignments: Vec<(String, String)>,
    env_file: Option<String>,
    chdir: Option<String>,
    argv0: Option<String>,
    command: Vec<String>,
    debug: bool,
}

/// One long option: canonical name, short alias, and value shape.
struct LongOpt {
    name: &'static str,
    value: ValueShape,
}

#[derive(Clone, Copy, PartialEq)]
enum ValueShape {
    /// No argument (`--null` rejects `--null=x`).
    None,
    /// Required, detached or attached (`--unset=NAME`, `--unset NAME`).
    Required,
    /// Optional, attached only (`--block-signal[=SIG]`).
    Optional,
}

static HELP_OPT: LongOpt = LongOpt {
    name: "help",
    value: ValueShape::None,
};
static VERSION_OPT: LongOpt = LongOpt {
    name: "version",
    value: ValueShape::None,
};

/// env.c's longopts table, in declaration order (glibc lists ambiguity
/// candidates in table order: `--ignore` -> `--ignore-environment`
/// `--ignore-signal`, probed).
const LONG_OPTS: &[LongOpt] = &[
    LongOpt {
        name: "ignore-environment",
        value: ValueShape::None,
    },
    LongOpt {
        name: "null",
        value: ValueShape::None,
    },
    LongOpt {
        name: "unset",
        value: ValueShape::Required,
    },
    LongOpt {
        name: "chdir",
        value: ValueShape::Required,
    },
    LongOpt {
        name: "default-signal",
        value: ValueShape::Optional,
    },
    LongOpt {
        name: "ignore-signal",
        value: ValueShape::Optional,
    },
    LongOpt {
        name: "block-signal",
        value: ValueShape::Optional,
    },
    LongOpt {
        name: "list-signal-handling",
        value: ValueShape::None,
    },
    LongOpt {
        name: "debug",
        value: ValueShape::None,
    },
    LongOpt {
        name: "split-string",
        value: ValueShape::Required,
    },
    // WinuxCmd extensions (see the module header).
    LongOpt {
        name: "argv0",
        value: ValueShape::Required,
    },
    LongOpt {
        name: "file",
        value: ValueShape::Required,
    },
];

fn short_shape(c: char) -> Option<(&'static str, ValueShape)> {
    match c {
        'i' => Some(("ignore-environment", ValueShape::None)),
        '0' => Some(("null", ValueShape::None)),
        'u' => Some(("unset", ValueShape::Required)),
        'C' => Some(("chdir", ValueShape::Required)),
        'S' => Some(("split-string", ValueShape::Required)),
        'v' => Some(("debug", ValueShape::None)),
        'a' => Some(("argv0", ValueShape::Required)),
        'f' => Some(("file", ValueShape::Required)),
        _ => None,
    }
}

enum LongMatch {
    Opt(&'static LongOpt),
    Ambiguous(Vec<&'static str>),
    Unknown,
}

/// glibc getopt_long resolution: exact match wins, else an abbreviation that
/// prefixes exactly one candidate (help/version join last, in table order).
fn match_long(name: &str) -> LongMatch {
    if let Some(opt) = LONG_OPTS.iter().find(|o| o.name == name) {
        return LongMatch::Opt(opt);
    }
    let mut candidates: Vec<&'static LongOpt> = LONG_OPTS
        .iter()
        .filter(|o| o.name.starts_with(name))
        .collect();
    if "help".starts_with(name) {
        candidates.push(&HELP_OPT);
    }
    if "version".starts_with(name) {
        candidates.push(&VERSION_OPT);
    }
    match candidates.len() {
        1 => LongMatch::Opt(candidates[0]),
        0 => LongMatch::Unknown,
        _ => LongMatch::Ambiguous(candidates.iter().map(|o| o.name).collect()),
    }
}

// ---------------------------------------------------------------------------
// `-S` grammar (env.c build_argv, transcribed)
// ---------------------------------------------------------------------------

/// Split one `-S` operand into argv tokens with GNU's exact grammar.
///
/// Quote toggles close the current token (so `A='x y'` yields one token);
/// bare whitespace separates; `\` escapes `" # $ ' \` plus the C escapes
/// (`\f \n \r \t \v`); `\_` is a separator outside double quotes and a space
/// inside them; `\c` stops processing outside quotes and is an error inside
/// them; `#` at a token start ends the string; `${VARNAME}` expands from the
/// caller's environment and no other `$` form is accepted.
///
/// A *quoted empty* string yields an empty token, an unquoted empty string
/// yields none, and a ${VAR} that is set to the empty value still starts a
/// token (GNU calls check_start_new_arg() whenever getenv() returns non-NULL).
fn split_string(text: &str, ctx: &Ctx) -> Result<Vec<String>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut args: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut sep = true;
    let mut started = false;
    let mut dq = false;
    let mut sq = false;
    let mut i = 0usize;

    // GNU check_start_new_arg: finish the previous token when a separator
    // is pending; the very first start does not emit the empty prefix.
    macro_rules! start_arg {
        () => {
            if sep {
                if started {
                    args.push(std::mem::take(&mut current));
                } else {
                    started = true;
                    current.clear();
                }
                sep = false;
            }
        };
    }

    while i < chars.len() {
        let c = chars[i];
        let mut literal = Some(c);
        match c {
            '\'' if !dq => {
                sq = !sq;
                start_arg!();
                i += 1;
                continue;
            }
            '"' if !sq => {
                dq = !dq;
                start_arg!();
                i += 1;
                continue;
            }
            c if is_c_space(c) && !sq && !dq => {
                sep = true;
                i += 1;
                while i < chars.len() && is_c_space(chars[i]) {
                    i += 1;
                }
                continue;
            }
            '#' if sep => break, // comment: the rest of the string is ignored
            '\\' => {
                let next = chars.get(i + 1).copied();
                // Inside single quotes a backslash is literal unless it
                // escapes a backslash or an apostrophe.
                if !(sq && next != Some('\\') && next != Some('\'')) {
                    i += 1;
                    let escaped = chars
                        .get(i)
                        .copied()
                        .ok_or("invalid backslash at end of string in -S")?;
                    match escaped {
                        '"' | '#' | '$' | '\'' | '\\' => literal = Some(escaped),
                        '_' if dq => literal = Some(' '),
                        '_' => {
                            sep = true;
                            i += 1;
                            continue;
                        }
                        'c' if dq => {
                            return Err(
                                "'\\c' must not appear in double-quoted -S string".to_string()
                            )
                        }
                        'c' => break, // '\c' terminates the string
                        'f' => literal = Some('\u{c}'),
                        'n' => literal = Some('\n'),
                        'r' => literal = Some('\r'),
                        't' => literal = Some('\t'),
                        'v' => literal = Some('\u{b}'),
                        other => return Err(format!("invalid sequence '\\{other}' in -S")),
                    }
                }
            }
            '$' if !sq => {
                let (name, consumed) = scan_varname(&chars[i..]).ok_or_else(|| {
                    format!(
                        "only ${{VARNAME}} expansion is supported, error at: {}",
                        chars[i..].iter().collect::<String>()
                    )
                })?;
                if let Some(value) = ctx.env.get(&name) {
                    // getenv() succeeded (even for ""): GNU starts a token.
                    start_arg!();
                    current.push_str(&value.to_string_lossy());
                }
                i += consumed;
                continue;
            }
            _ => {}
        }
        if let Some(ch) = literal {
            start_arg!();
            current.push(ch);
        }
        i += 1;
    }

    if dq || sq {
        return Err("no terminating quote in -S string".to_string());
    }
    if started {
        args.push(current);
    }
    Ok(args)
}

/// `${VARNAME}`: the name and the characters consumed (the whole `${...}`),
/// or None for any other `$` form (`${A1}` ok; `${1}` and `$A` rejected).
fn scan_varname(chars: &[char]) -> Option<(String, usize)> {
    if chars.len() < 4 || chars[0] != '$' || chars[1] != '{' {
        return None;
    }
    let first = chars[2];
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let mut j = 3usize;
    while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
        j += 1;
    }
    if j >= chars.len() || chars[j] != '}' {
        return None;
    }
    Some((chars[2..j].iter().collect(), j + 1))
}

// ---------------------------------------------------------------------------
// Option scan
// ---------------------------------------------------------------------------

enum Control {
    /// Nothing further to do for this token (flags already applied).
    Done,
    Value(&'static str, String),
    Help,
    Version,
    /// The whitespace-in-optstring diagnostic (`env -i cmd` shebang misuse).
    Whitespace(char),
    Usage(String),
}

/// Run env's getopt-shaped scan, returning the option-derived config.
/// `positionals` comes back in argv order for the operand walk.
fn scan(args: &[OsString], io: &mut Io, ctx: &Ctx) -> Result<(Config, Vec<String>), u32> {
    let mut cfg = Config::default();
    // GNU restarts the scan from position 0 after -S splices tokens, so the
    // token stream is mutable and the index resets.
    let mut stream: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut positionals: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut stop = false;

    while i < stream.len() {
        let arg = stream[i].clone();
        let control = if stop {
            positionals.push(arg);
            i += 1;
            continue;
        } else if arg == "--" {
            stop = true;
            i += 1;
            continue;
        } else if arg == "-" || !arg.starts_with('-') {
            // getopt's '+' optstring: the first operand ends the scan.
            stop = true;
            positionals.push(arg);
            i += 1;
            continue;
        } else if let Some(rest) = arg.strip_prefix("--") {
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (rest.to_string(), None),
            };
            match match_long(&name) {
                LongMatch::Opt(opt) => match opt.name {
                    "help" | "version" if inline.is_some() => {
                        Control::Usage(argopt::option_no_argument(ctx, &format!("--{}", opt.name)))
                    }
                    "help" => Control::Help,
                    "version" => Control::Version,
                    _ => match opt.value {
                        ValueShape::None if inline.is_some() => Control::Usage(
                            argopt::option_no_argument(ctx, &format!("--{}", opt.name)),
                        ),
                        ValueShape::None => {
                            apply_flag(&mut cfg, opt.name);
                            Control::Done
                        }
                        ValueShape::Optional => Control::Done,
                        ValueShape::Required => {
                            let value = match inline {
                                Some(v) => Some(v),
                                None => {
                                    i += 1;
                                    stream.get(i).cloned()
                                }
                            };
                            match value {
                                Some(v) => Control::Value(opt.name, v),
                                None => Control::Usage(argopt::option_requires_argument(
                                    ctx,
                                    &format!("--{}", opt.name),
                                )),
                            }
                        }
                    },
                },
                LongMatch::Ambiguous(names) => {
                    let possibilities = names
                        .iter()
                        .map(|n| format!("'--{n}'"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    Control::Usage(argopt::ambiguous_option(
                        ctx,
                        &format!("--{name}"),
                        &possibilities,
                    ))
                }
                LongMatch::Unknown => {
                    Control::Usage(argopt::unrecognized_option(ctx, &format!("--{rest}")))
                }
            }
        } else {
            scan_short(&arg, &mut i, &stream, &mut cfg, ctx, io)?
        };

        match control {
            Control::Done => {}
            Control::Value(name, value) if name == "split-string" => {
                let tokens = split_string(&value, ctx).map_err(|msg| {
                    let _ = writeln!(io.stderr, "env: {msg}");
                    125u32
                })?;
                // GNU splices the split tokens in front of the remaining
                // argv and re-runs getopt from position 0.
                let mut rebuilt = tokens;
                rebuilt.extend(stream.into_iter().skip(i + 1));
                rebuilt.extend(positionals.drain(..));
                stream = rebuilt;
                i = 0;
                continue;
            }
            Control::Value(name, value) => apply_value(&mut cfg, name, value),
            Control::Help => {
                write!(
                    io.stdout,
                    "{}{}",
                    ENV_HELP_BODY,
                    gnuhelp::footer("env", "env invocation")
                )
                .map_err(|_| 125u32)?;
                return Err(HELP_SENTINEL);
            }
            Control::Version => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version(
                        "env",
                        "Richard Mlynarik, David MacKenzie, and Assaf Gordon"
                    )
                )
                .map_err(|_| 125u32)?;
                return Err(HELP_SENTINEL);
            }
            Control::Whitespace(c) => {
                // env.c: these undocumented options exist only to catch
                // `#!/usr/bin/env -i cmd` (argv[1] == "-i cmd").
                let _ = writeln!(io.stderr, "env: invalid option -- '{c}'");
                let _ = writeln!(
                    io.stderr,
                    "env: {}",
                    tr!(
                        ctx,
                        "command.env.error.shebang_hint",
                        "use -[v]S to pass options in shebang lines"
                    )
                );
                let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "env"));
                return Err(125);
            }
            Control::Usage(msg) => {
                let _ = winux_core::usage_error(ctx, io, "env", &msg);
                return Err(125);
            }
        }
        i += 1;
    }
    Ok((cfg, positionals))
}

/// Returned by `scan` when --help/--version already wrote the answer; the
/// caller turns it into status 0. Distinct from a real failure status.
const HELP_SENTINEL: u32 = u32::MAX;

fn scan_short(
    arg: &str,
    i: &mut usize,
    stream: &[String],
    cfg: &mut Config,
    ctx: &Ctx,
    io: &mut Io,
) -> Result<Control, u32> {
    let chars: Vec<char> = arg.chars().skip(1).collect();
    let mut ci = 0usize;
    while ci < chars.len() {
        let c = chars[ci];
        if is_c_space(c) {
            return Ok(Control::Whitespace(c));
        }
        let Some((name, shape)) = short_shape(c) else {
            return Ok(Control::Usage(argopt::invalid_option(ctx, &c.to_string())));
        };
        match shape {
            ValueShape::None => {
                apply_flag(cfg, name);
                ci += 1;
            }
            ValueShape::Required => {
                let attached: String = chars[ci + 1..].iter().collect();
                let value = if !attached.is_empty() {
                    attached
                } else {
                    *i += 1;
                    stream.get(*i).cloned().ok_or_else(|| {
                        let msg = argopt::short_option_requires_argument(ctx, &c.to_string());
                        let _ = winux_core::usage_error(ctx, io, "env", &msg);
                        125u32
                    })?
                };
                return Ok(Control::Value(name, value));
            }
            ValueShape::Optional => ci += 1,
        }
    }
    Ok(Control::Done)
}

fn apply_flag(cfg: &mut Config, name: &str) {
    match name {
        "ignore-environment" => cfg.ignore_environment = true,
        "null" => cfg.null_terminated = true,
        "debug" => cfg.debug = true,
        // Accepted and ignored (Windows boundary, module header).
        "list-signal-handling" | "signal" => {}
        _ => {}
    }
}

fn apply_value(cfg: &mut Config, name: &str, value: String) {
    match name {
        "unset" => cfg.unset.push(value),
        "chdir" => cfg.chdir = Some(value),
        "argv0" => cfg.argv0 = Some(value),
        "file" => cfg.env_file = Some(value),
        // split-string is handled by the scanner.
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Environment assembly
// ---------------------------------------------------------------------------

/// GNU putenv semantics on an ordered pair list: an existing name is
/// replaced in place, a new name appends.
fn set_entry(entries: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some(slot) = entries.iter_mut().find(|(n, _)| n == name) {
        slot.1 = value.to_string();
    } else {
        entries.push((name.to_string(), value.to_string()));
    }
}

/// The `.env` loader behind the WinuxCmd `-f/--file` extension (the 1.x
/// body's read_env_file): UTF-8 BOM stripped, `#` comments and blank lines
/// skipped, `NAME = VALUE` trimmed on both sides of key and value, and
/// repeated keys replacing in place.
fn read_env_file(path: &str, ctx: &Ctx) -> Result<Vec<(String, String)>, String> {
    let resolved = normalize_operand(ctx.env, &ctx.cwd, path);
    let resolved = std::path::Path::new(&resolved);
    let resolved = if resolved.is_absolute() {
        resolved.to_path_buf()
    } else {
        // normalize_operand leaves a relative spelling untouched; resolve it
        // against the explicit cwd, never the process cwd.
        ctx.cwd.join(resolved)
    };
    let bytes = std::fs::read(&resolved).map_err(|e| {
        // A directory opens as ERROR_ACCESS_DENIED on Windows, so the
        // classification must come from the path type first; the 1.x body
        // reported "Is a directory" for the same operand.
        let reason = if std::fs::metadata(&resolved)
            .map(|m| m.is_dir())
            .unwrap_or(false)
        {
            "Is a directory"
        } else if e.raw_os_error() == Some(5) {
            "Permission denied"
        } else {
            "No such file or directory"
        };
        format!("cannot read env file '{path}': {reason}")
    })?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if let Some(stripped) = text.strip_prefix('\u{feff}') {
        text = stripped.to_string();
    }
    let mut vars: Vec<(String, String)> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim_matches(|c| c == ' ' || c == '\t' || c == '\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = line.split_once('=') {
            let name = name.trim_matches(|c| c == ' ' || c == '\t' || c == '\r');
            let value = value.trim_matches(|c| c == ' ' || c == '\t' || c == '\r');
            if !name.is_empty() {
                set_entry(&mut vars, name, value);
            }
        }
    }
    Ok(vars)
}

/// The ordered environ env hands to its child (and prints). Order is the
/// observable contract: inherited order, then `-f` assignments, then `-u`
/// removals, then command-line assignments.
fn build_environment(cfg: &Config, ctx: &Ctx, io: &mut Io) -> Result<Vec<(String, String)>, u32> {
    let mut entries: Vec<(String, String)> = Vec::new();
    if cfg.ignore_environment {
        if cfg.debug {
            let _ = writeln!(io.stderr, "cleaning environ");
        }
    } else {
        for (k, v) in ctx.env.entries() {
            let name = k.to_string_lossy().into_owned();
            // The Win32 "=C:" per-drive pseudo-variables are not POSIX
            // environment variables; GNU never sees them.
            if name.is_empty() || name.starts_with('=') {
                continue;
            }
            set_entry(&mut entries, &name, &v.to_string_lossy());
        }
    }

    // [WinuxCmd -f] file assignments apply before -u and the command-line
    // assignments (the 1.x order pinned by env_file_applies_before_unset_*).
    if let Some(path) = &cfg.env_file {
        match read_env_file(path, ctx) {
            Ok(vars) => {
                for (name, value) in vars {
                    if cfg.debug {
                        let _ = writeln!(io.stderr, "setenv:   {name}={value}");
                    }
                    set_entry(&mut entries, &name, &value);
                }
            }
            Err(msg) => {
                let _ = writeln!(io.stderr, "env: {msg}");
                return Err(1);
            }
        }
    }

    if !cfg.ignore_environment {
        // [GNU] unset_envvars(): glibc unsetenv rejects the empty name and
        // any name containing '=' with EINVAL -> 125.
        for name in &cfg.unset {
            if name.is_empty() || name.contains('=') {
                let _ = writeln!(
                    io.stderr,
                    "env: cannot unset {}: Invalid argument",
                    quote(name)
                );
                return Err(125);
            }
            if cfg.debug {
                let _ = writeln!(io.stderr, "unset:    {name}");
            }
            entries.retain(|(n, _)| n != name);
        }
    }

    for (name, value) in &cfg.assignments {
        if cfg.debug {
            let _ = writeln!(io.stderr, "setenv:   {name}={value}");
        }
        set_entry(&mut entries, name, value);
    }
    Ok(entries)
}

fn print_environment(
    entries: &[(String, String)],
    null_terminated: bool,
    io: &mut Io,
) -> std::io::Result<()> {
    let sep: &[u8] = if null_terminated { b"\0" } else { b"\n" };
    for (name, value) in entries {
        io.stdout.write_all(name.as_bytes())?;
        io.stdout.write_all(b"=")?;
        io.stdout.write_all(value.as_bytes())?;
        io.stdout.write_all(sep)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Child launch with an ordered environment block
// ---------------------------------------------------------------------------

/// The assembled environment as an [`EnvSource`], so the shared child
/// resolver searches the PATH this invocation installs (execvp's contract)
/// and matches names case-insensitively like the Win32 block.
struct AssembledEnv {
    entries: Vec<(String, String)>,
}

impl EnvSource for AssembledEnv {
    fn get(&self, key: &str) -> Option<OsString> {
        self.entries
            .iter()
            .find(|(k, _)| {
                if cfg!(windows) {
                    k.eq_ignore_ascii_case(key)
                } else {
                    k == key
                }
            })
            .map(|(_, v)| OsString::from(v))
    }
    fn entries(&self) -> Vec<(OsString, OsString)> {
        self.entries
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }
}

/// GNU's execvp failure report: `env: 'CMD': <strerror>`, plus the shebang
/// hint for a whitespace-bearing not-found operand (env.c:896-899).
fn report_exec_error(ctx: &Ctx, io: &mut Io, command: &str, status: u32, reason: &str) {
    let _ = writeln!(
        io.stderr,
        "env: {}",
        tr!(
            ctx,
            "command.env.error.exec_failed",
            "{command}: {reason}",
            command = quote(command),
            reason = reason
        )
    );
    if status == 127 && command.chars().any(is_c_space) {
        let _ = writeln!(
            io.stderr,
            "env: {}",
            tr!(
                ctx,
                "command.env.error.shebang_hint",
                "use -[v]S to pass options in shebang lines"
            )
        );
    }
}

/// Map a resolver outcome to GNU's execvp status/reason pair.
fn classify(resolve: &ChildResolve) -> Option<(u32, &'static str)> {
    match resolve {
        ChildResolve::Found(_) => None,
        ChildResolve::NotFound => Some((127, "No such file or directory")),
        ChildResolve::NotExecutable | ChildResolve::NotADirectory => {
            Some((126, "Permission denied"))
        }
        ChildResolve::BadFormat => Some((126, "Exec format error")),
    }
}

fn run_child(
    cfg: &Config,
    entries: &[(String, String)],
    ctx: &Ctx,
    io: &mut Io,
) -> Result<u32, u32> {
    // ---- -C: resolve the directory, trace it, fail 125 (env.c chdir) ----
    let mut workdir: Option<String> = None;
    if let Some(dir) = &cfg.chdir {
        if cfg.debug {
            let _ = writeln!(io.stderr, "chdir:    {}", quoteaf(dir));
        }
        let resolved = normalize_operand(ctx.env, &ctx.cwd, dir);
        let problem = match std::fs::metadata(&resolved) {
            Ok(meta) if meta.is_dir() => None,
            Ok(_) => Some("Not a directory"),
            Err(_) => Some("No such file or directory"),
        };
        if let Some(reason) = problem {
            let _ = writeln!(
                io.stderr,
                "env: {}",
                tr!(
                    ctx,
                    "command.env.error.chdir_failed",
                    "cannot change directory to {dir}: {reason}",
                    dir = quoteaf(dir),
                    reason = reason
                )
            );
            return Err(125);
        }
        workdir = Some(resolved);
    }

    // ---- debug traces (argv0, then executing + quoted args) ----
    if cfg.debug {
        if let Some(a0) = &cfg.argv0 {
            let _ = writeln!(io.stderr, "argv0:     '{}'", a0);
        }
        let _ = writeln!(io.stderr, "executing: {}", cfg.command[0]);
        let arg0 = cfg.argv0.clone().unwrap_or_else(|| cfg.command[0].clone());
        let _ = writeln!(io.stderr, "   arg[0]= {}", quote(&arg0));
        for (idx, arg) in cfg.command.iter().enumerate().skip(1) {
            let _ = writeln!(io.stderr, "   arg[{idx}]= {}", quote(arg));
        }
    }

    // ---- resolve through the shared chain, against the new environment ----
    let assembled = AssembledEnv {
        entries: entries.to_vec(),
    };
    let resolve_cwd = workdir
        .as_ref()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ctx.cwd.clone());
    let resolve_ctx = Ctx::new(resolve_cwd, &assembled);

    let command = cfg.command[0].clone();
    // With -C, an explicit relative operand names a path in the new
    // directory (GNU chdirs, then execvp's the operand as spelled).
    let lookup = match (&workdir, command.contains('/') || command.contains('\\')) {
        (Some(dir), true) if !is_rooted(&command) => {
            format!("{dir}/{}", command.trim_start_matches(['/', '\\']))
        }
        _ => command.clone(),
    };

    let resolved = resolve_child(&lookup, &resolve_ctx);
    // #1848: glibc execvp's ENOEXEC retry. The operand resolved to an
    // existing regular file no format in the chain can run (no MZ magic, no
    // `#!` line): GNU env executes it through /bin/sh — the face a native
    // launcher's `env <hook>` call lands on for a shebang-less git hook.
    // The shell resolves through the same chain a shebang interpreter
    // takes; a host with no sh at all keeps the historical 126 verdict.
    let resolved = match resolved {
        ChildResolve::BadFormat => resolve_execvp_sh_fallback(&lookup, &resolve_ctx),
        resolved => resolved,
    };
    if let Some((status, reason)) = classify(&resolved) {
        report_exec_error(ctx, io, &command, status, reason);
        return Err(status);
    }
    let ChildResolve::Found(launch) = resolved else {
        unreachable!("classify covered every non-Found variant")
    };
    let args: Vec<String> = cfg.command[1..].to_vec();
    let exec_argv0 = cfg.argv0.clone().unwrap_or_else(|| command.clone());
    #[cfg(windows)]
    let launch_shape = exec_argv(&launch, &exec_argv0, &args, &assembled);
    #[cfg(windows)]
    let result = spawn_ordered(&launch_shape, entries, workdir.as_deref());
    #[cfg(unix)]
    let result = spawn_ordered_unix(&launch, &exec_argv0, &args, entries, &resolve_ctx.cwd);
    result.map_err(|(status, reason)| {
        report_exec_error(ctx, io, &command, status, reason);
        status
    })
}

#[cfg(unix)]
fn spawn_ordered_unix(
    launch: &ChildLaunch<std::path::PathBuf>,
    argv0: &str,
    args: &[String],
    entries: &[(String, String)],
    cwd: &std::path::Path,
) -> Result<u32, (u32, &'static str)> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let (program, argv_bytes): (CString, Vec<CString>) = match launch {
        ChildLaunch::Image(path) => {
            let prog = CString::new(path.as_os_str().as_bytes())
                .map_err(|_| (127, "No such file or directory"))?;
            let mut av = Vec::with_capacity(1 + args.len());
            av.push(CString::new(argv0.as_bytes()).map_err(|_| (126, "Permission denied"))?);
            for a in args {
                av.push(CString::new(a.as_bytes()).map_err(|_| (126, "Permission denied"))?);
            }
            (prog, av)
        }
        ChildLaunch::Batch(path) => {
            let prog =
                CString::new(path.as_bytes()).map_err(|_| (127, "No such file or directory"))?;
            let mut av = Vec::with_capacity(1 + args.len());
            av.push(CString::new(argv0.as_bytes()).map_err(|_| (126, "Permission denied"))?);
            for a in args {
                av.push(CString::new(a.as_bytes()).map_err(|_| (126, "Permission denied"))?);
            }
            (prog, av)
        }
        ChildLaunch::Script { argv } => {
            let first = argv.first().map_or("", String::as_str);
            let prog =
                CString::new(first.as_bytes()).map_err(|_| (127, "No such file or directory"))?;
            let mut av = Vec::with_capacity(argv.len() + args.len());
            for a in argv {
                av.push(CString::new(a.as_bytes()).map_err(|_| (126, "Permission denied"))?);
            }
            for a in args {
                av.push(CString::new(a.as_bytes()).map_err(|_| (126, "Permission denied"))?);
            }
            (prog, av)
        }
    };
    let cwd_c =
        CString::new(cwd.as_os_str().as_bytes()).map_err(|_| (125, "No such file or directory"))?;
    let env_c: Vec<CString> = entries
        .iter()
        .map(|(k, v)| CString::new(format!("{k}={v}")))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| (126, "Invalid argument"))?;

    let mut argv_ptrs: Vec<*const libc::c_char> = argv_bytes.iter().map(|s| s.as_ptr()).collect();
    argv_ptrs.push(std::ptr::null());
    let mut env_ptrs: Vec<*const libc::c_char> = env_c.iter().map(|s| s.as_ptr()).collect();
    env_ptrs.push(std::ptr::null());

    // O_CLOEXEC pipe carries the raw errno back if chdir/execve fails in child.
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err((126, "Permission denied"));
    }

    let pid = unsafe { libc::fork() };
    if pid < 0 {
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
        return Err((126, "Permission denied"));
    }
    if pid == 0 {
        unsafe {
            libc::close(fds[0]);
            if libc::chdir(cwd_c.as_ptr()) != 0 {
                let err = *libc::__errno_location();
                libc::write(
                    fds[1],
                    &err as *const libc::c_int as *const libc::c_void,
                    std::mem::size_of::<libc::c_int>(),
                );
                libc::_exit(125);
            }
            // Restore default SIGPIPE disposition for the child; parent keeps its own.
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
            libc::execve(program.as_ptr(), argv_ptrs.as_ptr(), env_ptrs.as_ptr());
            let err = *libc::__errno_location();
            libc::write(
                fds[1],
                &err as *const libc::c_int as *const libc::c_void,
                std::mem::size_of::<libc::c_int>(),
            );
            libc::_exit(127);
        }
    }

    unsafe { libc::close(fds[1]) };
    let mut err_buf = [0u8; std::mem::size_of::<libc::c_int>()];
    let mut got = 0usize;
    let mut pipe_err = false;
    while got < err_buf.len() {
        let n = unsafe {
            libc::read(
                fds[0],
                err_buf[got..].as_mut_ptr() as *mut libc::c_void,
                err_buf.len() - got,
            )
        };
        if n > 0 {
            got += n as usize;
        } else if n == 0 {
            break;
        } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        } else {
            pipe_err = true;
            break;
        }
    }
    unsafe { libc::close(fds[0]) };

    let mut status: libc::c_int = 0;
    let waited = loop {
        let w = unsafe { libc::waitpid(pid, &mut status, 0) };
        if w < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        break w;
    };

    if got == err_buf.len() {
        let err = libc::c_int::from_ne_bytes(err_buf);
        if waited == pid && libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 125 {
            return Err((
                125,
                if err == libc::ENOENT {
                    "No such file or directory"
                } else {
                    "Permission denied"
                },
            ));
        }
        return Err(if err == libc::ENOENT {
            (127, "No such file or directory")
        } else {
            (126, "Permission denied")
        });
    }
    if pipe_err || waited != pid {
        return Err((126, "Permission denied"));
    }
    if libc::WIFEXITED(status) {
        Ok(libc::WEXITSTATUS(status) as u32)
    } else if libc::WIFSIGNALED(status) {
        Ok((128 + libc::WTERMSIG(status)) as u32)
    } else {
        Ok(126)
    }
}

fn is_rooted(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with('/') || name.starts_with('\\') || (bytes.len() >= 2 && bytes[1] == b':')
}

/// `(image, argv)` for one resolved launch, keeping the caller's argv[0]
/// spelling (or `-a`'s operand) exactly as GNU execvp passes argv.
fn exec_argv(launch: &ChildLaunch<String>, argv0: &str, args: &[String], env: &AssembledEnv) -> Launched {
    match launch {
        ChildLaunch::Image(path) => {
            let mut argv = vec![argv0.to_string()];
            argv.extend(args.iter().cloned());
            Launched {
                image: path.clone(),
                command_line: build_command_line(&argv),
            }
        }
        ChildLaunch::Batch(path) => {
            let comspec = comspec(env);
            let mut inner = quote_windows_arg(path);
            for a in args {
                inner.push(' ');
                inner.push_str(&quote_windows_arg(a));
            }
            // cmd /d /s /c "<inner>": the quoted inner command is built
            // HERE, once, because spawn_ordered hands CreateProcess the
            // command line verbatim. Re-quoting it there double-quoted the
            // path (the "\"C:\...\x.cmd\"" regression the childproc matrix
            // caught).
            Launched {
                image: comspec,
                command_line: format!("/d /s /c \"{inner}\""),
            }
        }
        ChildLaunch::Script { argv } => {
            let head = argv.first().cloned().unwrap_or_default();
            let mut tokens: Vec<String> = argv.iter().skip(1).cloned().collect();
            tokens.extend(args.iter().cloned());
            let ext = extension_of(&head);
            if ext == ".cmd" || ext == ".bat" {
                let comspec = comspec(env);
                let mut inner = quote_windows_arg(&head);
                for a in &tokens {
                    inner.push(' ');
                    inner.push_str(&quote_windows_arg(a));
                }
                Launched {
                    image: comspec,
                    command_line: format!("/d /s /c \"{inner}\""),
                }
            } else {
                let mut full = vec![head.clone()];
                full.extend(tokens);
                Launched {
                    image: head,
                    command_line: build_command_line(&full),
                }
            }
        }
    }
}

/// One child launch as CreateProcessW wants it: the image path and the
/// command line, already quoted.
struct Launched {
    image: String,
    command_line: String,
}

/// Quote and join argv into one Windows command line.
fn build_command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

fn comspec(env: &AssembledEnv) -> String {
    win32_env_get(env, "COMSPEC")
        .map(|v| v.to_string_lossy().into_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "cmd.exe".to_string())
}

fn extension_of(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let slash = lower.rfind(['/', '\\']);
    match lower.rfind('.') {
        Some(dot) if slash.is_none_or(|s| dot > s) => lower[dot..].to_string(),
        _ => String::new(),
    }
}

#[cfg(windows)]
fn spawn_ordered(
    launch: &Launched,
    entries: &[(String, String)],
    dir: Option<&str>,
) -> Result<u32, (u32, &'static str)> {
    use std::ffi::c_void;

    type Handle = *mut c_void;

    #[repr(C)]
    struct StartupInfoW {
        cb: u32,
        lp_reserved: *mut u16,
        lp_desktop: *mut u16,
        lp_title: *mut u16,
        dw_x: u32,
        dw_y: u32,
        dw_x_size: u32,
        dw_y_size: u32,
        dw_x_count_chars: u32,
        dw_y_count_chars: u32,
        dw_fill_attribute: u32,
        dw_flags: u32,
        w_show_window: u16,
        cb_reserved2: u16,
        lp_reserved2: *mut u8,
        h_std_input: Handle,
        h_std_output: Handle,
        h_std_error: Handle,
    }

    #[repr(C)]
    struct ProcessInformation {
        h_process: Handle,
        h_thread: Handle,
        dw_process_id: u32,
        dw_thread_id: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateProcessW(
            app: *const u16,
            cmd: *mut u16,
            process_attrs: *mut c_void,
            thread_attrs: *mut c_void,
            inherit: i32,
            flags: u32,
            env: *const c_void,
            dir: *const u16,
            si: *mut StartupInfoW,
            pi: *mut ProcessInformation,
        ) -> i32;
        fn GetStdHandle(which: u32) -> Handle;
        fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
        fn GetExitCodeProcess(h: Handle, code: *mut u32) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }

    const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn env_block(entries: &[(String, String)]) -> Vec<u16> {
        let mut block: Vec<u16> = Vec::new();
        for (name, value) in entries {
            // A Windows block cannot carry an empty name; GNU forwards one
            // through putenv (documented divergence: env's own listing keeps
            // it, the child block does not).
            if name.is_empty() {
                continue;
            }
            block.extend(wide(name));
            block.push(b'=' as u16);
            block.extend(wide(value));
            block.push(0);
        }
        block.push(0);
        if block.len() == 1 {
            // #1837: a one-NUL block is the degenerate edge of the format;
            // emit the canonical empty pair so the launch does not fail with
            // ERROR_INVALID_PARAMETER.
            block.push(0);
        }
        block
    }

    let image_w: Vec<u16> = wide(&launch.image)
        .into_iter()
        .chain(std::iter::once(0))
        .collect();
    let mut cmd_w: Vec<u16> = wide(&launch.command_line);
    cmd_w.push(0);
    let block = env_block(entries);
    let dir_w: Option<Vec<u16>> =
        dir.map(|d| wide(d).into_iter().chain(std::iter::once(0)).collect());

    let mut si: StartupInfoW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<StartupInfoW>() as u32;
    si.dw_flags = STARTF_USESTDHANDLES;
    unsafe {
        si.h_std_input = GetStdHandle(STD_INPUT_HANDLE);
        si.h_std_output = GetStdHandle(STD_OUTPUT_HANDLE);
        si.h_std_error = GetStdHandle(STD_ERROR_HANDLE);
    }
    let mut pi: ProcessInformation = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(
            image_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            CREATE_UNICODE_ENVIRONMENT,
            block.as_ptr() as *const c_void,
            dir_w.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
            &mut si,
            &mut pi,
        )
    };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        let code = err.raw_os_error().unwrap_or(0) as u32;
        let (status, reason) = match code {
            2 | 3 => (127, "No such file or directory"),
            5 => (126, "Permission denied"),
            _ => (126, "Permission denied"),
        };
        return Err((status, reason));
    }
    let mut code: u32 = 0;
    unsafe {
        WaitForSingleObject(pi.h_process, INFINITE);
        GetExitCodeProcess(pi.h_process, &mut code);
        CloseHandle(pi.h_process);
        CloseHandle(pi.h_thread);
    }
    Ok(code)
}

// ---------------------------------------------------------------------------
// Entry
// ---------------------------------------------------------------------------

pub fn env_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let (mut cfg, positionals) = match scan(args, io, ctx) {
        Ok(pair) => pair,
        Err(HELP_SENTINEL) => return Ok(0),
        Err(status) => return Ok(status),
    };

    // ---- GNU's operand walk (operands in argv order) ----
    let mut iter = positionals.into_iter();
    let mut rest: Vec<String> = Vec::new();
    // A single leading `-` operand implies -i (env.c checks argv[optind]).
    if let Some(first) = iter.next() {
        if first == "-" {
            cfg.ignore_environment = true;
        } else {
            rest.push(first);
        }
    }
    rest.extend(iter);
    let mut rest = rest.into_iter();
    // Consecutive NAME=VALUE operands, then the command and its argv. `=x`
    // (empty name) is an assignment: glibc putenv performs no validation.
    while let Some(token) = rest.next() {
        match token.split_once('=') {
            Some((name, value)) if !name.is_empty() => {
                cfg.assignments.push((name.to_string(), value.to_string()));
            }
            _ if token.starts_with('=') => {
                cfg.assignments
                    .push((String::new(), token[1..].to_string()));
            }
            _ => {
                cfg.command.push(token);
                cfg.command.extend(rest);
                break;
            }
        }
    }

    // ---- usage gates, in env.c's order ----
    if cfg.null_terminated && !cfg.command.is_empty() {
        let _ = winux_core::usage_error(ctx, io, "env", "cannot specify --null (-0) with command");
        return Ok(125);
    }
    if cfg.chdir.is_some() && cfg.command.is_empty() {
        let _ = winux_core::usage_error(ctx, io, "env", "must specify command with --chdir (-C)");
        return Ok(125);
    }
    if cfg.argv0.is_some() && cfg.command.is_empty() {
        let _ = winux_core::usage_error(ctx, io, "env", "must specify command with --argv0 (-a)");
        return Ok(125);
    }

    let entries = match build_environment(&cfg, ctx, io) {
        Ok(entries) => entries,
        Err(status) => return Ok(status),
    };

    if cfg.command.is_empty() {
        print_environment(&entries, cfg.null_terminated, io)?;
        return Ok(0);
    }
    match run_child(&cfg, &entries, ctx, io) {
        Ok(status) => Ok(status),
        Err(status) => Ok(status),
    }
}

#[cfg(test)]
mod tests {
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
        let rc = super::env_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn ignore_environment_keeps_assignment_order() {
        let mut sc = ScratchCtx::new("env-i");
        sc.env.set("LEAK", "must-not-appear");
        let (rc, out, err) = run(&sc, &["-i", "B=2", "A=1"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "B=2\nA=1\n");
        assert!(!out.contains("LEAK"));
        // a repeated assignment replaces in place (putenv semantics)
        let (rc, out, _) = run(&sc, &["--ignore-environment", "X=1", "Y=2", "X=3"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "X=3\nY=2\n");
    }

    #[test]
    fn unset_removes_inherited_names_and_is_skipped_under_ignore() {
        let mut sc = ScratchCtx::new("env-u");
        sc.env.set("DROP", "1");
        sc.env.set("KEEP", "1");
        let (rc, out, err) = run(&sc, &["-u", "DROP", "KEEP=2"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "KEEP=2\n");
        // GNU validates -u only where it unsets: -i keeps -u inert.
        let (rc, out, err) = run(&sc, &["-i", "-u", "A=B"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "");
        // ... without -i the name is rejected, exit 125.
        let (rc, out, err) = run(&sc, &["-u", "A=B", "KEEP=2"]);
        assert_eq!(rc, 125);
        assert_eq!(out, "");
        assert!(
            err.contains("env: cannot unset 'A=B': Invalid argument"),
            "err={err:?}"
        );
        let (rc, _, err) = run(&sc, &["-u", ""]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("cannot unset '': Invalid argument"),
            "err={err:?}"
        );
    }

    #[test]
    fn null_separator_and_its_command_guard() {
        let sc = ScratchCtx::new("env-0");
        let (rc, out, _) = run(&sc, &["-i", "-0", "A=1", "B=2"]);
        assert_eq!(rc, 0);
        assert_eq!(out.as_bytes(), b"A=1\0B=2\0");
        let (rc, out, err) = run(&sc, &["-i", "-0", "A=1", "nosuchcmd-env-xyz"]);
        assert_eq!(rc, 125);
        assert_eq!(out, "");
        assert!(
            err.contains("env: cannot specify --null (-0) with command"),
            "err={err:?}"
        );
        assert!(
            err.contains("Try 'env --help' for more information."),
            "err={err:?}"
        );
    }

    #[test]
    fn chdir_requires_a_command_and_reports_a_missing_directory() {
        let mut sc = ScratchCtx::new("env-C");
        std::fs::create_dir_all(sc.path("work")).unwrap();
        let (rc, out, err) = run(&sc, &["-i", "-C", "work"]);
        assert_eq!(rc, 125);
        assert_eq!(out, "");
        assert!(
            err.contains("env: must specify command with --chdir (-C)"),
            "err={err:?}"
        );
        let (rc, out, err) = run(&sc, &["-i", "-C", "missing", "nosuchcmd-env-xyz"]);
        assert_eq!(rc, 125);
        assert_eq!(out, "");
        assert!(
            err.contains("env: cannot change directory to 'missing': No such file or directory"),
            "err={err:?}"
        );
    }

    #[test]
    fn split_string_quotes_escapes_and_comments() {
        let sc = ScratchCtx::new("env-S");
        // quoting, the C escapes, \c, and a comment in one split
        let (rc, out, err) = run(&sc, &["-i", "-S", "A='x y' B=\"p\\tq\" C=1\\c D=2"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "A=x y\nB=p\tq\nC=1\n");
        // \_ splits outside double quotes and becomes a space inside them
        let (rc, out, _) = run(&sc, &["-i", "-S", "A=1\\_B=2"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=1\nB=2\n");
        let (rc, out, _) = run(&sc, &["-i", "-S", "A=\"x\\_y\""]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=x y\n");
        // '#' mid-token is literal; at a token start it ends the string
        let (rc, out, _) = run(&sc, &["-i", "-S", "A=x#y"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=x#y\n");
        let (rc, out, _) = run(&sc, &["-i", "-S", "A=1 # B=2"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=1\n");
        // a single-quoted $ is literal; ${VAR} reads the caller's env
        let mut sc2 = ScratchCtx::new("env-S-var");
        sc2.env.set("GVAR", "v1");
        let (rc, out, _) = run(&sc2, &["-i", "-S", "A='${GVAR}' B=${GVAR} C=${NOPE}"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=${GVAR}\nB=v1\nC=\n");
        // a defined-empty ${VAR} still starts a token (GNU getenv() != NULL)
        sc2.env.set("GEMPTY", "");
        let (rc, _, err) = run(&sc2, &["-i", "-S", "${GEMPTY}"]);
        assert_eq!(rc, 127, "err={err}");
        assert!(
            err.contains("env: '': No such file or directory"),
            "err={err:?}"
        );
        // grammar errors are 125 with GNU's wording
        let (rc, _, err) = run(&sc, &["-i", "-S", "A='x"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: no terminating quote in -S string"),
            "err={err:?}"
        );
        let (rc, _, err) = run(&sc, &["-i", "-S", "A=\\q"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: invalid sequence '\\q' in -S"),
            "err={err:?}"
        );
        let (rc, _, err) = run(&sc, &["-i", "-S", "A=x\\"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: invalid backslash at end of string in -S"),
            "err={err:?}"
        );
        let (rc, _, err) = run(&sc, &["-i", "-S", "A=\"x\\cy\""]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: '\\c' must not appear in double-quoted -S string"),
            "err={err:?}"
        );
        let (rc, _, err) = run(&sc, &["-i", "-S", "A=$G"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: only ${VARNAME} expansion is supported, error at: $G"),
            "err={err:?}"
        );
    }

    #[test]
    fn split_string_restarts_the_option_scan() {
        let sc = ScratchCtx::new("env-S-restart");
        // -S re-scans its tokens from the front, so -i inside the string is
        // an env option and applies.
        let (rc, out, err) = run(&sc, &["-S", "-i A=1"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "A=1\n");
        // ... but an option after a later operand belongs to the command.
        let (rc, _, err) = run(&sc, &["-i", "-S", "A=1 -- -i"]);
        assert_eq!(rc, 127, "err={err}");
        assert!(
            err.contains("env: '--': No such file or directory"),
            "err={err:?}"
        );
    }

    #[test]
    fn option_scan_stops_at_the_first_operand() {
        let sc = ScratchCtx::new("env-stop");
        // `env -i A=1 -u A` runs the command `-u` (127), not an unset.
        let (rc, out, err) = run(&sc, &["-i", "A=1", "-u", "A"]);
        assert_eq!(rc, 127, "err={err}");
        assert_eq!(out, "");
        assert!(
            err.contains("env: '-u': No such file or directory"),
            "err={err:?}"
        );
        // an assignment ends the option scan too: --help is the command.
        let (rc, _, err) = run(&sc, &["-i", "A=1", "--help"]);
        assert_eq!(rc, 127);
        assert!(
            err.contains("env: '--help': No such file or directory"),
            "err={err:?}"
        );
        // `--` ends option processing and is consumed.
        let (rc, out, err) = run(&sc, &["-i", "--", "A=1"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "A=1\n");
        // a lone `-` is an operand that implies -i.
        let mut sc2 = ScratchCtx::new("env-dash");
        sc2.env.set("LEAK", "1");
        let (rc, out, err) = run(&sc2, &["-", "A=1"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "A=1\n");
    }

    #[test]
    fn not_found_is_127_and_a_directory_is_126() {
        let sc = ScratchCtx::new("env-status");
        let (rc, out, err) = run(&sc, &["-i", "nosuchcmd-env-xyz"]);
        assert_eq!(rc, 127);
        assert_eq!(out, "");
        assert!(
            err.contains("env: 'nosuchcmd-env-xyz': No such file or directory"),
            "err={err:?}"
        );
        // a directory operand: execvp EACCES -> 126 Permission denied
        let (rc, out, err) = run(&sc, &["-i", "./"]);
        assert_eq!(rc, 126, "err={err}");
        assert_eq!(out, "");
        assert!(err.contains("env: './': Permission denied"), "err={err:?}");
        // a whitespace-bearing not-found name gets the shebang hint
        let (rc, _, err) = run(&sc, &["-i", "a b"]);
        assert_eq!(rc, 127);
        assert!(
            err.contains("env: use -[v]S to pass options in shebang lines"),
            "err={err:?}"
        );
    }

    #[test]
    fn plain_text_file_without_any_sh_keeps_the_126_verdict() {
        // #1848: glibc's libc execvp retries a non-exec file through
        // /bin/sh, and env now makes the same retry (the shebang-less
        // script face of a native launcher's `env <hook>` call). The
        // retry resolves the shell through the shebang-interpreter chain;
        // a host with NO sh at all (this scratch: no PATH, no install
        // root, no sibling sh.exe) keeps the historical BadFormat
        // verdict, mapped to 126 "Exec format error".
        let sc = ScratchCtx::new("env-badformat");
        let plain = sc.path("plain.txt");
        std::fs::write(&plain, b"just text\n").unwrap();
        let operand = plain.to_string_lossy().into_owned();
        let (rc, _, err) = run(&sc, &["-i", &operand]);
        assert_eq!(rc, 126, "err={err}");
        assert!(err.contains("Exec format error"), "err={err:?}");
    }

    #[cfg(windows)]
    #[test]
    fn shebangless_script_takes_the_sh_fallback_when_a_sh_resolves() {
        // #1848, positive face: with a sh resolvable through PATH, the
        // BadFormat verdict becomes a launch — [sh, script, args...].
        // The scratch only holds a fake MZ image, so the spawn itself
        // fails (ERROR_BAD_EXE_FORMAT -> 126 "Permission denied"), but
        // the DISTINCT diagnostic proves env left the resolver's
        // BadFormat verdict and reached CreateProcess with the fallback
        // launch (a host without any sh keeps "Exec format error" — the
        // companion pin above).
        let mut sc = ScratchCtx::new("env-sh-fallback");
        let path = sc.path("pathdir");
        std::fs::create_dir_all(&path).unwrap();
        let sh = path.join("sh.exe");
        std::fs::write(&sh, b"MZ\x90\x00fake-image").unwrap();
        // No -i here: the fallback resolves the shell through the NEW
        // environment (GNU execvp's after installing the env), so PATH
        // must survive to carry the sh leaf.
        sc.env.set("PATH", &path.to_string_lossy());
        let plain = sc.path("hook");
        std::fs::write(&plain, b"echo ran > hook.out\n").unwrap();
        let operand = plain.to_string_lossy().into_owned();
        let (rc, _, err) = run(&sc, &[&operand, "tail-arg"]);
        assert_eq!(rc, 126, "err={err}");
        assert!(err.contains("Permission denied"), "err={err:?}");
        assert!(!err.contains("Exec format error"), "err={err:?}");
    }

    /// The `--help` face, pinned byte-for-byte against the pristine GNU
    /// coreutils 9.4 oracle capture in `tests/data/env-help.txt`
    /// (`env env --help`, LC_ALL=C). Regenerate it, never hand-edit it:
    ///
    /// ```text
    /// wsl.exe -e sh -c 'LC_ALL=C env env --help' > \
    ///     rust2/crates/winux-cmds/tests/data/env-help.txt
    /// ```
    ///
    /// The capture is 1758 bytes (md5 ce335988e5eba5076c8053a4f6493e46)
    /// and includes the trailing online-help footer, so this assertion covers
    /// the body and the footer as one string -- a dropped `Exit status:`
    /// block or a reworded `-C` line cannot pass review-by-eyeball again.
    const ENV_HELP_ORACLE: &str = include_str!("../tests/data/env-help.txt");

    #[test]
    fn help_and_version_print_the_probed_gnu_text() {
        let sc = ScratchCtx::new("env-hv");
        let (rc, out, err) = run(&sc, &["--help"]);
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        // byte-for-byte, body AND footer
        assert_eq!(out, ENV_HELP_ORACLE);
        // keep the two load-bearing lines named, so a regenerated capture that
        // silently lost them is still caught
        assert!(out.contains("  -C, --chdir=DIR      change working directory to DIR\n"));
        assert!(out.contains(
            "Exit status:\n  125  if the env command itself fails\n  126  if COMMAND is found but cannot be invoked\n  127  if COMMAND cannot be found\n  -    the exit status of COMMAND otherwise\n"
        ));
        assert!(out.ends_with("info '(coreutils) env invocation'\n"));
        let (rc, out, _) = run(&sc, &["--version"]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("env (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by Richard Mlynarik, David MacKenzie, and Assaf Gordon.\n"));
    }

    #[test]
    fn getopt_diagnostics_match_gnu() {
        let sc = ScratchCtx::new("env-getopt");
        let (rc, _, err) = run(&sc, &["--bogus"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: unrecognized option '--bogus'"),
            "err={err:?}"
        );
        let (rc, _, err) = run(&sc, &["--ignore"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains(
                "env: option '--ignore' is ambiguous; possibilities: '--ignore-environment' '--ignore-signal'"
            ),
            "err={err:?}"
        );
        // an unambiguous abbreviation resolves (--unse = --unset); -A is the
        // value and there is no command, so the listing is empty.
        let (rc, out, _) = run(&sc, &["-i", "--unse", "-A"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "");
        let (rc, _, err) = run(&sc, &["-u"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: option requires an argument -- 'u'"),
            "err={err:?}"
        );
        let (rc, _, err) = run(&sc, &["--null=x"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("env: option '--null' doesn't allow an argument"),
            "err={err:?}"
        );
        // the shebang-misuse shape: `-i cmd` arriving as one token
        let (rc, _, err) = run(&sc, &["-i cmd"]);
        assert_eq!(rc, 125);
        assert!(err.contains("env: invalid option -- ' '"), "err={err:?}");
        assert!(
            err.contains("env: use -[v]S to pass options in shebang lines"),
            "err={err:?}"
        );
        // bundled flags, and -u attached in a cluster
        let (rc, out, _) = run(&sc, &["-i0", "A=1"]);
        assert_eq!(rc, 0);
        assert_eq!(out.as_bytes(), b"A=1\0");
        // an attached value in a cluster: -uA is --unset=A before operands
        let (rc, out, _) = run(&sc, &["-iu", "A", "B=2"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "B=2\n");
        // --unset=NAME long form leaves the name unset in the listing
        let (rc, out, _) = run(&sc, &["-i", "--unset=A", "A=1"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=1\n");
    }

    #[test]
    fn env_file_extension_and_argv0_without_command_guards() {
        let mut sc = ScratchCtx::new("env-file");
        std::fs::write(sc.path("vars.env"), b"A=1\n#c\nB = spaced\nEMPTY=\n").unwrap();
        let (rc, out, err) = run(&sc, &["-i", "-f", "vars.env"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "A=1\nB=spaced\nEMPTY=\n");
        // Under -i the -u names are inert (GNU calls unset_envvars() only on
        // the inherited block), so the file's A survives.
        let (rc, out, _) = run(&sc, &["-i", "-f", "vars.env", "-u", "A", "B=3"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=1\nB=3\nEMPTY=\n");
        // Without -i the -u removal applies after the file load and before
        // the command-line assignments (the 1.x order): A is gone, B is 3.
        let (rc, out, _) = run(&sc, &["-f", "vars.env", "-u", "A", "B=3"]);
        assert_eq!(rc, 0);
        assert!(!out.contains("A=1"), "out={out:?}");
        assert!(out.contains("B=3"), "out={out:?}");
        assert!(out.contains("EMPTY="), "out={out:?}");
        let (rc, _, err) = run(&sc, &["-i", "-f", "missing.env"]);
        assert_eq!(rc, 1);
        assert!(
            err.contains("env: cannot read env file 'missing.env': No such file or directory"),
            "err={err:?}"
        );
        // -a without a command is a usage error here (extension guard)
        let (rc, _, err) = run(&sc, &["-i", "-a", "name"]);
        assert_eq!(rc, 125);
        assert!(
            err.contains("must specify command with --argv0 (-a)"),
            "err={err:?}"
        );
    }

    #[test]
    fn debug_traces_follow_gnu_order() {
        let mut sc = ScratchCtx::new("env-debug");
        sc.env.set("INHERITED", "1");
        let (rc, out, err) = run(&sc, &["-i", "-v", "A=1"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "A=1\n");
        assert_eq!(err, "cleaning environ\nsetenv:   A=1\n");
        // without -i the unset trace precedes setenv, and inherited entries
        // are listed in the block's order.
        let (_, _, err) = run(&sc, &["-v", "-u", "INHERITED", "A=1"]);
        assert_eq!(err, "unset:    INHERITED\nsetenv:   A=1\n");
    }

    #[test]
    fn empty_name_assignment_is_carried_into_the_listing() {
        let sc = ScratchCtx::new("env-empty-name");
        let (rc, out, err) = run(&sc, &["-i", "=x", "A=1"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "=x\nA=1\n");
        let (rc, out, _) = run(&sc, &["-i", "="]);
        assert_eq!(rc, 0);
        assert_eq!(out, "=\n");
    }

    #[test]
    fn repeated_debug_flags_are_idempotent() {
        // GNU sets one dev_debug boolean; -vv is the same as -v.
        let sc = ScratchCtx::new("env-vv");
        let (_, _, err) = run(&sc, &["-i", "-vv", "A=1"]);
        assert_eq!(err, "cleaning environ\nsetenv:   A=1\n");
        let (_, _, err2) = run(&sc, &["-i", "-v", "--debug", "A=1"]);
        assert_eq!(err, err2);
    }

    #[test]
    fn quoting_helpers_match_the_probed_shapes() {
        // quote(): always single-quoted, apostrophe backslash-escaped, and a
        // literal backslash left as one character (probed 9.4
        // `env .\not-executable`).
        assert_eq!(super::quote("abc"), "'abc'");
        assert_eq!(super::quote("a'b"), "'a\\'b'");
        assert_eq!(super::quote("a b"), "'a b'");
        assert_eq!(super::quote(".\\not-executable"), "'.\\not-executable'");
        assert_eq!(super::quote("a\tb"), "'a\\tb'");
        // quoteaf(): apostrophe with safe neighbours switches to double quotes
        assert_eq!(super::quoteaf("a'b"), "\"a'b\"");
        assert_eq!(super::quoteaf("a b"), "'a b'");
        assert_eq!(super::quoteaf("a\"b"), "'a\"b'");
        // ... and a tab leaves the quotes as a $'\t' splice
        assert_eq!(super::quoteaf("a\tb"), "'a'$'\\t''b'");
    }
}
