//! `clear` — ncurses `clear` semantics, ported for WinuxCmd 2.0 (#1488).
//!
//! Oracle: `/usr/bin/clear` from ncurses 6.4.20240113 under WSL. The
//! behaviour is ncurses', not coreutils', and every rule below is a probed
//! byte row (`probe-clear*.sh` in the lane worktree, run as
//! `wsl bash /mnt/d/repo/pr-wave11/lane-clear/probe-clear3.sh` — the
//! `-T`/`-h`/exit-status matrix is in `probe-clear4.sh`):
//!
//! | probe                                  | oracle                                      |
//! |----------------------------------------|---------------------------------------------|
//! | `clear` (TERM unset)                   | stderr `TERM environment variable not set.`, rc 1, empty stdout |
//! | same with `-x`                         | identical: the check precedes any escape     |
//! | `env -u TERM clear -V`                 | `ncurses 6.4.20240113`, rc 0 (we print the WinuxCmd-bundled 6.6.20251230) |
//! | `env -u TERM clear -T xterm` / `-Txterm` | xterm bytes, rc 0                          |
//! | `TERM=xterm clear`                     | `ESC[H ESC[2J ESC[3J`, rc 0                  |
//! | `TERM=xterm clear -x`                  | `ESC[H ESC[2J`, rc 0                         |
//! | `TERM=screen clear`                    | `ESC[H ESC[J` (no E3)                        |
//! | `TERM=linux clear`                     | `ESC[H ESC[J ESC[3J`                         |
//! | `TERM=xterm-256color clear`            | `ESC[H ESC[2J ESC[3J`                        |
//! | `TERM=dumb clear` (and `-x`, `-Tdumb`) | empty stdout, rc 1                           |
//! | `TERM= clear`                          | stderr `'': unknown terminal type.`, rc 1     |
//! | `TERM=nonexistent clear`               | stderr `'nonexistent': unknown terminal type.`, rc 1 |
//! | `clear -T` (no value)                  | `option requires an argument -- 'T'`, rc 1    |
//! | `clear -h` / `--help`                  | `invalid option -- 'h'` / `-'`, usage, rc 1   |
//! | `clear foo` (operand)                  | ignored, xterm bytes, rc 0                    |
//!
//! ncurses writes the capability string through a pipe exactly as it does
//! on a pty (`script -q -c clear`, TERM=xterm, byte-identical), so this
//! library needs no stdio class: the one fact a pty adds — entering and
//! leaving program mode via `tcsetattr` — produces no bytes, and ncurses'
//! `clear` never emits `rmcup`, so there is no reset escape to reproduce.
//! Termios is out of reach for the library anyway (#1487: a command never
//! asks the process for a handle).
//!
//! The capability bytes are the two terminal families the oracle actually
//! shows: a `clear`/`home` terminal (xterm, linux, screen, xterm-256color)
//! and `dumb`, whose terminfo has no `clear` capability — ncurses reports
//! the failure status with no output.

use std::ffi::OsString;
use std::io::Write;

use crate::argopt;
use crate::gnuhelp;
use winux_core::{CmdResult, Ctx, Io, usage_error};

const CLEAR_HELP: &str = "\
Usage: clear [OPTIONS]
Clear the terminal screen.

Options:
  -T TERM     use this instead of $TERM
  -V          print curses-version
  -x          do not try to clear scrollback
";

/// ncurses' failure status for a missing or unusable terminal description.
const ERR_STATUS: u32 = 1;

/// The `home`/`clear` pair for `term`, or `None` when setupterm would fail.
///
/// `scrollback` appends the E3 extension (`ESC[3J`) unless `-x` was given.
/// `screen` is the one probed terminal whose `clear` capability is the
/// non-erase `ESC[J`; linux keeps E3. `dumb` has neither capability, so the
/// caller writes nothing and reports the failure status. Any other name has
/// no terminfo entry in the oracle's database either, and ncurses answers
/// `: unknown terminal type.` — modelling it as xterm would clear the screen
/// on a terminal we know nothing about, so it stays an error.
fn capability(term: &str, scrollback: bool) -> Option<&'static [u8]> {
    const XTERM: &[u8] = b"\x1b[H\x1b[2J\x1b[3J";
    const XTERM_3J: &[u8] = b"\x1b[H\x1b[2J";
    const SCREEN: &[u8] = b"\x1b[H\x1b[J";
    const SCREEN_3J: &[u8] = b"\x1b[H\x1b[J\x1b[3J";
    const DUMB: &[u8] = b"";
    match term {
        "dumb" => Some(DUMB),
        "screen" => Some(SCREEN),
        t if t.starts_with("screen.") => Some(SCREEN),
        t if t.starts_with("linux") => Some(if scrollback { SCREEN_3J } else { SCREEN }),
        "xterm" | "xterm-256color" => Some(if scrollback { XTERM } else { XTERM_3J }),
        t if t.starts_with("xterm") || t.starts_with("vt") || t.starts_with("ansi") => {
            Some(if scrollback { XTERM } else { XTERM_3J })
        }
        _ => None,
    }
}

