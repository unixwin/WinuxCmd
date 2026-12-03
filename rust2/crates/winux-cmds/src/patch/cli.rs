//! GNU patch 2.7.6 command line (`patch.c` get_some_switches): the
//! getopt_long grammar, immediate option side effects, `--help` and
//! `--version`.

use std::ffi::OsString;
use std::path::PathBuf;

use winux_core::{tr, Ctx, Io};

use super::quote::{self, QuoteStyle};
use crate::{argopt, fsutil};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DiffType {
    Context,
    Ed,
    Normal,
    Unified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoMode {
    Ignore,
    Warn,
    Fail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConflictStyle {
    Merge,
    Diff3,
}

pub(super) struct Options {
    pub backup: bool,
    pub backup_if_mismatch: bool,
    pub prefix: Option<String>,
    pub basename_prefix: Option<String>,
    pub suffix: Option<String>,
    pub diff_type: Option<DiffType>,
    /// The cwd every later file name resolves against (`-d` chdirs).
    pub cwd: PathBuf,
    pub ifdef: Option<String>,
    pub remove_empty: bool,
    pub force: bool,
    pub batch: bool,
    pub forward: bool,
    pub reverse: bool,
    pub fuzz: i64,
    pub strip: Option<i64>,
    pub get: i64,
    pub input: Option<String>,
    pub ignore_ws: bool,
    pub merge: Option<ConflictStyle>,
    pub output: Option<String>,
    pub reject_file: Option<String>,
    pub reject_format: Option<DiffType>,
    pub silent: bool,
    pub verbose: bool,
    pub set_time: bool,
    pub set_utc: bool,
    pub version_control: Option<String>,
    pub version_control_context: &'static str,
    pub debug: i64,
    pub dry_run: bool,
    pub binary: bool,
    pub posix: bool,
    pub quoting: QuoteStyle,
    pub read_only: RoMode,
    pub follow_symlinks: bool,
    pub operands: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Key {
    Short(char),
    DryRun,
    Verbose,
    Binary,
    Help,
    BackupIfMismatch,
    NoBackupIfMismatch,
    Posix,
    QuotingStyle,
    RejectFormat,
    ReadOnly,
    FollowSymlinks,
    StripTrailingSlashes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HasArg {
    No,
    Required,
    Optional,
}

struct LongOpt {
    name: &'static str,
    arg: HasArg,
    key: Key,
}

const fn lo(name: &'static str, arg: HasArg, key: Key) -> LongOpt {
    LongOpt { name, arg, key }
}

/// patch.c `longopts`, in table order (it is the order the ambiguity
/// diagnostic lists candidates in).
const LONGOPTS: &[LongOpt] = &[
    lo("backup", HasArg::No, Key::Short('b')),
    lo("prefix", HasArg::Required, Key::Short('B')),
    lo("context", HasArg::No, Key::Short('c')),
    lo("directory", HasArg::Required, Key::Short('d')),
    lo("ifdef", HasArg::Required, Key::Short('D')),
    lo("ed", HasArg::No, Key::Short('e')),
    lo("remove-empty-files", HasArg::No, Key::Short('E')),
    lo("force", HasArg::No, Key::Short('f')),
    lo("fuzz", HasArg::Required, Key::Short('F')),
    lo("get", HasArg::Required, Key::Short('g')),
    lo("input", HasArg::Required, Key::Short('i')),
    lo("ignore-whitespace", HasArg::No, Key::Short('l')),
    lo("merge", HasArg::Optional, Key::Short('m')),
    lo("normal", HasArg::No, Key::Short('n')),
    lo("forward", HasArg::No, Key::Short('N')),
    lo("output", HasArg::Required, Key::Short('o')),
    lo("strip", HasArg::Required, Key::Short('p')),
    lo("reject-file", HasArg::Required, Key::Short('r')),
    lo("reverse", HasArg::No, Key::Short('R')),
    lo("quiet", HasArg::No, Key::Short('s')),
    lo("silent", HasArg::No, Key::Short('s')),
    lo("batch", HasArg::No, Key::Short('t')),
    lo("set-time", HasArg::No, Key::Short('T')),
    lo("unified", HasArg::No, Key::Short('u')),
    lo("version", HasArg::No, Key::Short('v')),
    lo("version-control", HasArg::Required, Key::Short('V')),
    lo("debug", HasArg::Required, Key::Short('x')),
    lo("basename-prefix", HasArg::Required, Key::Short('Y')),
    lo("suffix", HasArg::Required, Key::Short('z')),
    lo("set-utc", HasArg::No, Key::Short('Z')),
    lo("dry-run", HasArg::No, Key::DryRun),
    lo("verbose", HasArg::No, Key::Verbose),
    lo("binary", HasArg::No, Key::Binary),
    lo("help", HasArg::No, Key::Help),
    lo("backup-if-mismatch", HasArg::No, Key::BackupIfMismatch),
    lo("no-backup-if-mismatch", HasArg::No, Key::NoBackupIfMismatch),
    lo("posix", HasArg::No, Key::Posix),
    lo("quoting-style", HasArg::Required, Key::QuotingStyle),
    lo("reject-format", HasArg::Required, Key::RejectFormat),
    lo("read-only", HasArg::Required, Key::ReadOnly),
    lo("follow-symlinks", HasArg::No, Key::FollowSymlinks),
];

/// patch.c `shortopts`. There is no `-q` (only `--quiet`).
const SHORTOPTS: &str = "bB:cd:D:eEfF:g:i:lmnNo:p:r:RstTuvV:x:Y:z:Z";

/// Accepted by earlier releases; matched only when spelled in full so it
/// never makes a GNU abbreviation ambiguous.
const HIDDEN: &str = "strip-trailing-slashes";

const HELP: &str = "\
Usage: patch [OPTION]... [ORIGFILE [PATCHFILE]]

Input options:

  -p NUM  --strip=NUM  Strip NUM leading components from file names.
  -F LINES  --fuzz LINES  Set the fuzz factor to LINES for inexact matching.
  -l  --ignore-whitespace  Ignore white space changes between patch and input.

  -c  --context  Interpret the patch as a context difference.
  -e  --ed  Interpret the patch as an ed script.
  -n  --normal  Interpret the patch as a normal difference.
  -u  --unified  Interpret the patch as a unified difference.

  -N  --forward  Ignore patches that appear to be reversed or already applied.
  -R  --reverse  Assume patches were created with old and new files swapped.

  -i PATCHFILE  --input=PATCHFILE  Read patch from PATCHFILE instead of stdin.

Output options:

  -o FILE  --output=FILE  Output patched files to FILE.
  -r FILE  --reject-file=FILE  Output rejects to FILE.

  -D NAME  --ifdef=NAME  Make merged if-then-else output using NAME.
  --merge  Merge using conflict markers instead of creating reject files.
  -E  --remove-empty-files  Remove output files that are empty after patching.

  -Z  --set-utc  Set times of patched files, assuming diff uses UTC (GMT).
  -T  --set-time  Likewise, assuming local time.

  --quoting-style=WORD   output file names using quoting style WORD.
    Valid WORDs are: literal, shell, shell-always, c, escape.
    Default is taken from QUOTING_STYLE env variable, or 'shell' if unset.

Backup and version control options:

  -b  --backup  Back up the original contents of each file.
  --backup-if-mismatch  Back up if the patch does not match exactly.
  --no-backup-if-mismatch  Back up mismatches only if otherwise requested.

  -V STYLE  --version-control=STYLE  Use STYLE version control.
\tSTYLE is either 'simple', 'numbered', or 'existing'.
  -B PREFIX  --prefix=PREFIX  Prepend PREFIX to backup file names.
  -Y PREFIX  --basename-prefix=PREFIX  Prepend PREFIX to backup file basenames.
  -z SUFFIX  --suffix=SUFFIX  Append SUFFIX to backup file names.

  -g NUM  --get=NUM  Get files from RCS etc. if positive; ask if negative.

Miscellaneous options:

  -t  --batch  Ask no questions; skip bad-Prereq patches; assume reversed.
  -f  --force  Like -t, but ignore bad-Prereq patches, and assume unreversed.
  -s  --quiet  --silent  Work silently unless an error occurs.
  --verbose  Output extra information about the work being done.
  --dry-run  Do not actually change any files; just print what would happen.
  --posix  Conform to the POSIX standard.

  -d DIR  --directory=DIR  Change the working directory to DIR first.
  --reject-format=FORMAT  Create 'context' or 'unified' rejects.
  --binary  Read and write data in binary mode.
  --read-only=BEHAVIOR  How to handle read-only input files: 'ignore' that they
                        are read-only, 'warn' (default), or 'fail'.

  -v  --version  Output version info.
  --help  Output this help.

Report bugs to <bug-patch@gnu.org>.
";

const VERSION: &str = "\
GNU patch 2.7.6
Copyright (C) 2003, 2009-2012 Free Software Foundation, Inc.
Copyright (C) 1988 Larry Wall

License GPLv3+: GNU GPL version 3 or later <http://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Larry Wall and Paul Eggert
";

/// `fatal()`: `patch: **** <msg>`, exit status 2.
pub(super) fn fatal(io: &mut Io, msg: &str) -> u32 {
    let _ = writeln!(io.stderr, "patch: **** {msg}");
    2
}

/// `usage (stderr, 2)`.
fn try_help(ctx: &Ctx, io: &mut Io) -> u32 {
    let hint = winux_core::try_help(ctx, "patch");
    let _ = writeln!(io.stderr, "patch: {hint}");
    2
}

fn usage_fail(ctx: &Ctx, io: &mut Io, msg: &str) -> u32 {
    let _ = writeln!(io.stderr, "patch: {msg}");
    try_help(ctx, io)
}

/// patch.c `numeric_string`.
pub(super) fn numeric_string(
    ctx: &Ctx,
    io: &mut Io,
    string: &str,
    negative_allowed: bool,
    argtype: &str,
) -> Result<i64, u32> {
    let bytes = string.as_bytes();
    let sign: i64 = if bytes.first() == Some(&b'-') { -1 } else { 1 };
    let digits = if matches!(bytes.first(), Some(b'-' | b'+')) {
        &bytes[1..]
    } else {
        bytes
    };
    let shown = quote::quote(string, QuoteStyle::Shell);
    let not_a_number = |io: &mut Io| {
        let msg = tr!(
            ctx,
            "command.patch.error.not_a_number",
            "{what} {value} is not a number",
            what = argtype,
            value = shown
        );
        fatal(io, &msg)
    };
    if digits.is_empty() {
        return Err(not_a_number(io));
    }
    let mut value = 0i64;
    for &c in digits {
        if !c.is_ascii_digit() {
            return Err(not_a_number(io));
        }
        value = value * 10 + sign * i64::from(c - b'0');
        if value > i64::from(i32::MAX) || value < i64::from(i32::MIN) {
            let msg = tr!(
                ctx,
                "command.patch.error.too_large",
                "{what} {value} is too large",
                what = argtype,
                value = shown
            );
            return Err(fatal(io, &msg));
        }
    }
    if value < 0 && !negative_allowed {
        let msg = tr!(
            ctx,
            "command.patch.error.negative",
            "{what} {value} is negative",
            what = argtype,
            value = shown
        );
        return Err(fatal(io, &msg));
    }
    Ok(value)
}

fn env_string(ctx: &Ctx, name: &str) -> Option<String> {
    ctx.env.get(name).map(|v| v.to_string_lossy().into_owned())
}

/// Parse the command line. `Err(status)` means everything has already been
/// printed (`--help`/`--version` report status 0).
pub(super) fn parse(ctx: &Ctx, io: &mut Io, argv: &[OsString]) -> Result<Options, u32> {
    let args: Vec<String> = argv
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let posix = ctx.env.get("POSIXLY_CORRECT").is_some();
    let get = match env_string(ctx, "PATCH_GET") {
        Some(v) => numeric_string(ctx, io, &v, true, "PATCH_GET value")?,
        None => 0,
    };
    let (version_control, version_control_context) =
        if let Some(v) = env_string(ctx, "PATCH_VERSION_CONTROL") {
            (Some(v), "$PATCH_VERSION_CONTROL")
        } else if let Some(v) = env_string(ctx, "VERSION_CONTROL") {
            (Some(v), "$VERSION_CONTROL")
        } else {
            (None, "--version-control or -V option")
        };
    let quoting = env_string(ctx, "QUOTING_STYLE")
        .and_then(|v| quote::argmatch(&v).ok())
        .unwrap_or(QuoteStyle::Shell);

    let mut o = Options {
        backup: false,
        backup_if_mismatch: !posix,
        prefix: None,
        basename_prefix: None,
        suffix: None,
        diff_type: None,
        cwd: ctx.cwd.clone(),
        ifdef: None,
        remove_empty: false,
        force: false,
        batch: false,
        forward: false,
        reverse: false,
        fuzz: 2,
        strip: None,
        get,
        input: None,
        ignore_ws: false,
        merge: None,
        output: None,
        reject_file: None,
        reject_format: None,
        silent: false,
        verbose: false,
        set_time: false,
        set_utc: false,
        version_control,
        version_control_context,
        debug: 0,
        dry_run: false,
        binary: false,
        posix,
        quoting,
        read_only: RoMode::Warn,
        follow_symlinks: false,
        operands: Vec::new(),
    };

    let mut next = 0usize;
    while next < args.len() {
        let arg = &args[next];
        next += 1;
        if arg == "--" {
            o.operands.extend(args[next..].iter().cloned());
            break;
        }
        if let Some(body) = arg.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            let found = if name == HIDDEN {
                Some((HIDDEN, HasArg::No, Key::StripTrailingSlashes))
            } else if let Some(l) = LONGOPTS.iter().find(|l| l.name == name) {
                Some((l.name, l.arg, l.key))
            } else {
                let cands: Vec<&LongOpt> = LONGOPTS
                    .iter()
                    .filter(|l| l.name.starts_with(name))
                    .collect();
                match cands.first() {
                    None => None,
                    Some(first)
                        if cands
                            .iter()
                            .all(|c| c.key == first.key && c.arg == first.arg) =>
                    {
                        Some((first.name, first.arg, first.key))
                    }
                    Some(_) => {
                        let list: Vec<String> =
                            cands.iter().map(|c| format!("'--{}'", c.name)).collect();
                        let msg =
                            argopt::ambiguous_option(ctx, &format!("--{body}"), &list.join(" "));
                        return Err(usage_fail(ctx, io, &msg));
                    }
                }
            };
            let Some((long, has_arg, key)) = found else {
                let msg = argopt::unrecognized_option(ctx, arg);
                return Err(usage_fail(ctx, io, &msg));
            };
            let value = match (has_arg, inline) {
                (HasArg::No, Some(_)) => {
                    let msg = argopt::option_no_argument(ctx, &format!("--{long}"));
                    return Err(usage_fail(ctx, io, &msg));
                }
                (HasArg::Required, None) => {
                    if next >= args.len() {
                        let msg = argopt::option_requires_argument(ctx, &format!("--{long}"));
                        return Err(usage_fail(ctx, io, &msg));
                    }
                    next += 1;
                    Some(args[next - 1].clone())
                }
                (_, v) => v,
            };
            apply(ctx, io, &mut o, key, value)?;
        } else if arg.len() > 1 && arg.starts_with('-') {
            let chars = arg[1..].char_indices();
            for (at, c) in chars {
                let spec = SHORTOPTS.find(c).filter(|_| c != ':');
                let Some(pos) = spec else {
                    let msg = argopt::invalid_option(ctx, &c.to_string());
                    return Err(usage_fail(ctx, io, &msg));
                };
                let takes_value = SHORTOPTS[pos + c.len_utf8()..].starts_with(':');
                if !takes_value {
                    apply(ctx, io, &mut o, Key::Short(c), None)?;
                    // CVS 1.9 compatibility: `-b SUFFIX ORIGFILE PATCHFILE`
                    // as the last four words means `-b -z SUFFIX`.
                    if c == 'b' && arg == "-b" && args.len() - next == 3 {
                        let plain = args[next..]
                            .iter()
                            .all(|a| !(a.len() > 1 && a.starts_with('-')));
                        if plain {
                            let suffix = args[next].clone();
                            next += 1;
                            if !o.silent {
                                let msg = tr!(
                                    ctx,
                                    "command.patch.warning.obsolete_b",
                                    "warning: the '-b {suffix}' option is obsolete; use '-b -z {suffix}' instead",
                                    suffix = suffix
                                );
                                let _ = writeln!(io.stdout, "{msg}");
                            }
                            apply(ctx, io, &mut o, Key::Short('z'), Some(suffix))?;
                        }
                    }
                    continue;
                }
                let rest = &arg[1 + at + c.len_utf8()..];
                let value = if !rest.is_empty() {
                    rest.to_string()
                } else if next < args.len() {
                    next += 1;
                    args[next - 1].clone()
                } else {
                    let msg = argopt::short_option_requires_argument(ctx, &c.to_string());
                    return Err(usage_fail(ctx, io, &msg));
                };
                apply(ctx, io, &mut o, Key::Short(c), Some(value))?;
                break;
            }
        } else if posix {
            o.operands.extend(args[next - 1..].iter().cloned());
            break;
        } else {
            o.operands.push(arg.clone());
        }
    }

    if o.operands.len() > 2 {
        let msg = tr!(
            ctx,
            "command.patch.error.extra_operand",
            "{operand}: extra operand",
            operand = quote::quote(&o.operands[2], o.quoting)
        );
        return Err(usage_fail(ctx, io, &msg));
    }
    Ok(o)
}

fn apply(
    ctx: &Ctx,
    io: &mut Io,
    o: &mut Options,
    key: Key,
    value: Option<String>,
) -> Result<(), u32> {
    let text = value.clone().unwrap_or_default();
    let non_empty = |io: &mut Io, message: String| -> Result<Option<String>, u32> {
        if text.is_empty() {
            return Err(fatal(io, &message));
        }
        Ok(Some(text.clone()))
    };
    match key {
        Key::Short('b') => o.backup = true,
        Key::Short('B') => {
            let msg = tr!(
                ctx,
                "command.patch.error.empty_prefix",
                "backup prefix is empty"
            );
            o.prefix = non_empty(io, msg)?;
        }
        Key::Short('c') => o.diff_type = Some(DiffType::Context),
        Key::Short('d') => {
            let here = winux_core::Ctx::with_host(o.cwd.clone(), ctx.env, ctx.host);
            let target = fsutil::resolve(&here, &text);
            let problem = match std::fs::metadata(&target) {
                Ok(m) if m.is_dir() => None,
                Ok(_) => Some("Not a directory"),
                Err(_) => Some("No such file or directory"),
            };
            if let Some(reason) = problem {
                let msg = tr!(
                    ctx,
                    "command.patch.error.chdir",
                    "Can't change to directory {dir} : {reason}",
                    dir = quote::quote(&text, o.quoting),
                    reason = reason
                );
                return Err(fatal(io, &msg));
            }
            o.cwd = target;
        }
        Key::Short('D') => o.ifdef = Some(text),
        Key::Short('e') => o.diff_type = Some(DiffType::Ed),
        Key::Short('E') => o.remove_empty = true,
        Key::Short('f') => o.force = true,
        Key::Short('F') => o.fuzz = numeric_string(ctx, io, &text, false, "fuzz factor")?,
        Key::Short('g') => o.get = numeric_string(ctx, io, &text, true, "get option value")?,
        Key::Short('i') => o.input = Some(text),
        Key::Short('l') => o.ignore_ws = true,
        Key::Short('m') => {
            o.merge = Some(match value.as_deref() {
                None | Some("merge") => ConflictStyle::Merge,
                Some("diff3") => ConflictStyle::Diff3,
                Some(_) => return Err(try_help(ctx, io)),
            });
        }
        Key::Short('n') => o.diff_type = Some(DiffType::Normal),
        Key::Short('N') => o.forward = true,
        Key::Short('o') => o.output = Some(text),
        Key::Short('p') => o.strip = Some(numeric_string(ctx, io, &text, false, "strip count")?),
        Key::Short('r') => o.reject_file = Some(text),
        Key::Short('R') => o.reverse = true,
        Key::Short('s') => {
            o.silent = true;
            o.verbose = false;
        }
        Key::Short('t') => o.batch = true,
        Key::Short('T') => o.set_time = true,
        Key::Short('u') => o.diff_type = Some(DiffType::Unified),
        Key::Short('v') => {
            let _ = write!(io.stdout, "{VERSION}");
            return Err(0);
        }
        Key::Short('V') => {
            o.version_control = Some(text);
            o.version_control_context = "--version-control or -V option";
        }
        Key::Short('x') => o.debug = numeric_string(ctx, io, &text, true, "debugging option")?,
        Key::Short('Y') => {
            let msg = tr!(
                ctx,
                "command.patch.error.empty_basename_prefix",
                "backup basename prefix is empty"
            );
            o.basename_prefix = non_empty(io, msg)?;
        }
        Key::Short('z') => {
            let msg = tr!(
                ctx,
                "command.patch.error.empty_suffix",
                "backup suffix is empty"
            );
            o.suffix = non_empty(io, msg)?;
        }
        Key::Short('Z') => o.set_utc = true,
        Key::Short(_) => {}
        Key::DryRun => o.dry_run = true,
        Key::Verbose => {
            o.verbose = true;
            o.silent = false;
        }
        Key::Binary => o.binary = true,
        Key::Help => {
            let help = tr!(
                ctx,
                "command.patch.help",
                "Usage: patch [OPTION]... [ORIGFILE [PATCHFILE]]"
            );
            // The catalog carries the usage line; the option table stays
            // verbatim upstream text.
            let body = HELP.split_once('\n').map(|(_, rest)| rest).unwrap_or("");
            let _ = writeln!(io.stdout, "{help}");
            let _ = write!(io.stdout, "{body}");
            return Err(0);
        }
        Key::BackupIfMismatch => o.backup_if_mismatch = true,
        Key::NoBackupIfMismatch => o.backup_if_mismatch = false,
        Key::Posix => o.posix = true,
        Key::QuotingStyle => match quote::argmatch(&text) {
            Ok(style) => o.quoting = style,
            Err(ambiguous) => {
                let msg = if ambiguous {
                    tr!(
                        ctx,
                        "command.patch.error.ambiguous_quoting",
                        "ambiguous argument '{value}' for 'quoting style'",
                        value = text
                    )
                } else {
                    tr!(
                        ctx,
                        "command.patch.error.invalid_quoting",
                        "invalid argument '{value}' for 'quoting style'",
                        value = text
                    )
                };
                return Err(usage_fail(ctx, io, &msg));
            }
        },
        Key::RejectFormat => {
            o.reject_format = Some(match text.as_str() {
                "context" => DiffType::Context,
                "unified" => DiffType::Unified,
                _ => return Err(try_help(ctx, io)),
            });
        }
        Key::ReadOnly => {
            o.read_only = match text.as_str() {
                "ignore" => RoMode::Ignore,
                "warn" => RoMode::Warn,
                "fail" => RoMode::Fail,
                _ => return Err(try_help(ctx, io)),
            };
        }
        Key::FollowSymlinks => o.follow_symlinks = true,
        Key::StripTrailingSlashes => {}
    }
    Ok(())
}
