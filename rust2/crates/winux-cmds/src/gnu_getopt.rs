//! glibc `getopt_long` for the GNU diffutils trio (`diff`, `sdiff`,
//! `diff3`; #1488, WinuxCmd #2004/#2001/#2000).
//!
//! The diffutils mains are getopt loops whose behavior depends on details
//! the shared `argopt` table cannot express: digit options that accumulate
//! across tokens (`diff -1 -2` is context 12), optional arguments
//! (`--context[=NUM]`, `--color[=WHEN]`), long names that themselves start
//! with a dash (diff3's `---no-directory`), and the permuted option tokens
//! GNU diff echoes in its `diff -r` per-pair header (`switch_string`, the
//! `argv[1..optind)` slice after permutation, `--` included). This module
//! reproduces glibc's permuting `getopt_long` one option at a time, so each
//! main validates values in argv order exactly where GNU does.
//!
//! Diagnostics use the shared getopt wordings from [`crate::argopt`]; the
//! caller adds the program prefix and the diffutils `try_help` tail.

use std::ffi::OsString;

use winux_core::{Ctx, Io};

use crate::argopt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HasArg {
    No,
    Required,
    Optional,
}

/// One `struct option` row.
pub struct LongOpt {
    pub name: &'static str,
    pub has_arg: HasArg,
    /// The value getopt returns (a short option character, or a private
    /// code above `0x100`).
    pub val: u32,
}

pub enum Next {
    /// An option and its argument, if any.
    Opt(u32, Option<String>),
    /// A getopt diagnostic (without the program prefix).
    Error(String),
    /// Option processing is over; operands are in [`Getopt::operands`].
    Done,
}

pub struct Getopt<'t> {
    args: Vec<String>,
    shortopts: &'static str,
    longopts: &'t [LongOpt],
    pos: usize,
    /// Byte offset of the next short option inside `args[pos]`.
    cluster: usize,
    posixly_correct: bool,
    finished: bool,
    operands: Vec<String>,
    option_tokens: Vec<String>,
}

impl<'t> Getopt<'t> {
    pub fn new(
        args: &[OsString],
        shortopts: &'static str,
        longopts: &'t [LongOpt],
        ctx: &Ctx,
    ) -> Self {
        Getopt {
            args: args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            shortopts,
            longopts,
            pos: 0,
            cluster: 0,
            // glibc stops permuting at the first operand when the variable
            // is merely present.
            posixly_correct: ctx.env.get("POSIXLY_CORRECT").is_some(),
            finished: false,
            operands: Vec::new(),
            option_tokens: Vec::new(),
        }
    }

    /// Operands in argv order (valid once [`Next::Done`] was returned).
    pub fn operands(&self) -> &[String] {
        &self.operands
    }

    /// The permuted `argv[1..optind)`: every option token and separate
    /// option argument in argv order, plus a `--` that ended the options.
    pub fn option_tokens(&self) -> &[String] {
        &self.option_tokens
    }

    /// GNU `argv[argc - 1]` after permutation: the last operand, else the
    /// last option token, else the program name.
    pub fn last_argv<'a>(&'a self, prog: &'a str) -> &'a str {
        self.operands
            .last()
            .or_else(|| self.option_tokens.last())
            .map(String::as_str)
            .unwrap_or(prog)
    }

    fn short_spec(&self, c: char) -> Option<HasArg> {
        if c == ':' || c == '+' || c == '-' {
            return None;
        }
        let s = self.shortopts.as_bytes();
        let mut i = 0usize;
        while i < s.len() {
            if s[i] as char == c {
                return Some(if s.get(i + 1) == Some(&b':') {
                    if s.get(i + 2) == Some(&b':') {
                        HasArg::Optional
                    } else {
                        HasArg::Required
                    }
                } else {
                    HasArg::No
                });
            }
            i += 1;
        }
        None
    }

    fn finish_with_rest(&mut self) {
        while self.pos < self.args.len() {
            self.operands.push(self.args[self.pos].clone());
            self.pos += 1;
        }
        self.finished = true;
    }

