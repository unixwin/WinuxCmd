//! Minimal GNU-getopt-shaped option parsing shared by wave1 commands.
//!
//! GNU permutes options and operands by default (options may appear after
//! operands); `--` ends option processing. Short options accept bundled
//! values (`-sVAL`) and detached values (`-s VAL`); long options accept
//! `--long=VAL` and `--long VAL`. Unknown options produce the GNU-style
//! usage diagnostic and the command's usage status (1, or 2 for printenv).
//!
//! Sequential contract (#1573): getopt_long returns one option per call,
//! and coreutils' main loop exits the process at the moment it receives
//! the help/version value (`case_GETOPT_HELP_CHAR` -> usage(EXIT_SUCCESS),
//! `case_GETOPT_VERSION_CHAR` -> version_etc + exit). Options after the
//! first help/version in argv order are therefore never validated: the
//! parser records the flag and returns at that position, so
//! `<cmd> --help --bogus` is help-exit rc 0 while `<cmd> --bogus --help`
//! still fails as unrecognized (rc 1), and `--help --version` keeps the
//! first-flag-wins order.

use std::ffi::OsString;

use winux_core::{tr, Ctx, Io, TryHelpFamily};

// Shared getopt diagnostics. Every command that parses options - through
// this module or its own getopt-shaped loop - spells these six messages;
// they live in one place with one stable key each so a locale translates
// the wording once. The fallbacks are byte-identical to GNU coreutils 9.4
// as probed by the gate.

/// `invalid option -- 'x'`
pub fn invalid_option(ctx: &Ctx, option: &str) -> String {
    tr!(
        ctx,
        "common.error.invalid_option",
        "invalid option -- '{option}'",
        option = option
    )
}

/// `unrecognized option '--foo'` (the caller passes the whole token).
pub fn unrecognized_option(ctx: &Ctx, option: &str) -> String {
    tr!(
        ctx,
        "common.error.unrecognized_option",
        "unrecognized option '{option}'",
        option = option
    )
}

/// `option '--f' is ambiguous; possibilities: '--foo' '--force'`
pub fn ambiguous_option(ctx: &Ctx, option: &str, possibilities: &str) -> String {
    tr!(
        ctx,
        "common.error.ambiguous_option",
        "option '{option}' is ambiguous; possibilities: {possibilities}",
        option = option,
        possibilities = possibilities
    )
}

/// `option '--foo' requires an argument`
pub fn option_requires_argument(ctx: &Ctx, option: &str) -> String {
    tr!(
        ctx,
        "common.error.option_requires_argument",
        "option '{option}' requires an argument",
        option = option
    )
}

/// `option requires an argument -- 'x'` (the short-option spelling).
pub fn short_option_requires_argument(ctx: &Ctx, option: &str) -> String {
    tr!(
        ctx,
        "common.error.short_option_requires_argument",
        "option requires an argument -- '{option}'",
        option = option
    )
}

/// `option '--foo' doesn't allow an argument` (also the key the C++
/// dispatcher uses, so the two surfaces share one translation).
pub fn option_no_argument(ctx: &Ctx, option: &str) -> String {
    tr!(
        ctx,
        "common.error.option_no_argument",
        "option '{option}' doesn't allow an argument",
        option = option
    )
}

pub struct OptSpec {
    pub short: Option<char>,
    pub long: &'static str, // canonical long name without leading dashes
    pub takes_value: bool,
}

pub const HELP: &str = "help";
pub const VERSION: &str = "version";

/// Internal long name for the marker spec a command registers under short
/// 'h' when GNU has NO -h option: getopt_long matches --help only as a
/// long option there, so a bare -h is "invalid option -- 'h'" (probed GNU
/// 9.4: shuf/csplit/pathchk/groups/who/nohup all reject it). Registering
/// the marker keeps the shared parser from hijacking -h into --help for
/// those commands; call [`rejected_short_h`] after parse.
pub const H_REJECT_MARKER: &str = "winux-h-reject";

/// Spec to append to a command's option table when GNU has no -h.
pub const H_REJECT_SPEC: OptSpec = OptSpec {
    short: Some('h'),
    long: H_REJECT_MARKER,
    takes_value: false,
};

/// GNU diagnostic for the marker: `<prog>: invalid option -- 'h'` plus the
/// try-help line, with the command's usage status.
///
/// This is the [`TryHelpFamily::Bare`] entry (coreutils/findutils/grep/
/// util-linux). A diffutils command calls [`rejected_short_h_in`] with
/// [`TryHelpFamily::Prefixed`] so this diagnostic carries its family's hint
/// prefix, exactly like every other diffutils message.
pub fn rejected_short_h(
    ctx: &Ctx,
    io: &mut Io,
    prog: &str,
    p: &Parsed,
    usage_status: u32,
) -> Option<u32> {
    rejected_short_h_in(ctx, io, prog, p, usage_status, TryHelpFamily::Bare)
}

/// [`rejected_short_h`] with an explicit program-family hint prefix.
pub fn rejected_short_h_in(
    ctx: &Ctx,
    io: &mut Io,
    prog: &str,
    p: &Parsed,
    usage_status: u32,
    family: TryHelpFamily,
) -> Option<u32> {
    if p.flags.iter().any(|f| f == H_REJECT_MARKER) {
        let _ = winux_core::usage_error_in(ctx, io, prog, &invalid_option(ctx, "h"), family);
        return Some(usage_status);
    }
    None
}

