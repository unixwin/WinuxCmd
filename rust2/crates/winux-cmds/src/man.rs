//! `man` — the manual pager (`#1488` man lane).
//!
//! Ported from `src/commands/man.cpp` (`std`-only, explicit `Io`/`Ctx`).
//!
//! # What is ported and what is not
//!
//! The product does not render man pages: it formats a page from each
//! command's `REGISTER_COMMAND` metadata (`format_man_text`) and shows it
//! through the built-in pager. Rendering therefore stays where it is — this
//! module is argument resolution, name lookup, and the handoff. The page text
//! comes from the host ([`winux_core::page::PageSource`]) on the product path
//! and is absent on the driver path, where only existence is answerable.
//!
//! # What the gate gates
//!
//! Every strict row is a face man-db also words, probed against man-db 2.12.0:
//!
//! * an unknown page: rc **16**, `No manual entry for <name>` on stderr,
//!   **unprefixed** (man-db does not say `man:`);
//! * an unknown keyword: rc **16**, `<kw>: nothing appropriate.` on stderr,
//!   also unprefixed;
//! * option grammar: man-db's own `Try 'man --help' or 'man --usage' for more
//!   information.` line, and its `option requires an argument -- 'C'` /
//!   `unrecognized option '--bogus'` wording.
//!
//! The page body, `-l`, a matching `-k`, `-w <page>` and `--version` are
//! product shapes: their bytes cannot equal man-db's (different page source,
//! different index, different program name), so they are `win` rows and this
//! module documents *why* rather than pretending.
//!
//! **No strict row may depend on which source answered.** The driver has no
//! host (`PageSource::None`, 97 Rust names), the product has 178 REGISTER
//! names; the strict faces above are name-independent by construction, and
//! [`exists`] makes the fallback explicit.

use std::ffi::OsString;
use std::io::Write;

use winux_core::page::PageSource;
use winux_core::{tr, CmdResult, Ctx, Io};

/// man-db's exit status for a page or keyword it cannot find.
const EXIT_NO_ENTRY: u32 = 16;

/// The option grammar is the product's `MAN_OPTIONS` (16 entries), which is
/// man-db's subset the product keeps. Long-only options are listed so the
/// abbreviation/ambiguity rules match the table the product registers.
struct Opt {
    short: Option<char>,
    long: &'static str,
    takes_value: bool,
    /// Rejected with the `[DIFFERS]` message instead of running.
    differs: bool,
}

const OPTS: &[Opt] = &[
    // [EXT] product-only: list the registered pages.
    Opt {
        short: Some('l'),
        long: "list",
        takes_value: false,
        differs: false,
    },
    Opt {
        short: Some('w'),
        long: "where",
        takes_value: false,
        differs: false,
    },
    Opt {
        short: Some('a'),
        long: "all",
        takes_value: false,
        differs: false,
    },
    Opt {
        short: Some('k'),
        long: "apropos",
        takes_value: false,
        differs: false,
    },
    Opt {
        short: Some('7'),
        long: "ascii",
        takes_value: false,
        differs: false,
    },
    Opt {
        short: None,
        long: "catman",
        takes_value: false,
        differs: true,
    },
    Opt {
        short: Some('C'),
        long: "config-file",
        takes_value: true,
        differs: false,
    },
    Opt {
        short: Some('d'),
        long: "debug",
        takes_value: false,
        differs: false,
    },
    Opt {
        short: Some('D'),
        long: "default",
        takes_value: false,
        differs: false,
    },
    Opt {
        short: Some('P'),
        long: "pager",
        takes_value: true,
        differs: false,
    },
    Opt {
        short: Some('t'),
        long: "troff",
        takes_value: false,
        differs: true,
    },
    Opt {
        short: Some('T'),
        long: "troff-device",
        takes_value: true,
        differs: true,
    },
    Opt {
        short: Some('Z'),
        long: "ditroff",
        takes_value: false,
        differs: true,
    },
    Opt {
        short: Some('H'),
        long: "html",
        takes_value: false,
        differs: true,
    },
    Opt {
        short: Some('V'),
        long: "version",
        takes_value: false,
        differs: false,
    },
];

