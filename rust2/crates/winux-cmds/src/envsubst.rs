//! `envsubst` — substitute environment variables in standard input (`#1488`).
//!
//! Ported from `src/commands/envsubst.cpp` (`std`-only, explicit `Io`/`Ctx`).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{Read, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('v'),
        long: "variables",
        takes_value: false,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
];

const HELP: &str = "\
Usage: envsubst [OPTION] [SHELL-FORMAT]
Substitute environment variables in standard input.

  -v, --variables   output variables occurring in SHELL-FORMAT
      --help        display this help and exit
  -V, --version     output version information and exit

Examples:
  echo 'hello $USER' | envsubst
  envsubst '$HOME ${USER}' < template.txt
";

fn is_var_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_var_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn extract_variables(text: &str) -> BTreeSet<String> {
    let mut vars = BTreeSet::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'$' || i + 1 >= bytes.len() {
            i += 1;
            continue;
        }
        if bytes[i + 1] == b'{' {
            let name_start = i + 2;
            if name_start >= bytes.len() || !is_var_start(bytes[name_start]) {
                i += 1;
                continue;
            }
            let mut pos = name_start + 1;
            while pos < bytes.len() && is_var_char(bytes[pos]) {
                pos += 1;
            }
            if pos < bytes.len() && bytes[pos] == b'}' {
                vars.insert(text[name_start..pos].to_string());
                i = pos + 1;
                continue;
            }
            i += 1;
            continue;
        }
        if !is_var_start(bytes[i + 1]) {
            i += 1;
            continue;
        }
        let name_start = i + 1;
        let mut pos = name_start + 1;
        while pos < bytes.len() && is_var_char(bytes[pos]) {
            pos += 1;
        }
        vars.insert(text[name_start..pos].to_string());
        i = pos;
    }
    vars
}

fn get_env_value(ctx: &Ctx, name: &str) -> String {
    ctx.env
        .get(name)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn should_replace(name: &str, allowlist: Option<&BTreeSet<String>>) -> bool {
    match allowlist {
        None => true,
        Some(set) => set.contains(name),
    }
}

fn substitute(ctx: &Ctx, input: &str, allowlist: Option<&BTreeSet<String>>) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'$' || i + 1 >= bytes.len() {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if bytes[i + 1] == b'{' {
            let name_start = i + 2;
            if name_start >= bytes.len() || !is_var_start(bytes[name_start]) {
                out.push('$');
                i += 1;
                continue;
            }
            let mut pos = name_start + 1;
            while pos < bytes.len() && is_var_char(bytes[pos]) {
                pos += 1;
            }
            if pos >= bytes.len() || bytes[pos] != b'}' {
                out.push('$');
                i += 1;
                continue;
            }
            let name = &input[name_start..pos];
            if should_replace(name, allowlist) {
                out.push_str(&get_env_value(ctx, name));
            } else {
                out.push_str(&input[i..=pos]);
            }
            i = pos + 1;
            continue;
        }
        if !is_var_start(bytes[i + 1]) {
            out.push('$');
            i += 1;
            continue;
        }
        let name_start = i + 1;
        let mut pos = name_start + 1;
        while pos < bytes.len() && is_var_char(bytes[pos]) {
            pos += 1;
        }
        let name = &input[name_start..pos];
        if should_replace(name, allowlist) {
            out.push_str(&get_env_value(ctx, name));
        } else {
            out.push_str(&input[i..pos]);
        }
        i = pos;
    }
    out
}

pub fn envsubst_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("envsubst", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("envsubst", "WinuxCmd")
        );
        return Ok(0);
    }

    let variables_only = parsed.has("variables");
    if parsed.positionals.len() > 1 {
        let _ = writeln!(io.stderr, "envsubst: too many arguments");
        let _ = writeln!(io.stderr, "Try 'envsubst --help' for more information.");
        return Ok(1);
    }

    let allowlist = parsed
        .positionals
        .first()
        .map(|s| extract_variables(&s.to_string_lossy()));

    if variables_only {
        let Some(vars) = allowlist else {
            let _ = writeln!(io.stderr, "envsubst: missing SHELL-FORMAT for --variables");
            return Ok(1);
        };
        for name in vars {
            let _ = writeln!(io.stdout, "{name}");
        }
        return Ok(0);
    }

    let mut buf = Vec::new();
    io.stdin.read_to_end(&mut buf)?;
    let input = String::from_utf8_lossy(&buf);
    let out = substitute(ctx, &input, allowlist.as_ref());
    io.stdout.write_all(out.as_bytes())?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn substitute_all_and_allowlist() {
        let mut sc = ScratchCtx::new("envsubst-basic");
        sc.env.set("FOO", "hello");
        sc.env.set("BAR", "world");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("$FOO ${BAR} $MISSING");
        assert_eq!(envsubst_cmd(&[], &mut io1.split(), &ctx).unwrap(), 0);
        assert_eq!(io1.out(), "hello world ");

        let mut io2 = MemIo::new("$FOO ${BAR}");
        let args = vec![OsString::from("$FOO")];
        assert_eq!(envsubst_cmd(&args, &mut io2.split(), &ctx).unwrap(), 0);
        assert_eq!(io2.out(), "hello ${BAR}");
    }

    #[test]
    fn variables_mode_lists_sorted_unique() {
        let sc = ScratchCtx::new("envsubst-vars");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let args = vec![OsString::from("-v"), OsString::from("$Z ${A} $Z")];
        assert_eq!(envsubst_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.out(), "A\nZ\n");
    }
}