/// GNU getopt `optional_argument` long options (`du --time[=WORD]`,
/// `mkfifo --context[=CTX]`): only `--long=VAL` carries a value, bare
/// `--long` never consumes the next token, and the short form never takes
/// one (probed GNU 9.4: du.c declares --time with optional_argument,
/// mkfifo.c optstring is "m:Z"; `du --time=atime f` works, bare
/// `du --time f` is mtime and does not eat f). The shared OptSpec cannot
/// express value-optional without growing the struct at all 379 literal
/// sites, so the command strips the value-carrying spelling BEFORE parse
/// with this helper and argopt never sees it (the mkfifo-local
/// split_context_tokens is the same pattern from the wave5 first session).
///
/// Returns the extracted `(key, value)` pairs in argv order and the
/// remaining stream with those tokens removed; everything else (bundled
/// shorts, `--`, operands) passes through untouched, so the sequential
/// help/version contract keeps working on the residual stream.
pub fn extract_optional_long_values(
    args: &[OsString],
    long: &str,
    key: &str,
) -> (Vec<(String, String)>, Vec<OsString>) {
    let mut values = Vec::new();
    let mut rest = Vec::new();
    let prefix = format!("--{long}=");
    for arg in args {
        let s = arg.to_string_lossy();
        if let Some(v) = s.strip_prefix(&prefix) {
            values.push((key.to_string(), v.to_string()));
        } else {
            rest.push(arg.clone());
        }
    }
    (values, rest)
}

/// One option-table hit in argv order.
///
/// `key` is the record key `Parsed::has`/`value_of` use (the long name, or
/// the short character for short-only specs); `token` is the spelling the
/// user wrote (`-B` vs `--block-size`), which GNU echoes verbatim in some
/// diagnostics; `value` is `Some` for value-taking options.
#[derive(Debug, Clone)]
pub struct OptEvent {
    pub key: String,
    pub token: String,
    pub value: Option<String>,
}

#[derive(Default, Debug)]
pub struct Parsed {
    pub flags: Vec<String>,
    pub values: Vec<(String, String)>,
    pub positionals: Vec<OsString>,
    /// Every option-table hit, in argv order. Commands whose options are a
    /// sequential state machine (`-h/-B/-m/-k/--si` last-wins in du) read
    /// this instead of the orderless `flags`/`values` vectors.
    pub events: Vec<OptEvent>,
    /// Canonical keys of every option (flag or value) in argv order —
    /// the same sequence getopt_long would have returned them. GNU's
    /// sequential contracts need this: last-wins options (`df -h -k`
    /// renders 1K blocks because -k came second) and first-error checks
    /// (`df -i --output` reports the pair the moment the second of them
    /// is parsed) cannot be reconstructed from the split `flags`/`values`
    /// lists, which lose flag-vs-value interleaving. Recorded for all
    /// commands; consumers opt in.
    pub order: Vec<String>,
}

impl Parsed {
    /// True when the option appeared, as a flag or with a value.
    pub fn has(&self, long: &str) -> bool {
        self.flags.iter().any(|f| f == long) || self.values.iter().any(|(k, _)| k == long)
    }

    /// Which of `names` appeared LAST in argv (flags record in arrival
    /// order). GNU getopt_long processes mutually-exclusive pairs by
    /// assignment order, so `--preserve-root --no-preserve-root` ends up
    /// with no-preserve-root and the reverse with preserve-root (probed
    /// M2 P15/P16 on coreutils 9.4); None when neither appeared.
    pub fn flag_last(&self, names: &[&str]) -> Option<&str> {
        let mut last = None;
        for f in &self.flags {
            if names.contains(&f.as_str()) {
                last = Some(f.as_str());
            }
        }
        last
    }

    pub fn value_of(&self, long: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(k, _)| k == long)
            .map(|(_, v)| v.as_str())
    }
}

/// A spec with an EMPTY `long` name is short-only: it has no long form at
/// all, so no `--token` may reach it. This preserves the getopt_long shape
/// of commands whose option string declares only short letters — GNU 9.4
/// pinky is the wave5 instance (`pinky.c:532`, `"sfwiqbhlp"`, `longopts`
/// holds only the built-in help/version): every non-help/version long token
/// is "unrecognized option". Registering an invented long name would make a
/// spelled-out form GNU rejects, so short-only options record their flag
/// under the short character as the key (`p.has("l")`).
fn long_by_name<'a>(opts: &'a [OptSpec], name: &str) -> Option<&'a OptSpec> {
    opts.iter().find(|o| !o.long.is_empty() && o.long == name)
}

/// Resolution of a `--name` token against the command's option table.
pub enum LongMatch<'a> {
    /// A registered spec matched (exact or unambiguous abbreviation).
    Spec(&'a OptSpec),
    /// The virtual help/version option matched.
    Help,
    Version,
    /// No option matched.
    Unknown,
}

/// Candidate long names `name` prefixes, in longopts order, deduplicated.
///
/// Commands whose table already declares `help`/`version` (util-linux
/// spells -H/--help and -V/--version as real entries) keep them in table
/// position; otherwise the virtual pair joins last, as coreutils places
/// them last in its longopts tables. A command that registers both the
/// virtual pair and a real table entry used to see the name twice, which
/// made every abbreviation of it look ambiguous (`rev --hel` reported
/// "'--help' '--help'"); deduplicating by name is what getopt_long does.
/// An empty result means getopt_long would report "unrecognized option".
///
/// The internal [`H_REJECT_MARKER`] spelling and any *registered*
/// `help`/`version` spec are excluded from the table scan and the virtual
/// pair is appended once at the end instead: GNU registers each of
/// help/version exactly once and prints them last, so a table that spells
/// them out itself (util-linux does) must not push them into table position
/// or list the name twice. Probed on diffutils `cmp --=v` (2026-12-06):
/// the list ends `'--silent' '--help' '--version'`.
pub fn long_candidates<'a>(opts: &'a [OptSpec], name: &str) -> Vec<&'a str> {
    let mut candidates: Vec<&'a str> = Vec::new();
    for spec in opts {
        if spec.long.is_empty()
            || spec.long == H_REJECT_MARKER
            || spec.long == HELP
            || spec.long == VERSION
        {
            continue;
        }
        if spec.long.starts_with(name) && !candidates.contains(&spec.long) {
            candidates.push(spec.long);
        }
    }
    if HELP.starts_with(name) && !candidates.contains(&HELP) {
        candidates.push(HELP);
    }
    if VERSION.starts_with(name) && !candidates.contains(&VERSION) {
        candidates.push(VERSION);
    }
    candidates
}