/// What the scan decided.
#[derive(Default)]
struct Scan {
    list: bool,
    where_: bool,
    apropos: bool,
    all: bool,
    debug: bool,
    config_file: Option<String>,
    /// A `[DIFFERS]` option was named; the message is produced later so the
    /// diagnostics keep the product's wording.
    differs: Option<&'static str>,
    version: bool,
    help: bool,
    operands: Vec<String>,
    /// First unrecognized option, already formatted for the diagnostic.
    bad_option: Option<String>,
    /// A `-C`/`-P` with no value.
    missing_value: Option<char>,
}

fn find_short(c: char) -> Option<&'static Opt> {
    OPTS.iter().find(|o| o.short == Some(c))
}

/// getopt_long's exact-then-unique-prefix rule over the option table plus the
/// virtual `--help`/`--usage`. `--usage` is accepted because man-db's own
/// diagnostics point at it; it prints the short usage.
fn find_long(name: &str) -> Option<Result<&'static Opt, &'static str>> {
    if name == "help" {
        return Some(Err("help"));
    }
    if name == "usage" {
        return Some(Err("usage"));
    }
    if let Some(o) = OPTS.iter().find(|o| o.long == name) {
        return Some(Ok(o));
    }
    if name.is_empty() {
        return None;
    }
    let mut hits = OPTS.iter().filter(|o| o.long.starts_with(name));
    match (hits.next(), hits.next()) {
        (Some(o), None) => Some(Ok(o)),
        _ => None,
    }
}

fn scan(args: &[OsString]) -> Scan {
    let mut s = Scan::default();
    let mut i = 0usize;
    let mut no_more_options = false;
    while i < args.len() {
        let tok = args[i].to_string_lossy().into_owned();
        if no_more_options {
            s.operands.push(tok);
            i += 1;
            continue;
        }
        if tok == "--" {
            no_more_options = true;
            i += 1;
            continue;
        }
        if let Some(rest) = tok.strip_prefix("--") {
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (rest, None),
            };
            let Some(resolved) = find_long(name) else {
                if s.bad_option.is_none() {
                    s.bad_option = Some(format!("--{rest}"));
                }
                i += 1;
                continue;
            };
            let Ok(opt) = resolved else {
                // --help / --usage both print the short usage block.
                let _ = resolved;
                s.help = true;
                i += 1;
                continue;
            };
            if opt.takes_value {
                let value = match inline {
                    Some(v) => Some(v),
                    None if i + 1 < args.len() => {
                        i += 1;
                        Some(args[i].to_string_lossy().into_owned())
                    }
                    None => {
                        s.missing_value = opt.short.or_else(|| opt.long.chars().next());
                        None
                    }
                };
                if let Some(v) = value {
                    apply_value(&mut s, opt, v);
                }
            } else if inline.is_some() {
                // getopt_long rejects a value on a flag: "option '--x' doesn't
                // allow an argument", which the strict grammar row can carry
                // once probed; until then treat it as the unrecognized token.
                if s.bad_option.is_none() {
                    s.bad_option = Some(format!("--{rest}"));
                }
            } else {
                apply_flag(&mut s, opt);
            }
            i += 1;
            continue;
        }
        if tok.len() > 1 && tok.starts_with('-') {
            let chars: Vec<char> = tok.chars().skip(1).collect();
            let mut ci = 0usize;
            while ci < chars.len() {
                let c = chars[ci];
                match find_short(c) {
                    Some(opt) if opt.takes_value => {
                        let rest: String = chars[ci + 1..].iter().collect();
                        let value = if !rest.is_empty() {
                            Some(rest)
                        } else if i + 1 < args.len() {
                            i += 1;
                            Some(args[i].to_string_lossy().into_owned())
                        } else {
                            s.missing_value = Some(c);
                            None
                        };
                        if let Some(v) = value {
                            apply_value(&mut s, opt, v);
                        }
                        ci = chars.len();
                    }
                    Some(opt) => {
                        apply_flag(&mut s, opt);
                        ci += 1;
                    }
                    None => {
                        if s.bad_option.is_none() {
                            s.bad_option = Some(format!("-{c}"));
                        }
                        ci = chars.len();
                    }
                }
            }
            i += 1;
            continue;
        }
        s.operands.push(tok);
        i += 1;
    }
    s
}