pub fn clear_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut no_scrollback = false;
    let mut print_curses_ver = false;
    let mut explicit_term: Option<String> = None;
    let mut no_more_opts = false;

    let mut it = args.iter();
    while let Some(a) = it.next() {
        let s = a.to_string_lossy();
        if no_more_opts || s == "-" || !s.starts_with('-') {
            // ncurses' clear takes no operands; the oracle ignores them.
            continue;
        }
        if s == "--" {
            no_more_opts = true;
            continue;
        }
        if s.starts_with("--") {
            // The oracle has no long options: `--help` and `--version` are
            // `invalid option -- '-'` plus the usage block, exit 1.
            let msg = argopt::invalid_option(ctx, "-");
            let _ = usage_error(ctx, io, "clear", &msg);
            io.stderr.write_all(CLEAR_HELP.as_bytes())?;
            return Ok(ERR_STATUS);
        }
        // getopt cluster: `-xV`, `-Txterm`, `-x -T xterm`.
        let chars: Vec<char> = s.chars().skip(1).collect();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                'V' => print_curses_ver = true,
                'x' => no_scrollback = true,
                'T' => {
                    let rest: String = chars[i + 1..].iter().collect();
                    let value = if !rest.is_empty() {
                        rest
                    } else if let Some(next) = it.next() {
                        next.to_string_lossy().into_owned()
                    } else {
                        let msg = argopt::short_option_requires_argument(ctx, "T");
                        let _ = usage_error(ctx, io, "clear", &msg);
                        io.stderr.write_all(CLEAR_HELP.as_bytes())?;
                        return Ok(ERR_STATUS);
                    };
                    explicit_term = Some(value);
                    break;
                }
                c => {
                    // `-h` is not an option either: `invalid option -- 'h'`,
                    // usage, exit 1.
                    let msg = argopt::invalid_option(ctx, &c.to_string());
                    let _ = usage_error(ctx, io, "clear", &msg);
                    io.stderr.write_all(CLEAR_HELP.as_bytes())?;
                    return Ok(ERR_STATUS);
                }
            }
            i += 1;
        }
    }

    // `-V` answers before setupterm (probed: `env -u TERM clear -V` -> rc 0).
    if print_curses_ver {
        writeln!(io.stdout, "ncurses 6.6.20251230")?;
        return Ok(0);
    }

    let term = match explicit_term {
        Some(t) => t,
        None => match ctx.env.get("TERM") {
            Some(v) => v.to_string_lossy().into_owned(),
            None => {
                // TERM is not optional and no escape byte reaches stdout.
                writeln!(io.stderr, "TERM environment variable not set.")?;
                return Ok(ERR_STATUS);
            }
        },
    };

    match capability(&term, !no_scrollback) {
        Some(bytes) => {
            io.stdout.write_all(bytes)?;
            // `dumb` has no clear capability: ncurses reports failure.
            Ok(if bytes.is_empty() { ERR_STATUS } else { 0 })
        }
        None => {
            writeln!(io.stderr, "'{term}': unknown terminal type.")?;
            Ok(ERR_STATUS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_with(term: Option<&str>, args: &[&str]) -> (u32, String, String) {
        let mut sc = ScratchCtx::new("clear-test");
        if let Some(t) = term {
            sc.env.set("TERM", t);
        }
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = clear_cmd(&os_args, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    fn run(args: &[&str]) -> (u32, String, String) {
        run_with(Some("xterm"), args)
    }

    #[test]
    fn xterm_sequence_and_x_flag() {
        assert_eq!(run(&[]), (0, "\x1b[H\x1b[2J\x1b[3J".into(), String::new()));
        assert_eq!(run(&["-x"]), (0, "\x1b[H\x1b[2J".into(), String::new()));
        assert_eq!(
            run(&["-V"]),
            (0, "ncurses 6.6.20251230\n".into(), String::new())
        );
    }

    // Oracle probe: `clear` with TERM unset -> "TERM environment variable not
    // set." on stderr, rc 1, empty stdout, with and without -x.
    #[test]
    fn term_unset_is_an_error_with_no_escapes() {
        for args in [&[][..], &["-x"][..]] {
            let (rc, out, err) = run_with(None, args);
            assert_eq!(rc, 1, "args={args:?}");
            assert!(out.is_empty(), "stdout must stay empty: {out:?}");
            assert_eq!(err, "TERM environment variable not set.\n");
        }
    }

    // Oracle probe: `env -u TERM clear -V` -> version, rc 0.
    #[test]
    fn curses_version_wins_over_missing_term() {
        assert_eq!(
            run_with(None, &["-V"]),
            (0, "ncurses 6.6.20251230\n".into(), String::new())
        );
    }

    // Oracle probe: `env -u TERM clear -T xterm` and `-Txterm` -> xterm bytes.
    #[test]
    fn dash_t_overrides_term() {
        let want = (0, "\x1b[H\x1b[2J\x1b[3J".to_string(), String::new());
        assert_eq!(run_with(None, &["-T", "xterm"]), want);
        assert_eq!(run_with(None, &["-Txterm"]), want);
        assert_eq!(
            run_with(Some("screen"), &["-Txterm", "-x"]),
            (0, "\x1b[H\x1b[2J".into(), String::new())
        );
    }

    // Oracle probes: screen -> ESC[H ESC[J (no E3); linux keeps E3;
    // xterm-256color matches xterm.
    #[test]
    fn terminfo_families() {
        assert_eq!(run_with(Some("screen"), &[]).1, "\x1b[H\x1b[J");
        assert_eq!(run_with(Some("linux"), &[]).1, "\x1b[H\x1b[J\x1b[3J");
        assert_eq!(run_with(Some("linux"), &["-x"]).1, "\x1b[H\x1b[J");
        assert_eq!(
            run_with(Some("xterm-256color"), &[]).1,
            "\x1b[H\x1b[2J\x1b[3J"
        );
    }

    // Oracle probe: `TERM=dumb clear` writes nothing and exits 1, for the
    // bare form, with -x and via -T.
    #[test]
    fn dumb_terminal_writes_nothing_and_fails() {
        for args in [&[][..], &["-x"][..], &["-Tdumb"][..]] {
            let (rc, out, err) = run_with(Some("dumb"), args);
            assert_eq!(rc, 1, "args={args:?}");
            assert!(out.is_empty());
            assert!(err.is_empty());
        }
    }

    // Oracle probe: empty TERM and an unknown name are both
    // "'<term>': unknown terminal type." with rc 1.
    #[test]
    fn unknown_terminal_type_errors() {
        assert_eq!(
            run_with(Some(""), &[]),
            (1, String::new(), "'': unknown terminal type.\n".into())
        );
        assert_eq!(
            run_with(Some("nonexistent"), &[]),
            (
                1,
                String::new(),
                "'nonexistent': unknown terminal type.\n".into()
            )
        );
    }

    // Oracle probes: `-xV` prints the version (clustered), operands are
    // ignored, and `-h`/`--help`/`--version` are invalid options that print
    // the usage block on stderr and exit 1.
    #[test]
    fn clusters_operands_and_usage_paths() {
        assert_eq!(
            run_with(None, &["-xV"]),
            (0, "ncurses 6.6.20251230\n".into(), String::new())
        );
        assert_eq!(
            run(&["foo"]),
            (0, "\x1b[H\x1b[2J\x1b[3J".into(), String::new())
        );

        for (args, want) in [
            (&["-h"][..], "invalid option -- 'h'"),
            (&["--help"][..], "invalid option -- '-'"),
            (&["--version"][..], "invalid option -- '-'"),
        ] {
            let (rc, out, err) = run(args);
            assert_eq!(rc, 1, "args={args:?}");
            assert!(out.is_empty(), "args={args:?}");
            assert!(err.contains(want), "args={args:?} err={err:?}");
            assert!(err.contains("Usage: clear [OPTIONS]"));
        }
    }

    #[test]
    fn invalid_option_rejected() {
        let (rc, _, err) = run(&["-Q"]);
        assert_eq!(rc, 1);
        assert!(err.contains("invalid option -- 'Q'"));

        let (rc, _, err) = run_with(None, &["-T"]);
        assert_eq!(rc, 1);
        assert!(err.contains("option requires an argument -- 'T'"));
    }
}