/// Resolve a long-option name the way getopt_long does: an exact match
/// wins; otherwise the token is an abbreviation and must resolve to
/// exactly one candidate among the registered long names plus the virtual
/// help/version options (probed GNU coreutils 9.4: `basename --hel` prints
/// help, `basename --mul f1 f2` enables multiple mode, `readlink --can x`
/// is rejected with "option '--can' is ambiguous; possibilities: ...").
/// Ambiguous and unknown prefixes yield [`long_match_error`]'s diagnostics.
pub fn match_long<'a>(opts: &'a [OptSpec], name: &str) -> LongMatch<'a> {
    if name == HELP {
        return LongMatch::Help;
    }
    if name == VERSION {
        return LongMatch::Version;
    }
    if let Some(spec) = long_by_name(opts, name) {
        return LongMatch::Spec(spec);
    }
    let candidates = long_candidates(opts, name);
    if candidates.len() == 1 {
        let only = candidates[0];
        return match long_by_name(opts, only) {
            Some(spec) => LongMatch::Spec(spec),
            None if only == HELP => LongMatch::Help,
            None => LongMatch::Version,
        };
    }
    LongMatch::Unknown
}

/// The GNU getopt_long diagnostic for a long name [`match_long`] could not
/// resolve: "option '--x' is ambiguous; possibilities: ..." when the name
/// prefixes something, "unrecognized option '--x'" otherwise.
///
/// `rest` is the argv token without the leading `--`, so an inline
/// `=value` is echoed in the token the way getopt_long does (probed GNU
/// 9.4: `--from=1` is named in full). An empty `name` (the `--=v` shape)
/// prefixes every option and is reported as ambiguous over the whole
/// table, also getopt_long's behaviour.
pub fn long_match_error(ctx: &Ctx, opts: &[OptSpec], name: &str, rest: &str) -> String {
    let candidates = long_candidates(opts, name);
    if candidates.is_empty() {
        return unrecognized_option(ctx, &format!("--{rest}"));
    }
    let quoted: Vec<String> = candidates.iter().map(|c| format!("'--{c}'")).collect();
    let spelled = if name.is_empty() {
        // GNU echoes the whole token for the empty-name shape.
        format!("--{rest}")
    } else {
        format!("--{name}")
    };
    ambiguous_option(ctx, &spelled, &quoted.join(" "))
}

fn short_by_char<'a>(opts: &'a [OptSpec], c: char) -> Option<&'a OptSpec> {
    opts.iter().find(|o| o.short == Some(c))
}

fn to_str_lossy(s: &OsString) -> String {
    s.to_string_lossy().into_owned()
}

/// Hook consulted when a short-option char matches no spec, BEFORE the
/// default "invalid option -- 'c'" diagnostic. GNU getopt returns the
/// char to main() and some commands give it a bespoke diagnostic in
/// argv order (tail.c's optstring carries '0'..'9' and dies with
/// "option used in invalid context -- N"; head.c's default case spells
/// digits "invalid trailing option -- N" + usage). Returning `Some(rc)`
/// means the hook already wrote the diagnostic and parsing stops with
/// `Err(rc)` at that argv position — preserving the sequential contract
/// against later unknown options and against help/version.
pub type UnknownShort<'a> = &'a dyn Fn(char, &mut Io, &Ctx, &str) -> Option<u32>;

/// Hook consulted for every option once it is RESOLVED (long or short,
/// value-taking or flag), before the scan continues. util-linux' getopt loops
/// do their argv-order work here — `err_exclusive_options` runs before the
/// switch on each return, and a value is validated as it arrives — so an
/// error at option k must interrupt before option k+1 is looked at
/// (`col --tabs --spaces -l bogus` reports the clash, not the bad value,
/// while `col -l bogus --tabs --spaces` does the reverse). `value` is the
/// optarg for a value-taking option. Returning `Some(rc)` means the hook
/// wrote its diagnostic and parsing stops.
pub type OptHook<'a> = &'a dyn Fn(&str, Option<&str>, &mut Io, &Ctx, &str) -> Option<u32>;

/// Hook consulted the moment a value-taking option records its value —
/// the command's getopt-loop validation point. GNU main() validates
/// each optarg as getopt returns it, so an invalid value at argv
/// position k exits BEFORE any parse-level diagnostic at k+1 (unknown
/// option, digit option, --help). `key` is the canonical long name,
/// `value` the raw optarg. The hook writes its own diagnostic and
/// returns `Some(rc)` to abort the scan at that position; `None` lets
/// parsing continue (the command re-validates/assigns post-parse from
/// `events`, which preserves argv order).
pub type ValueHook<'a> = &'a dyn Fn(&str, &str, &mut Io, &Ctx, &str) -> Option<u32>;

/// Parse `args` (already stripped of argv[0]) against `opts`.
///
/// On unknown options, writes the GNU usage diagnostic to stderr and returns
/// `Err(status)`. `usage_status` is 1 for most coreutils, 2 for printenv.
/// `prog` is used verbatim in diagnostics (`basename`, `[`, ...).
pub fn parse(
    prog: &str,
    args: &[OsString],
    opts: &[OptSpec],
    io: &mut Io,
    ctx: &Ctx,
    usage_status: u32,
) -> Result<Parsed, u32> {
    parse_ex(prog, args, opts, io, ctx, usage_status, None, None)
}