fn apply_flag(s: &mut Scan, opt: &Opt) {
    if opt.differs {
        // Keep the first one; man-db reports the first terminating error.
        if s.differs.is_none() {
            s.differs = Some(opt.long);
        }
        return;
    }
    match opt.long {
        "list" => s.list = true,
        "where" => s.where_ = true,
        "apropos" => s.apropos = true,
        "all" => s.all = true,
        "debug" => s.debug = true,
        "version" => s.version = true,
        _ => {}
    }
}

fn apply_value(s: &mut Scan, opt: &Opt, value: String) {
    if opt.differs {
        if s.differs.is_none() {
            s.differs = Some(opt.long);
        }
        return;
    }
    if opt.long == "config-file" {
        s.config_file = Some(value);
    }
    // `-P`/`--pager` is accepted and ignored: the built-in pager is always
    // used (the product's documented [DIFFERS]).
}

/// The `Try` line man-db prints after an option error. It is man's own,
/// **not** coreutils' `Try '<prog> --help' for more information.`, which is
/// why it is a separate key.
fn try_line(ctx: &Ctx) -> String {
    tr!(
        ctx,
        "command.man.try_help",
        "Try 'man --help' or 'man --usage' for more information."
    )
}

/// Whether `name` is a page on this invocation's source.
///
/// Host first (the product's 178 REGISTER names), then the Rust registry's 97
/// names. The *answer* differs between the two — that is why no strict row
/// asks this question.
fn exists(ctx: &Ctx, name: &str) -> bool {
    let source = ctx.host.page_source();
    if let Some(names) = source.names() {
        return names.iter().any(|n| n == name);
    }
    crate::registry().into_iter().any(|(n, _)| n == name)
}

/// The page text, when the host has one. The driver always gets `None`.
fn page_text(ctx: &Ctx, name: &str) -> Option<String> {
    ctx.host.page_source().page(name)
}

/// man-db's unknown-page diagnostic. Unprefixed on purpose (probed 2.12.0:
/// `No manual entry for nosuchcommand`, rc 16, stderr).
fn no_entry(ctx: &Ctx, name: &str) -> String {
    tr!(
        ctx,
        "command.man.error.no_entry",
        "No manual entry for {name}",
        name = name
    )
}

/// man-db's unknown-keyword diagnostic. Also unprefixed.
fn nothing_appropriate(ctx: &Ctx, keyword: &str) -> String {
    tr!(
        ctx,
        "command.man.error.nothing_appropriate",
        "{keyword}: nothing appropriate.",
        keyword = keyword
    )
}

/// The synthetic `-w` path the product uses. **Not** GNU-compatible by
/// design: man-db prints a real `.../man1/x.1.gz`, which cannot exist on
/// Windows and could not be opened by anyone who read it, so the product
/// prints a path that names the product's own store instead.
fn where_path(ctx: &Ctx, name: &str) -> String {
    tr!(
        ctx,
        "command.man.where_path",
        "winuxcmd/man/{name}.txt",
        name = name
    )
}

fn no_operand_usage(ctx: &Ctx, io: &mut Io) -> u32 {
    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.man.error.what_page",
            "What manual page do you want?"
        )
    );
    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.man.error.what_page_hint",
            "For example, try 'man man'."
        )
    );
    1
}