    pub fn next(&mut self, ctx: &Ctx) -> Next {
        if self.finished {
            return Next::Done;
        }
        if self.cluster > 0 {
            return self.next_short(ctx);
        }
        loop {
            if self.pos >= self.args.len() {
                self.finished = true;
                return Next::Done;
            }
            let arg = self.args[self.pos].clone();
            if arg == "--" {
                self.option_tokens.push(arg);
                self.pos += 1;
                self.finish_with_rest();
                return Next::Done;
            }
            if let Some(rest) = arg.strip_prefix("--") {
                self.option_tokens.push(arg.clone());
                self.pos += 1;
                return self.long_option(rest, ctx);
            }
            if arg.len() > 1 && arg.starts_with('-') {
                self.option_tokens.push(arg);
                self.cluster = 1;
                return self.next_short(ctx);
            }
            if self.posixly_correct {
                self.finish_with_rest();
                return Next::Done;
            }
            self.operands.push(arg);
            self.pos += 1;
        }
    }

    fn take_next_arg(&mut self) -> Option<String> {
        let v = self.args.get(self.pos)?.clone();
        self.option_tokens.push(v.clone());
        self.pos += 1;
        Some(v)
    }

    fn long_option(&mut self, rest: &str, ctx: &Ctx) -> Next {
        let longopts: &'t [LongOpt] = self.longopts;
        let (name, inline) = match rest.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (rest, None),
        };
        let found = match longopts.iter().find(|o| o.name == name) {
            Some(o) => o,
            None => {
                let candidates: Vec<&LongOpt> = longopts
                    .iter()
                    .filter(|o| o.name.starts_with(name))
                    .collect();
                match candidates.as_slice() {
                    [] => {
                        return Next::Error(argopt::unrecognized_option(ctx, &format!("--{rest}")))
                    }
                    [only] => *only,
                    [first, others @ ..] => {
                        let same = others
                            .iter()
                            .all(|o| o.val == first.val && o.has_arg == first.has_arg);
                        if !same {
                            let list: Vec<String> = candidates
                                .iter()
                                .map(|o| format!("'--{}'", o.name))
                                .collect();
                            return Next::Error(argopt::ambiguous_option(
                                ctx,
                                &format!("--{rest}"),
                                &list.join(" "),
                            ));
                        }
                        *first
                    }
                }
            }
        };
        let (val, canonical, has_arg) = (found.val, found.name, found.has_arg);
        match has_arg {
            HasArg::No => {
                if inline.is_some() {
                    return Next::Error(argopt::option_no_argument(ctx, &format!("--{canonical}")));
                }
                Next::Opt(val, None)
            }
            HasArg::Optional => Next::Opt(val, inline),
            HasArg::Required => match inline {
                Some(v) => Next::Opt(val, Some(v)),
                None => match self.take_next_arg() {
                    Some(v) => Next::Opt(val, Some(v)),
                    None => Next::Error(argopt::option_requires_argument(
                        ctx,
                        &format!("--{canonical}"),
                    )),
                },
            },
        }
    }

    fn next_short(&mut self, ctx: &Ctx) -> Next {
        let arg = self.args[self.pos].clone();
        let c = arg[self.cluster..].chars().next().unwrap_or('\0');
        let after = self.cluster + c.len_utf8();
        let rest = &arg[after..];
        let end_cluster = |this: &mut Self| {
            this.cluster = 0;
            this.pos += 1;
        };
        match self.short_spec(c) {
            None => {
                if rest.is_empty() {
                    end_cluster(self);
                } else {
                    self.cluster = after;
                }
                Next::Error(argopt::invalid_option(ctx, &c.to_string()))
            }
            Some(HasArg::No) => {
                if rest.is_empty() {
                    end_cluster(self);
                } else {
                    self.cluster = after;
                }
                Next::Opt(c as u32, None)
            }
            Some(HasArg::Optional) => {
                let value = (!rest.is_empty()).then(|| rest.to_string());
                end_cluster(self);
                Next::Opt(c as u32, value)
            }
            Some(HasArg::Required) => {
                if !rest.is_empty() {
                    let value = rest.to_string();
                    end_cluster(self);
                    return Next::Opt(c as u32, Some(value));
                }
                end_cluster(self);
                match self.take_next_arg() {
                    Some(v) => Next::Opt(c as u32, Some(v)),
                    None => {
                        Next::Error(argopt::short_option_requires_argument(ctx, &c.to_string()))
                    }
                }
            }
        }
    }
}

/// diffutils `try_help`: `<prog>: <reason>` (when given), then
/// `<prog>: Try '<prog> --help' for more information.`, status 2.
pub fn try_help(ctx: &Ctx, io: &mut Io, prog: &str, reason: Option<&str>) -> u32 {
    if let Some(r) = reason {
        let _ = writeln!(io.stderr, "{prog}: {r}");
    }
    let _ = writeln!(io.stderr, "{prog}: {}", winux_core::try_help(ctx, prog));
    2
}