/// [`parse`] with [`UnknownShort`] / [`ValueHook`] hooks for
/// command-specific diagnostics and getopt-order value validation.
pub fn parse_ex(
    prog: &str,
    args: &[OsString],
    opts: &[OptSpec],
    io: &mut Io,
    ctx: &Ctx,
    usage_status: u32,
    on_unknown_short: Option<UnknownShort>,
    on_value: Option<ValueHook>,
) -> Result<Parsed, u32> {
    parse_with(
        prog,
        args,
        opts,
        io,
        ctx,
        usage_status,
        None,
        on_unknown_short,
        on_value,
    )
}

/// [`parse_ex`] plus [`OptHook`], consulted once per resolved option (long or
/// short, flag or value) before scanning continues.
///
/// This is the [`TryHelpFamily::Bare`] entry. A diffutils command calls
/// [`parse_family`] or [`parse_with_family`] with
/// [`TryHelpFamily::Prefixed`] so the parser's own option diagnostics carry
/// its family's `Try …` prefix.
pub fn parse_with(
    prog: &str,
    args: &[OsString],
    opts: &[OptSpec],
    io: &mut Io,
    ctx: &Ctx,
    usage_status: u32,
    on_option: Option<OptHook>,
    on_unknown_short: Option<UnknownShort>,
    on_value: Option<ValueHook>,
) -> Result<Parsed, u32> {
    parse_with_family(
        prog,
        args,
        opts,
        io,
        ctx,
        usage_status,
        on_option,
        on_unknown_short,
        on_value,
        TryHelpFamily::Bare,
    )
}

/// [`parse`] with an explicit program-family hint prefix, for commands whose
/// family (diffutils) prefixes the `Try '<prog> --help'` line. The family
/// must also be handed to [`rejected_short_h_in`] for the `-h` marker, so a
/// command typically defines one `const TRY_HELP: TryHelpFamily` and passes
/// it to both.
pub fn parse_family(
    prog: &str,
    args: &[OsString],
    opts: &[OptSpec],
    io: &mut Io,
    ctx: &Ctx,
    usage_status: u32,
    family: TryHelpFamily,
) -> Result<Parsed, u32> {
    parse_with_family(
        prog,
        args,
        opts,
        io,
        ctx,
        usage_status,
        None,
        None,
        None,
        family,
    )
}

/// [`parse_with`] plus an explicit program-family hint prefix
/// ([`TryHelpFamily`]): the one implementation the two entry points above and
/// every command share, so the family rule lives in `winux_core` only.
pub fn parse_with_family(
    prog: &str,
    args: &[OsString],
    opts: &[OptSpec],
    io: &mut Io,
    ctx: &Ctx,
    usage_status: u32,
    on_option: Option<OptHook>,
    on_unknown_short: Option<UnknownShort>,
    on_value: Option<ValueHook>,
    family: TryHelpFamily,
) -> Result<Parsed, u32> {
    parse_with_optional_long(
        prog,
        args,
        opts,
        io,
        ctx,
        usage_status,
        on_option,
        on_unknown_short,
        on_value,
        family,
        &[],
    )
}