pub fn man_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let s = scan(args);

    // Option errors terminate before any lookup, in man-db's order:
    // unrecognized option, then a missing argument, then [DIFFERS].
    if let Some(bad) = &s.bad_option {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.man.error.unrecognized_option",
                "man: unrecognized option '{option}'",
                option = bad
            )
        );
        let _ = writeln!(io.stderr, "{}", try_line(ctx));
        return Ok(1);
    }
    if let Some(c) = s.missing_value {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.man.error.option_requires_argument",
                "man: option requires an argument -- '{option}'",
                option = c
            )
        );
        let _ = writeln!(io.stderr, "{}", try_line(ctx));
        return Ok(1);
    }
    if let Some(opt) = s.differs {
        // The product's [DIFFERS] wording, kept verbatim.
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.man.error.differs_unavailable",
                "man: [DIFFERS] --{option} is not available on Windows",
                option = opt
            )
        );
        return Ok(1);
    }
    if s.help {
        let _ = write!(io.stdout, "{}", crate::gnuhelp::man_usage(ctx));
        return Ok(0);
    }
    if s.version {
        // The product's branded block. Printing man-db's `man 2.12.0` would
        // be a false claim about which program this is.
        let _ = write!(io.stdout, "{}", crate::gnuhelp::man_version(ctx));
        return Ok(0);
    }

    // -C: the file must exist; its contents do not apply to the registry.
    if let Some(path) = &s.config_file {
        let resolved = crate::fsutil::resolve(ctx, path);
        if !std::path::Path::new(&resolved).exists() {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.man.error.cannot_open_config",
                    "man: cannot open config file '{path}'",
                    path = path
                )
            );
            return Ok(1);
        }
    }

    if s.list {
        let mut names: Vec<String> = match ctx.host.page_source().names() {
            Some(names) => names,
            None => crate::registry()
                .into_iter()
                .map(|(n, _)| n.to_string())
                .collect(),
        };
        names.sort();
        names.dedup();
        let header = tr!(ctx, "command.man.list_header", "Available commands:");
        let _ = writeln!(io.stdout, "{header}");
        for name in &names {
            let _ = writeln!(io.stdout, "  {name}");
        }
        return Ok(0);
    }

    if s.apropos {
        if s.operands.is_empty() {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.man.error.apropos_requires_keyword",
                    "man: --apropos requires a keyword"
                )
            );
            return Ok(1);
        }
        let mut any = false;
        let source = ctx.host.page_source();
        let names: Vec<String> = match source.names() {
            Some(names) => names,
            None => crate::registry()
                .into_iter()
                .map(|(n, _)| n.to_string())
                .collect(),
        };
        for keyword in &s.operands {
            let needle = keyword.to_ascii_lowercase();
            let mut matched = false;
            for name in &names {
                // man-db searches an index of 7313 pages; the product searches
                // its registered names. Different questions - a `win` face.
                if name.to_ascii_lowercase().contains(&needle) {
                    let _ = writeln!(io.stdout, "{name} - {name}");
                    matched = true;
                    any = true;
                }
            }
            if !matched {
                let _ = writeln!(io.stderr, "{}", nothing_appropriate(ctx, keyword));
            }
        }
        return Ok(if any { 0 } else { EXIT_NO_ENTRY });
    }

    if s.where_ {
        let mut rc = 0;
        for name in &s.operands {
            if s.debug {
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.man.debug.looking_for",
                        "man: [debug] looking for page '{name}'",
                        name = name
                    )
                );
            }
            if !exists(ctx, name) {
                let _ = writeln!(io.stderr, "{}", no_entry(ctx, name));
                rc = EXIT_NO_ENTRY;
                continue;
            }
            let _ = writeln!(io.stdout, "{}", where_path(ctx, name));
        }
        return Ok(rc);
    }

    if s.operands.is_empty() {
        return Ok(no_operand_usage(ctx, io));
    }

    let mut rc = 0;
    for name in &s.operands {
        if s.debug {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.man.debug.looking_for",
                    "man: [debug] looking for page '{name}'",
                    name = name
                )
            );
        }
        match page_text(ctx, name) {
            Some(text) => {
                let text = if text.ends_with('\n') {
                    text
                } else {
                    format!("{text}\n")
                };
                let _ = write!(io.stdout, "{text}");
            }
            None => {
                // No host page and no page text: the driver answers existence
                // only. A known name still reports "no page text here" via the
                // same no-entry diagnostic so the two paths agree on rc for an
                // unknown name, and a known name prints nothing (the body is a
                // `win` face, never a strict one).
                if !exists(ctx, name) {
                    let _ = writeln!(io.stderr, "{}", no_entry(ctx, name));
                    rc = EXIT_NO_ENTRY;
                }
            }
        }
    }
    Ok(rc)
}

#[cfg(test)]
mod tests;