/// glibc `strtoimax (s, &end, 10)`: leading white space, an optional sign
/// and digits; saturates on overflow. Returns the value and whether the
/// whole string was consumed (`*end == '\0'`).
pub fn strtoimax(s: &str) -> (i64, bool) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let digits_start = i;
    let mut value: i64 = 0;
    let mut overflow = false;
    while i < b.len() && b[i].is_ascii_digit() {
        let d = i64::from(b[i] - b'0');
        match value.checked_mul(10).and_then(|v| {
            if neg {
                v.checked_sub(d)
            } else {
                v.checked_add(d)
            }
        }) {
            Some(v) => value = v,
            None => overflow = true,
        }
        i += 1;
    }
    if i == digits_start {
        // No digits: strtoimax stores the original pointer.
        return (0, s.is_empty());
    }
    if overflow {
        value = if neg { i64::MIN } else { i64::MAX };
    }
    (value, i == b.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::ScratchCtx;

    const LONG: &[LongOpt] = &[
        LongOpt {
            name: "context",
            has_arg: HasArg::Optional,
            val: 'C' as u32,
        },
        LongOpt {
            name: "label",
            has_arg: HasArg::Required,
            val: 'L' as u32,
        },
        LongOpt {
            name: "ignore-case",
            has_arg: HasArg::No,
            val: 'i' as u32,
        },
        LongOpt {
            name: "ignore-blank-lines",
            has_arg: HasArg::No,
            val: 'B' as u32,
        },
        LongOpt {
            name: "-no-directory",
            has_arg: HasArg::No,
            val: 0x200,
        },
    ];

    fn all(args: &[&str]) -> (Vec<String>, Vec<String>, Vec<String>) {
        let sc = ScratchCtx::new("gnu-getopt");
        let ctx = sc.ctx();
        let os: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut g = Getopt::new(&os, "0123456789cC:iL:B", LONG, &ctx);
        let mut seen = Vec::new();
        loop {
            match g.next(&ctx) {
                Next::Opt(v, a) => seen.push(format!(
                    "{}={}",
                    char::from_u32(v)
                        .filter(|c| c.is_ascii_graphic())
                        .map(String::from)
                        .unwrap_or(v.to_string()),
                    a.unwrap_or_default()
                )),
                Next::Error(e) => {
                    seen.push(format!("ERR {e}"));
                    break;
                }
                Next::Done => break,
            }
        }
        (seen, g.operands().to_vec(), g.option_tokens().to_vec())
    }

    #[test]
    fn permutes_and_records_option_tokens() {
        let (seen, ops, toks) = all(&["a", "-c5", "--label", "X", "b", "--", "-i"]);
        assert_eq!(seen, vec!["c=", "5=", "L=X"]);
        assert_eq!(ops, vec!["a", "b", "-i"]);
        assert_eq!(toks, vec!["-c5", "--label", "X", "--"]);
    }

    #[test]
    fn optional_and_ambiguous_long_options() {
        let (seen, _, _) = all(&["--context", "--cont=7"]);
        assert_eq!(seen, vec!["C=", "C=7"]);
        let (seen, _, _) = all(&["--ignore"]);
        assert_eq!(
            seen,
            vec!["ERR option '--ignore' is ambiguous; possibilities: '--ignore-case' '--ignore-blank-lines'"]
        );
        let (seen, _, _) = all(&["---no"]);
        assert_eq!(seen, vec!["512="]);
        let (seen, _, _) = all(&["--bogus=1"]);
        assert_eq!(seen, vec!["ERR unrecognized option '--bogus=1'"]);
        let (seen, _, _) = all(&["--ignore-case=x"]);
        assert_eq!(
            seen,
            vec!["ERR option '--ignore-case' doesn't allow an argument"]
        );
        let (seen, _, _) = all(&["-L"]);
        assert_eq!(seen, vec!["ERR option requires an argument -- 'L'"]);
        let (seen, _, _) = all(&["-q"]);
        assert_eq!(seen, vec!["ERR invalid option -- 'q'"]);
    }

    #[test]
    fn strtoimax_matches_glibc() {
        assert_eq!(strtoimax("12"), (12, true));
        assert_eq!(strtoimax(" +7"), (7, true));
        assert_eq!(strtoimax("-5"), (-5, true));
        assert_eq!(strtoimax(""), (0, true));
        assert_eq!(strtoimax("x"), (0, false));
        assert_eq!(strtoimax("3x"), (3, false));
        assert_eq!(strtoimax("99999999999999999999999"), (i64::MAX, true));
    }
}