/// As parse_with_family, but allow inline values on these long flags.
/// Resolve abbreviations first. Never consume the next token for a bare flag.
pub fn parse_with_optional_long(
    prog: &str,
    args: &[OsString],
    opts: &[OptSpec],
    io: &mut Io,
    ctx: &Ctx,
    usage_status: u32,
    on_option: Option<OptHook>,
    on_unknown_short: Option<UnknownShort>,
    on_value: Option<ValueHook>,
    family: TryHelpFamily,
    optional: &[&str],
) -> Result<Parsed, u32> {
    let mut out = Parsed::default();
    let mut i = 0usize;
    let mut no_more_options = false;

    while i < args.len() {
        let arg = to_str_lossy(&args[i]);
        if no_more_options {
            out.positionals.push(args[i].clone());
            i += 1;
            continue;
        }
        if arg == "--" {
            no_more_options = true;
            i += 1;
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--") {
            let (name, inline_val) = match rest.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (rest.to_string(), None),
            };
            let matched = match_long(opts, &name);
            let (record_key, takes_value) = match matched {
                LongMatch::Spec(spec) => (spec.long.to_string(), spec.takes_value),
                LongMatch::Help => (HELP.to_string(), false),
                LongMatch::Version => (VERSION.to_string(), false),
                LongMatch::Unknown => {
                    let msg = long_match_error(ctx, opts, &name, rest);
                    let _ = winux_core::usage_error_in(ctx, io, prog, &msg, family);
                    return Err(usage_status);
                }
            };
            if takes_value || (inline_val.is_some() && optional.contains(&record_key.as_str())) {
                let val = match inline_val {
                    Some(v) => v,
                    None => {
                        i += 1;
                        match args.get(i) {
                            Some(v) => to_str_lossy(v),
                            None => {
                                let msg = option_requires_argument(ctx, &format!("--{record_key}"));
                                let _ = winux_core::usage_error_in(ctx, io, prog, &msg, family);
                                return Err(usage_status);
                            }
                        }
                    }
                };
                out.events.push(OptEvent {
                    key: record_key.clone(),
                    token: format!("--{record_key}"),
                    value: Some(val.clone()),
                });
                out.order.push(record_key.clone());
                if let Some(h) = on_option {
                    if let Some(rc) = h(&record_key, Some(&val), io, ctx, prog) {
                        return Err(rc);
                    }
                }
                if let Some(h) = on_value {
                    if let Some(rc) = h(&record_key, &val, io, ctx, prog) {
                        return Err(rc);
                    }
                }
                out.values.push((record_key, val));
            } else {
                // getopt_long rejects an inline argument on a flag
                if inline_val.is_some() {
                    let msg = option_no_argument(ctx, &format!("--{record_key}"));
                    let _ = winux_core::usage_error_in(ctx, io, prog, &msg, family);
                    return Err(usage_status);
                }
                out.events.push(OptEvent {
                    key: record_key.clone(),
                    token: format!("--{record_key}"),
                    value: None,
                });
                out.order.push(record_key.clone());
                out.flags.push(record_key.clone());
                if let Some(h) = on_option {
                    if let Some(rc) = h(&record_key, None, io, ctx, prog) {
                        return Err(rc);
                    }
                }
                // #1573: the sequential getopt_long contract. help/version
                // reach this point only through option-table resolution
                // (exact match or unique abbreviation — the same shapes the
                // virtual entries hold in coreutils' longopts tables), and
                // the bare `-h` mapping below records the same key. In GNU
                // the option is returned to main() here and
                // case_GETOPT_HELP_CHAR / case_GETOPT_VERSION_CHAR exit
                // immediately, so the rest of argv is never validated.
                // Stopping the scan at the record site keeps every earlier
                // option in `out` (they were parsed in order) and every
                // later token unchecked; a help/version consumed as the
                // VALUE of a preceding value option never lands in flags,
                // so it is not short-circuited (getopt hands it to the
                // command as optarg).
                if record_key == HELP || record_key == VERSION {
                    return Ok(out);
                }
            }
            i += 1;
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            // short option cluster
            let chars: Vec<char> = arg.chars().skip(1).collect();
            let mut ci = 0usize;
            let mut consumed_next = false;
            while ci < chars.len() {
                let c = chars[ci];
                if c == 'h' && !short_by_char(opts, 'h').is_some() && chars.len() == 1 {
                    // `-h` alone maps to --help unless the command defines -h.
                    // Same #1573 sequential contract as the long form: the
                    // help value terminates the scan in argv order.
                    out.order.push(HELP.to_string());
                    out.flags.push(HELP.to_string());
                    return Ok(out);
                }
                match short_by_char(opts, c) {
                    Some(spec) if spec.takes_value => {
                        let rest: String = chars[ci + 1..].iter().collect();
                        let val = if !rest.is_empty() {
                            rest
                        } else {
                            i += 1;
                            consumed_next = true;
                            match args.get(i) {
                                Some(v) => to_str_lossy(v),
                                None => {
                                    let msg = short_option_requires_argument(ctx, &c.to_string());
                                    let _ = winux_core::usage_error_in(ctx, io, prog, &msg, family);
                                    return Err(usage_status);
                                }
                            }
                        };
                        // A short-only spec (empty long name) records under
                        // the short character in the value branch too, exactly
                        // like the flag branch below; see long_by_name.
                        let value_key = if spec.long.is_empty() {
                            c.to_string()
                        } else {
                            spec.long.to_string()
                        };
                        out.events.push(OptEvent {
                            key: value_key.clone(),
                            token: format!("-{c}"),
                            value: Some(val.clone()),
                        });
                        out.order.push(value_key.clone());
                        if let Some(h) = on_option {
                            if let Some(rc) = h(&value_key, Some(&val), io, ctx, prog) {
                                return Err(rc);
                            }
                        }
                        if let Some(h) = on_value {
                            if let Some(rc) = h(&value_key, &val, io, ctx, prog) {
                                return Err(rc);
                            }
                        }
                        out.values.push((value_key, val));
                        ci = chars.len();
                    }
                    Some(spec) => {
                        // A short-only spec (empty long name) records under
                        // the short character; see long_by_name.
                        let key = if spec.long.is_empty() {
                            c.to_string()
                        } else {
                            spec.long.to_string()
                        };
                        out.events.push(OptEvent {
                            key: key.clone(),
                            token: format!("-{c}"),
                            value: None,
                        });
                        out.order.push(key.clone());
                        out.flags.push(key.clone());
                        if let Some(h) = on_option {
                            if let Some(rc) = h(&key, None, io, ctx, prog) {
                                return Err(rc);
                            }
                        }
                        // Same #1573 sequential contract as the long form:
                        // getopt_long hands -H/-V to main one option per
                        // call and col.c-style loops exit inside the switch,
                        // so `col -H -q` is help rc 0 while `col -q -H` is
                        // the unknown-option rc 1. Bundled letters keep
                        // scanning only while they are non-terminating, so
                        // `-bH` still exits at H and `-Hb` never sees `b`.
                        if key == HELP || key == VERSION {
                            return Ok(out);
                        }
                        ci += 1;
                    }
                    None => {
                        if let Some(f) = on_unknown_short {
                            if let Some(rc) = f(c, io, ctx, prog) {
                                return Err(rc);
                            }
                        }
                        let msg = invalid_option(ctx, &c.to_string());
                        let _ = winux_core::usage_error_in(ctx, io, prog, &msg, family);
                        return Err(usage_status);
                    }
                }
            }
            i += if consumed_next { 1 } else { 1 };
            continue;
        }
        // operand (GNU permutes: options may still follow)
        out.positionals.push(args[i].clone());
        i += 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{parse, OptSpec};
    use winux_core::test_support::MemIo;

    fn opts() -> Vec<OptSpec> {
        vec![
            OptSpec {
                short: Some('z'),
                long: "zero",
                takes_value: false,
            },
            OptSpec {
                short: Some('s'),
                long: "suffix",
                takes_value: true,
            },
        ]
    }

    fn run(args: &[&str]) -> Result<super::Parsed, u32> {
        let owned: Vec<std::ffi::OsString> = args.iter().map(std::ffi::OsString::from).collect();
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt");
        parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1)
    }

    #[test]
    fn unambiguous_abbreviation_resolves_to_canonical() {
        // --ze -> --zero, --mul-style prefixes collapse onto the option the
        // command reads; the value form records under the canonical key.
        let p = run(&["--ze"]).unwrap();
        assert!(p.has("zero"));

        let p = run(&["--suf", ".c"]).unwrap();
        assert_eq!(p.value_of("suffix"), Some(".c"));

        let p = run(&["--suff=.c"]).unwrap();
        assert_eq!(p.value_of("suffix"), Some(".c"));
    }

    #[test]
    fn abbreviation_reaches_virtual_help_version() {
        let p = run(&["--hel"]).unwrap();
        assert!(p.has("help"));
        let p = run(&["--vers"]).unwrap();
        assert!(p.has("version"));
    }

    #[test]
    fn exact_match_wins_over_prefix() {
        // A registered long that is itself a prefix of another ("suffix" vs
        // a hypothetical "suffixx") matches exactly; here --suffix is exact.
        let p = run(&["--suffix", ".c"]).unwrap();
        assert_eq!(p.value_of("suffix"), Some(".c"));
    }

    #[test]
    fn ambiguous_abbreviation_is_a_usage_error() {
        // "s" prefixes both "suffix" and nothing else in this table, so use
        // an empty name via "--=v"? No: exercise ambiguity with a token that
        // prefixes both registered longs is impossible here (zero/suffix
        // share no prefix), so verify the unrecognized path stays intact.
        let owned: Vec<std::ffi::OsString> = vec!["--zzz".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-amb");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1);
        assert_eq!(r.unwrap_err(), 1);
        assert!(io.err().contains("unrecognized option '--zzz'"));
    }

    #[test]
    fn requires_argument_names_the_canonical_option() {
        let owned: Vec<std::ffi::OsString> = vec!["--suf".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-req");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1);
        assert_eq!(r.unwrap_err(), 1);
        // GNU canonicalizes the spelling in the diagnostic (probed 9.4:
        // "option '--suffix' requires an argument").
        assert!(io.err().contains("option '--suffix' requires an argument"));
    }

    // ===== #1573: the sequential getopt_long contract =====
    //
    // getopt_long returns one option per call and coreutils' main exits at
    // the help/version value (`case_GETOPT_HELP_CHAR` -> usage(EXIT_SUCCESS)),
    // so options after the first help/version are never validated. Each pin
    // below mirrors a probe row from the issue against WSL coreutils 9.4.

    #[test]
    fn help_short_circuits_later_unknown_options() {
        // `basename --help --bogus` -> usage, rc 0.
        let p = run(&["--help", "--bogus"]).unwrap();
        assert!(p.has("help"));
        assert!(!p.has("version"));
    }

    #[test]
    fn version_short_circuits_later_unknown_options() {
        // `basename --version --bogus` -> version block, rc 0.
        let p = run(&["--version", "--bogus"]).unwrap();
        assert!(p.has("version"));
        assert!(!p.has("help"));
    }

    #[test]
    fn bare_h_short_circuits_later_unknown_options() {
        // The bare `-h` -> help mapping keeps the same order contract as the
        // long form (the mapping itself is argopt's own extension; GNU 9.4
        // rejects a bare -h where the command does not define it — a
        // separate pre-existing divergence, out of #1573's scope).
        let p = run(&["-h", "--bogus"]).unwrap();
        assert!(p.has("help"));
    }

    #[test]
    fn unknown_option_before_help_still_fails() {
        // `basename --bogus --help` -> unrecognized rc 1: getopt hits
        // --bogus first and the usage error leaves main before help is read.
        let owned: Vec<std::ffi::OsString> = vec!["--bogus".into(), "--help".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-order-rev");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1);
        assert_eq!(r.unwrap_err(), 1);
        assert!(io.err().contains("unrecognized option '--bogus'"));
    }

    #[test]
    fn unknown_with_inline_value_names_the_whole_token() {
        // GNU d8/e5 cells (coreutils 9.4 m4 matrix): an unrecognized long
        // with an inline =value names the FULL token ("--from=1").
        let owned: Vec<std::ffi::OsString> = vec!["--bogus=2".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-eqval");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1);
        assert_eq!(r.unwrap_err(), 1);
        assert!(
            io.err().contains("unrecognized option '--bogus=2'"),
            "{}",
            io.err()
        );
    }

    #[test]
    fn empty_long_name_is_ambiguous_over_everything() {
        // GNU d8: "--=v" has an empty long name, and the empty prefix
        // matches every registered long — getopt_long reports the whole
        // token as ambiguous over the full table (help/version last).
        let owned: Vec<std::ffi::OsString> = vec!["--=v".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-emptyname");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1);
        assert_eq!(r.unwrap_err(), 1);
        let e = io.err();
        assert!(e.contains("option '--=v' is ambiguous"), "{e}");
        assert!(
            e.contains("possibilities: '--zero' '--suffix' '--help' '--version'"),
            "{e}"
        );
    }

    #[test]
    fn short_help_and_version_short_circuit_in_argv_order() {
        // #1573 for the short spelling: getopt_long returns one option per
        // call and col.c/rev.c exit inside the switch, so `col -H -q` is
        // help rc 0 and `col -q -H` is the unknown-option failure.
        let table = vec![
            OptSpec {
                short: Some('H'),
                long: "help",
                takes_value: false,
            },
            OptSpec {
                short: Some('V'),
                long: "version",
                takes_value: false,
            },
            OptSpec {
                short: Some('b'),
                long: "no-backspaces",
                takes_value: false,
            },
        ];
        let run2 = |args: &[&str]| -> Result<super::Parsed, u32> {
            let owned: Vec<std::ffi::OsString> =
                args.iter().map(std::ffi::OsString::from).collect();
            let mut io = MemIo::new("");
            let sc = winux_core::test_support::ScratchCtx::new("argopt-short-order");
            parse("prog", &owned, &table, &mut io.split(), &sc.ctx(), 1)
        };

        let p = run2(&["-H", "-q"]).unwrap();
        assert!(p.has("help"));
        assert!(!p.has("version"));

        assert_eq!(run2(&["-q", "-H"]).unwrap_err(), 1);

        // Bundled: the terminating letter ends the scan, later letters in
        // the same cluster are never validated.
        let p = run2(&["-bH"]).unwrap();
        assert!(p.has("no-backspaces"));
        assert!(p.has("help"));
        let p = run2(&["-Hq"]).unwrap();
        assert!(p.has("help"));
        assert!(!p.has("no-backspaces"));
    }

    #[test]
    fn registered_help_and_version_are_not_duplicated_as_candidates() {
        // A table that spells help/version as real entries (util-linux
        // does) must not list the same name twice in the ambiguity message;
        // that made every abbreviation of it look ambiguous before.
        use super::long_candidates;
        let table = vec![
            OptSpec {
                short: Some('0'),
                long: "zero",
                takes_value: false,
            },
            OptSpec {
                short: Some('h'),
                long: "help",
                takes_value: false,
            },
            OptSpec {
                short: Some('V'),
                long: "version",
                takes_value: false,
            },
        ];
        assert_eq!(long_candidates(&table, "hel"), vec!["help"]);
        assert_eq!(long_candidates(&table, "ver"), vec!["version"]);
        assert!(long_candidates(&table, "zz").is_empty());
        assert_eq!(long_candidates(&table, ""), vec!["zero", "help", "version"]);
    }

    #[test]
    fn flag_last_reports_the_final_occurrence() {
        // GNU assignment-order semantics for mutually exclusive flags
        // (probed P15/P16 on --preserve-root/--no-preserve-root).
        let table = vec![
            OptSpec {
                short: None,
                long: "preserve-root",
                takes_value: false,
            },
            OptSpec {
                short: None,
                long: "no-preserve-root",
                takes_value: false,
            },
        ];
        let run2 = |args: &[&str]| {
            let owned: Vec<std::ffi::OsString> =
                args.iter().map(std::ffi::OsString::from).collect();
            let mut io = MemIo::new("");
            let sc = winux_core::test_support::ScratchCtx::new("argopt-flaglast");
            parse("prog", &owned, &table, &mut io.split(), &sc.ctx(), 1).unwrap()
        };
        let p = run2(&["--preserve-root", "--no-preserve-root"]);
        assert_eq!(
            p.flag_last(&["preserve-root", "no-preserve-root"]),
            Some("no-preserve-root")
        );
        let p = run2(&["--no-preserve-root", "--preserve-root"]);
        assert_eq!(
            p.flag_last(&["preserve-root", "no-preserve-root"]),
            Some("preserve-root")
        );
        assert_eq!(run2(&[]).flag_last(&["preserve-root"]), None);
    }

    #[test]
    fn first_help_or_version_flag_wins() {
        // `basename --help --version` -> help; `--version --help` -> version.
        let p = run(&["--help", "--version"]).unwrap();
        assert!(p.has("help"));
        assert!(!p.has("version"));

        let p = run(&["--version", "--help"]).unwrap();
        assert!(p.has("version"));
        assert!(!p.has("help"));
    }

    #[test]
    fn options_before_help_are_kept() {
        // Options earlier in argv were processed by getopt before main saw
        // help; the short-circuit must not drop them.
        let p = run(&["-z", "--suf", "x", "--help", "--bogus"]).unwrap();
        assert!(p.has("zero"));
        assert_eq!(p.value_of("suffix"), Some("x"));
        assert!(p.has("help"));
    }

    #[test]
    fn help_as_a_value_argument_is_not_short_circuited() {
        // `mkdir --mode --help` in GNU: getopt hands "--help" to the command
        // as optarg; it is a value, not the help exit.
        let p = run(&["--suffix", "--help", "extra"]).unwrap();
        assert!(!p.has("help"));
        assert_eq!(p.value_of("suffix"), Some("--help"));
        assert_eq!(p.positionals, ["extra"]);
    }

    #[test]
    fn short_only_spec_has_no_long_form() {
        // GNU pinky declares "sfwiqbhlp" with no longopts (pinky.c:532):
        // an empty long name must stay unreachable from --tokens, and the
        // flag records under the short character. Probed 9.4:
        // `pinky --lookup` -> "unrecognized option '--lookup'", rc 1.
        let opts = [OptSpec {
            short: Some('l'),
            long: "",
            takes_value: false,
        }];
        let owned: Vec<std::ffi::OsString> = vec!["-l".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-shortonly");
        let p = parse("prog", &owned, &opts, &mut io.split(), &sc.ctx(), 1).unwrap();
        assert!(p.has("l"));

        let owned: Vec<std::ffi::OsString> = vec!["--l".into()];
        let mut io = MemIo::new("");
        let r = parse("prog", &owned, &opts, &mut io.split(), &sc.ctx(), 1);
        assert_eq!(r.unwrap_err(), 1);
        assert!(io.err().contains("unrecognized option '--l'"));
    }

    #[test]
    fn short_only_value_spec_keys_under_the_short_char() {
        // tree registers -L/-I/-P/-o and diff registers -C/-U as
        // `long: ""` value options. The key must be the short character, not
        // the empty long name, or the value is invisible to value_of/has and
        // to the event loop.
        let table = vec![
            OptSpec {
                short: Some('L'),
                long: "",
                takes_value: true,
            },
            OptSpec {
                short: Some('a'),
                long: "",
                takes_value: false,
            },
            OptSpec {
                short: Some('U'),
                long: "unified",
                takes_value: true,
            },
        ];
        let run3 = |args: &[&str]| {
            let owned: Vec<std::ffi::OsString> =
                args.iter().map(std::ffi::OsString::from).collect();
            let mut io = MemIo::new("");
            let sc = winux_core::test_support::ScratchCtx::new("argopt-shortonly-value");
            parse("prog", &owned, &table, &mut io.split(), &sc.ctx(), 1).unwrap()
        };

        for args in [&["-L", "2", "-a"][..], &["-L2", "-a"][..]] {
            let p = run3(args);
            assert_eq!(p.value_of("L"), Some("2"), "{args:?}");
            assert!(p.has("L"), "{args:?}");
            assert!(p.has("a"), "{args:?}");
            assert!(
                p.events
                    .iter()
                    .any(|e| e.key == "L" && e.value.as_deref() == Some("2")),
                "{args:?}: {:?}",
                p.events
            );
            assert!(
                p.order.contains(&"L".to_string()),
                "{args:?}: {:?}",
                p.order
            );
            // The empty long name must never leak into a record.
            assert!(!p.values.iter().any(|(k, _)| k.is_empty()), "{args:?}");
            assert!(!p.flags.iter().any(|k| k.is_empty()), "{args:?}");
            assert!(!p.order.iter().any(|k| k.is_empty()), "{args:?}");
        }

        // Control: a value spec with a long name keeps keying under it.
        let p = run3(&["-U", "3"]);
        assert_eq!(p.value_of("unified"), Some("3"));
        assert_eq!(p.value_of("U"), None);
        assert!(p.events.iter().any(|e| e.key == "unified"));
        assert_eq!(p.order, ["unified"]);
        assert!(!p.values.iter().any(|(k, _)| k.is_empty()));
    }

    #[test]
    fn short_only_value_in_combined_cluster_keys_under_the_short_char() {
        // Combined short cluster whose LAST letter is a short-only value
        // option: `-aL2` (attached value) and `-aL 2` (detached value).
        // The flag letter records first, the value lands under "L", and
        // the cluster scan stops at the value option exactly like getopt.
        let table = vec![
            OptSpec {
                short: Some('a'),
                long: "",
                takes_value: false,
            },
            OptSpec {
                short: Some('L'),
                long: "",
                takes_value: true,
            },
        ];
        let run = |args: &[&str]| {
            let owned: Vec<std::ffi::OsString> =
                args.iter().map(std::ffi::OsString::from).collect();
            let mut io = MemIo::new("");
            let sc = winux_core::test_support::ScratchCtx::new("argopt-shortonly-cluster");
            parse("prog", &owned, &table, &mut io.split(), &sc.ctx(), 1).unwrap()
        };
        for args in [&["-aL2"][..], &["-aL", "2"][..]] {
            let p = run(args);
            assert!(p.has("a"), "{args:?}");
            assert_eq!(p.value_of("L"), Some("2"), "{args:?}");
            assert!(p.has("L"), "{args:?}");
            assert_eq!(p.order, ["a", "L"], "{args:?}");
            assert!(
                p.events
                    .iter()
                    .any(|e| e.key == "L" && e.value.as_deref() == Some("2")),
                "{args:?}: {:?}",
                p.events
            );
            assert!(!p.values.iter().any(|(k, _)| k.is_empty()), "{args:?}");
            assert!(!p.flags.iter().any(|k| k.is_empty()), "{args:?}");
        }
    }

    #[test]
    fn attached_value_on_help_is_still_a_usage_error() {
        // `--help=x` keeps the getopt_long "doesn't allow an argument"
        // diagnostic even though help would otherwise short-circuit.
        let owned: Vec<std::ffi::OsString> = vec!["--help=x".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-helpval");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1);
        assert_eq!(r.unwrap_err(), 1);
        assert!(io
            .err()
            .contains("option '--help' doesn't allow an argument"));
    }

    #[test]
    fn operand_before_help_permutes_into_positionals() {
        // GNU permutes operands: `mkdir x --help --bogus` exits with help
        // rc 0 and the operand stays an operand.
        let owned: Vec<std::ffi::OsString> = vec!["x".into(), "--help".into(), "--bogus".into()];
        let mut io = MemIo::new("");
        let sc = winux_core::test_support::ScratchCtx::new("argopt-perm");
        let p = parse("prog", &owned, &opts(), &mut io.split(), &sc.ctx(), 1).unwrap();
        assert!(p.has("help"));
        assert_eq!(p.positionals, ["x"]);
    }

    #[test]
    fn catalog_translates_shared_getopt_diagnostics() {
        use winux_core::host::MapHost;
        use winux_core::{Ctx, MapEnv};

        let mut host = MapHost::default();
        host.messages.insert(
            "common.error.invalid_option".to_string(),
            "无效选项 -- '{}'".to_string(),
        );
        host.messages.insert(
            "common.try_help".to_string(),
            "尝试运行“{} --help”以获取更多信息。".to_string(),
        );
        host.messages.insert(
            "common.error.option_no_argument".to_string(),
            "选项 '{}' 不允许带参数".to_string(),
        );
        let env = MapEnv::new();
        let ctx = Ctx::with_host(std::path::PathBuf::from("wd"), &env, &host);
        let owned: Vec<std::ffi::OsString> = vec!["-q".into()];
        let mut io = MemIo::new("");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &ctx, 1);
        assert_eq!(r.unwrap_err(), 1);
        assert_eq!(
            io.err(),
            "prog: 无效选项 -- 'q'\n尝试运行“prog --help”以获取更多信息。\n"
        );

        let owned: Vec<std::ffi::OsString> = vec!["--zero=1".into()];
        let mut io = MemIo::new("");
        let r = parse("prog", &owned, &opts(), &mut io.split(), &ctx, 1);
        assert_eq!(r.unwrap_err(), 1);
        assert_eq!(
            io.err(),
            "prog: 选项 '--zero' 不允许带参数\n尝试运行“prog --help”以获取更多信息。\n"
        );
    }
}
