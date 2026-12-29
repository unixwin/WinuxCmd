//! `more` — file perusal filter for crt viewing (`#1488`).
//!
//! Ported from `src/commands/more.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};

use winux_core::{CmdResult, Ctx, Io, StdioMeta};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('d'), long: "silent", takes_value: false },
    OptSpec { short: Some('f'), long: "logical", takes_value: false },
    OptSpec { short: Some('l'), long: "no-pause", takes_value: false },
    OptSpec { short: Some('c'), long: "print-over", takes_value: false },
    OptSpec { short: Some('p'), long: "clean-print", takes_value: false },
    OptSpec { short: Some('e'), long: "exit-on-eof", takes_value: false },
    OptSpec { short: Some('s'), long: "squeeze", takes_value: false },
    OptSpec { short: Some('u'), long: "plain", takes_value: false },
    OptSpec { short: Some('n'), long: "lines", takes_value: true },
    OptSpec { short: Some('V'), long: "version", takes_value: false },
];

const HELP: &str = "\
Usage: more [OPTION]... [FILE]...
Display the contents of a file, one screenful at a time.

  -d, --silent          display help instead of ring bell
  -f, --logical         count logical lines, not screen lines
  -l, --no-pause        suppress pause after form feeds
  -c, --print-over      clear line ends before each page
  -p, --clean-print     do not scroll, clean screen and display text
  -e, --exit-on-eof     exit on end-of-file
  -s, --squeeze         squeeze multiple blank lines
  -u, --plain           accepted placeholder
  -n, --lines=NUM       number of lines per screenful
  -NUM                  same as -n NUM
      --help            display this help and exit
  -V, --version         output version information and exit
";

struct Config {
    help_prompt: bool,
    exit_on_eof: bool,
    squeeze_blank: bool,
    lines_per_page: usize,
    start_line: usize,
    search_pattern: String,
    files: Vec<String>,
}

pub fn stdin_document(args: &[OsString], io: &mut Io, ctx: &Ctx) -> bool {
    let norm = normalize_num_args(args);
    let Ok(parsed) = argopt::parse("more", &norm, OPTS, io, ctx, 1) else {
        return true;
    };
    let mut files = parsed.positionals.iter().filter(|arg| {
        let s = arg.to_string_lossy();
        !s.strip_prefix('+').is_some_and(|v| {
            v.starts_with('/') || (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        })
    }).peekable();
    files.peek().is_none() || files.any(|file| file.is_empty() || file == "-")
}

fn normalize_num_args(args: &[OsString]) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len() * 2);
    let mut after_dd = false;
    for arg in args {
        let s = arg.to_string_lossy();
        if after_dd {
            out.push(arg.clone());
            continue;
        }
        if s == "--" {
            after_dd = true;
            out.push(arg.clone());
            continue;
        }
        if let Some(rest) = s.strip_prefix('-') {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                out.push(OsString::from("-n"));
                out.push(OsString::from(rest));
                continue;
            }
        }
        out.push(arg.clone());
    }
    out
}

fn copy_stream(reader: &mut dyn Read, writer: &mut dyn Write) -> std::io::Result<()> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
    }
    Ok(())
}

fn copy_file_to_stdout(
    ctx: &Ctx,
    io: &mut Io,
    filename: &str,
    cfg: &Config,
    print_banner: bool,
    honor_positioning: bool,
) {
    if filename.is_empty() || filename == "-" {
        let _ = copy_stream(io.stdin, io.stdout);
        return;
    }

    let resolved = fsutil::resolve(ctx, filename);
    match fs::metadata(&resolved) {
        Err(e) => {
            let _ = writeln!(
                io.stderr,
                "more: cannot open {filename}: {}",
                fsutil::reason(&e)
            );
            return;
        }
        Ok(m) if m.is_dir() => {
            let _ = write!(io.stdout, "\n*** {filename}: directory ***\n\n");
            return;
        }
        Ok(_) => {}
    }

    let mut file = match File::open(&resolved) {
        Ok(f) => f,
        Err(e) => {
            let _ = writeln!(
                io.stderr,
                "more: cannot open {filename}: {}",
                fsutil::reason(&e)
            );
            return;
        }
    };

    if print_banner {
        let _ = writeln!(io.stdout, "::::::::::::::");
        let _ = writeln!(io.stdout, "{filename}");
        let _ = writeln!(io.stdout, "::::::::::::::");
    }

    if !honor_positioning || (cfg.start_line == 0 && cfg.search_pattern.is_empty()) {
        let _ = copy_stream(&mut file, io.stdout);
        return;
    }

    let mut content = Vec::new();
    if file.read_to_end(&mut content).is_err() {
        return;
    }
    let mut offsets = vec![0usize];
    for i in 0..content.len().saturating_sub(1) {
        if content[i] == b'\n' {
            offsets.push(i + 1);
        }
    }
    let mut idx = cfg.start_line.min(offsets.len().saturating_sub(1));
    if !cfg.search_pattern.is_empty() {
        let pat = cfg.search_pattern.as_bytes();
        for i in idx..offsets.len() {
            let end = if i + 1 < offsets.len() {
                offsets[i + 1]
            } else {
                content.len()
            };
            if content[offsets[i]..end]
                .windows(pat.len())
                .any(|w| w == pat)
            {
                idx = i;
                break;
            }
        }
    }
    let _ = io.stdout.write_all(&content[offsets[idx]..]);
}

fn read_lines(ctx: &Ctx, io: &mut Io, filename: &str) -> Result<Vec<String>, String> {
    let mut raw = Vec::new();
    if filename.is_empty() || filename == "-" {
        io.stdin
            .read_to_end(&mut raw)
            .map_err(|e| fsutil::reason(&e).to_string())?;
    } else {
        let resolved = fsutil::resolve(ctx, filename);
        let mut f = File::open(&resolved).map_err(|e| format!("cannot open {filename}: {}", fsutil::reason(&e)))?;
        f.read_to_end(&mut raw)
            .map_err(|e| fsutil::reason(&e).to_string())?;
    }
    let text = String::from_utf8_lossy(&raw);
    Ok(text.lines().map(ToString::to_string).collect())
}

fn display_file_interactive(
    ctx: &Ctx,
    io: &mut Io,
    filename: &str,
    cfg: &Config,
) {
    if !filename.is_empty() && filename != "-" {
        let resolved = fsutil::resolve(ctx, filename);
        match fs::metadata(&resolved) {
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "more: cannot open {filename}: {}",
                    fsutil::reason(&e)
                );
                return;
            }
            Ok(m) if m.is_dir() => {
                let _ = write!(io.stdout, "\n*** {filename}: directory ***\n\n");
                return;
            }
            Ok(_) => {}
        }
    }

    let mut lines = match read_lines(ctx, io, filename) {
        Ok(l) => l,
        Err(e) => {
            let _ = writeln!(io.stderr, "more: {e}");
            return;
        }
    };

    if cfg.squeeze_blank {
        let mut squeezed = Vec::with_capacity(lines.len());
        let mut prev_blank = false;
        for l in lines {
            let is_blank = l.is_empty();
            if !is_blank || !prev_blank {
                squeezed.push(l);
            }
            prev_blank = is_blank;
        }
        lines = squeezed;
    }

    let mut current_line = cfg.start_line.min(lines.len());
    if !cfg.search_pattern.is_empty() {
        for (i, l) in lines.iter().enumerate().skip(current_line) {
            if l.contains(&cfg.search_pattern) {
                current_line = i;
                break;
            }
        }
    }

    let page_height = cfg.lines_per_page.max(1);
    while current_line < lines.len() {
        let page_start = current_line;
        let end = (page_start + page_height).min(lines.len());
        for line in &lines[page_start..end] {
            let _ = writeln!(io.stdout, "{line}");
        }
        current_line = end;
        if current_line >= lines.len() {
            if !cfg.exit_on_eof {
                let _ = write!(io.stdout, "--More--(100%) (END)");
                let mut ch = [0u8; 1];
                if io.stdin.read(&mut ch).unwrap_or(0) > 0 && ch[0] == 0x00 {
                    let mut tag = [0u8; 1];
                    if io.stdin.read(&mut tag).unwrap_or(0) > 0 {
                        match tag[0] {
                            b'U' => {
                                current_line = page_start.saturating_sub(1);
                                let _ = write!(io.stdout, "\r\x1b[K");
                                continue;
                            }
                            b'P' => {
                                current_line = page_start.saturating_sub(page_height);
                                let _ = write!(io.stdout, "\r\x1b[K");
                                continue;
                            }
                            b'H' => {
                                current_line = 0;
                                let _ = write!(io.stdout, "\r\x1b[K");
                                continue;
                            }
                            _ => {}
                        }
                    }
                }
                let _ = write!(io.stdout, "\r\x1b[K");
            }
            break;
        }
        let pct = (current_line * 100 / lines.len()).min(100);
        if cfg.help_prompt {
            let _ = write!(io.stdout, "--More--({pct}%) [Press h for instructions]");
        } else {
            let _ = write!(io.stdout, "--More--({pct}%)");
        }
        let mut ch = [0u8; 1];
        if io.stdin.read(&mut ch).unwrap_or(0) == 0 || ch[0] == b'q' || ch[0] == b'Q' {
            let _ = write!(io.stdout, "\r\x1b[K");
            break;
        }
        if ch[0] == 0x00 {
            let mut tag = [0u8; 1];
            if io.stdin.read(&mut tag).unwrap_or(0) == 0 {
                let _ = write!(io.stdout, "\r\x1b[K");
                break;
            }
            match tag[0] {
                b'U' => current_line = page_start.saturating_sub(1),
                b'P' => current_line = page_start.saturating_sub(page_height),
                b'H' => current_line = 0,
                b'E' => current_line = lines.len().saturating_sub(page_height),
                _ => {}
            }
        }
        let _ = write!(io.stdout, "\r\x1b[K");
    }
}

pub fn more_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    more_with_meta(args, io, ctx, &ctx.host.stdio())
}

/// util-linux 2.39.3 env_argscan(): $MORE is split on spaces, tabs and
/// newlines into tokens and run through the SAME argscan the command line
/// gets. The placeholder argv[0] ("MORE environment variable") is not
/// modelled — the port's argopt::parse takes the tokens without it.
fn env_more_tokens(value: &str) -> Vec<OsString> {
    value
        .split([' ', '\t', '\n'])
        .filter(|t| !t.is_empty())
        .map(OsString::from)
        .collect()
}

fn more_with_meta(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> CmdResult {
    // util-linux 2.39.3 main(): env_argscan($MORE) runs BEFORE argscan(argv)
    // through the same parser (#1994 item 7). Three faces follow:
    //   * an option error in $MORE exits before argv is read at all (even
    //     an argv --help after it never happens);
    //   * help/version tokens in $MORE exit immediately, exactly like they
    //     do on the command line;
    //   * plain words in $MORE land in file_names, which the argv scan then
    //     ALWAYS reassigns — so env positionals never become files.
    // getenv semantics: the exact-case MORE name, empty means unset.
    let env_parsed = match ctx.env.get("MORE") {
        Some(v) if !v.is_empty() => {
            let tokens = normalize_num_args(&env_more_tokens(&v.to_string_lossy()));
            let parsed = match argopt::parse("more", &tokens, OPTS, io, ctx, 1) {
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
                    gnuhelp::coreutils_version("more", "WinuxCmd")
                );
                return Ok(0);
            }
            Some(parsed)
        }
        _ => None,
    };

    let norm = normalize_num_args(args);
    let parsed = match argopt::parse("more", &norm, OPTS, io, ctx, 1) {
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
            gnuhelp::coreutils_version("more", "WinuxCmd")
        );
        return Ok(0);
    }

    let mut lines_per_page = 24usize;
    for ev in &parsed.events {
        if ev.key == "lines" {
            let v = ev.value.as_deref().unwrap_or("");
            match v.parse::<i64>() {
                Ok(n) if n >= 1 => lines_per_page = n as usize,
                _ => {
                    let _ = writeln!(io.stderr, "more: invalid line count");
                    return Ok(1);
                }
            }
        }
    }
    // -n is an assignment: the argv scan's value is final; the env value
    // survives only when argv carries no -n of its own. The env scan uses the
    // same validation (and the same rc 1) as the command line.
    if !parsed.events.iter().any(|e| e.key == "lines") {
        if let Some(envp) = &env_parsed {
            for ev in &envp.events {
                if ev.key == "lines" {
                    let v = ev.value.as_deref().unwrap_or("");
                    match v.parse::<i64>() {
                        Ok(n) if n >= 1 => lines_per_page = n as usize,
                        _ => {
                            let _ = writeln!(io.stderr, "more: invalid line count");
                            return Ok(1);
                        }
                    }
                }
            }
        }
    }

    let mut start_line = 0usize;
    let mut search_pattern = String::new();
    let mut files = Vec::new();
    let mut argv_plus = false;
    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if let Some(rest) = arg.strip_prefix('+') {
            if !rest.is_empty() {
                if let Some(pat) = rest.strip_prefix('/') {
                    search_pattern = pat.to_string();
                    argv_plus = true;
                    continue;
                }
                if rest.bytes().all(|b| b.is_ascii_digit()) {
                    match rest.parse::<usize>() {
                        Ok(line) => {
                            start_line = line.saturating_sub(1);
                            argv_plus = true;
                            continue;
                        }
                        Err(_) => {
                            let _ = writeln!(io.stderr, "more: invalid line number");
                            return Ok(1);
                        }
                    }
                }
            }
        }
        files.push(arg);
    }
    // +NUM / +/pattern in $MORE behave like -n: the argv scan's assignment is
    // final, the env token survives only when argv brought no + modifier.
    // Plain env words stay dead (see above).
    if !argv_plus {
        if let Some(envp) = &env_parsed {
            for pos in &envp.positionals {
                let arg = pos.to_string_lossy().into_owned();
                if let Some(rest) = arg.strip_prefix('+') {
                    if !rest.is_empty() {
                        if let Some(pat) = rest.strip_prefix('/') {
                            search_pattern = pat.to_string();
                            continue;
                        }
                        if rest.bytes().all(|b| b.is_ascii_digit()) {
                            match rest.parse::<usize>() {
                                Ok(line) => {
                                    start_line = line.saturating_sub(1);
                                    continue;
                                }
                                Err(_) => {
                                    let _ = writeln!(io.stderr, "more: invalid line number");
                                    return Ok(1);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Boolean flags only ever get SET (upstream's two scans cannot unset each
    // other), so the merged flag is the OR of both scans.
    let env_flag =
        |key: &str| env_parsed.as_ref().is_some_and(|p| p.has(key));
    let cfg = Config {
        help_prompt: parsed.has("silent") || env_flag("silent"),
        exit_on_eof: parsed.has("exit-on-eof") || env_flag("exit-on-eof"),
        squeeze_blank: parsed.has("squeeze") || env_flag("squeeze"),
        lines_per_page,
        start_line,
        search_pattern,
        files,
    };

    if cfg.files.is_empty() && stdio.is_tty(0) {
        let _ = writeln!(io.stderr, "more: missing filename or piped input");
        let _ = writeln!(io.stderr, "Usage: more [OPTION]... [FILE]...");
        return Ok(1);
    }

    if !stdio.is_tty(1) {
        if cfg.files.is_empty() {
            copy_file_to_stdout(ctx, io, "", &cfg, false, false);
            return Ok(0);
        }
        let stdin_redirected = !stdio.is_tty(0);
        if stdin_redirected {
            copy_file_to_stdout(ctx, io, "", &cfg, false, false);
        }
        for f in &cfg.files {
            copy_file_to_stdout(ctx, io, f, &cfg, stdin_redirected, !stdin_redirected);
        }
        return Ok(0);
    }

    if cfg.files.is_empty() {
        display_file_interactive(ctx, io, "", &cfg);
        return Ok(0);
    }
    for f in &cfg.files {
        display_file_interactive(ctx, io, f, &cfg);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::{more_cmd, more_with_meta};
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};
    use winux_core::StdioMeta;

    #[test]
    fn non_tty_stdin_and_file_positioning() {
        let sc = ScratchCtx::new("more_pipe");
        let mut io = MemIo::new("line1\nline2\n");
        let rc = more_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "line1\nline2\n");

        fs::write(sc.path("a.txt"), b"one\ntwo\nthree\n").unwrap();
        let stdio = StdioMeta::with_tty([true, false, false]);
        let mut io2 = MemIo::new("");
        let rc2 = more_with_meta(
            &[OsString::from("+2"), OsString::from("a.txt")],
            &mut io2.split(),
            &sc.ctx(),
            &stdio,
        )
        .unwrap();
        assert_eq!(rc2, 0);
        assert_eq!(io2.out(), "two\nthree\n");
    }

    #[test]
    fn directory_banner_and_missing_file_exit_zero() {
        let sc = ScratchCtx::new("more_dir_missing");
        fs::create_dir(sc.path("sub")).unwrap();
        let stdio = StdioMeta::with_tty([true, false, false]);
        let mut io = MemIo::new("");
        let rc = more_with_meta(
            &[OsString::from("sub"), OsString::from("nope.txt")],
            &mut io.split(),
            &sc.ctx(),
            &stdio,
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().contains("*** sub: directory ***"));
        assert!(io.err().contains("cannot open nope.txt"));
    }

    #[test]
    fn invalid_line_count_fails() {
        let sc = ScratchCtx::new("more_bad_n");
        let mut io = MemIo::new("");
        let rc = more_cmd(
            &[OsString::from("-n"), OsString::from("0"), OsString::from("a.txt")],
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 1);
        assert!(io.err().contains("invalid line count"));
    }

    #[test]
    fn interactive_navigation_keys_move_backward_and_to_bounds() {
        let sc = ScratchCtx::new("more_nav_keys");
        fs::write(sc.path("m.txt"), b"L1\nL2\nL3\nL4\nL5\nL6\n").unwrap();
        let stdio = StdioMeta::with_tty([true, true, false]);
        // 2 lines/page: shows L1-L2, Space -> L3-L4, PageUp (\x00P) -> L1-L2,
        // End (\x00E) -> L5-L6 (END), Home (\x00H) -> L1-L2, Quit (q).
        let mut io = MemIo::new(" \x00P\x00E\x00Hq");
        let rc = more_with_meta(
            &[OsString::from("-n"), OsString::from("2"), OsString::from("m.txt")],
            &mut io.split(),
            &sc.ctx(),
            &stdio,
        )
        .unwrap();
        assert_eq!(rc, 0);
        let out = io.out();
        assert!(out.contains("--More--(100%) (END)"), "{out:?}");
        let end_idx = out.find("--More--(100%) (END)").unwrap();
        assert!(
            out[end_idx..].contains("L1\nL2\n"),
            "Home from END should redraw first page: {:?}",
            &out[end_idx..]
        );
    }

    // ===== #1994 item 7: $MORE =====
    //
    // util-linux 2.39.3 parses $MORE (env_argscan) before argv through the
    // same argscan. The faces below are the ones the non-tty gate harness
    // cannot see; the gate rows mr29-mr32 pin the redirected ones.

    #[test]
    fn more_env_variable_is_scanned_before_argv() {
        // A bad option in $MORE is a usage error rc 1 with an empty stdout —
        // even though the file operand itself is perfectly valid. Before the
        // fix the port ignored $MORE and printed the file with rc 0.
        let mut sc = ScratchCtx::new("more_env_scan");
        sc.env.set("MORE", "-Z");
        fs::write(sc.path("a.txt"), b"one\n").unwrap();
        let mut io = MemIo::new("");
        let rc = more_cmd(&[OsString::from("a.txt")], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "", "$MORE -Z must print nothing on stdout");
        assert!(
            io.err().contains("more: invalid option -- 'Z'"),
            "err={}",
            io.err()
        );
    }

    #[test]
    fn more_env_error_exits_before_argv_help() {
        // env_argscan runs FIRST: an argv --help after a bad $MORE option
        // never happens (upstream exits inside the env scan).
        let mut sc = ScratchCtx::new("more_env_first");
        sc.env.set("MORE", "-Z");
        let mut io = MemIo::new("");
        let rc = more_cmd(&[OsString::from("--help")], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "", "argv --help must be unreachable: {}", io.out());
    }

    #[test]
    fn more_env_version_exits_zero() {
        // -V inside $MORE prints the version and exits 0, like the command
        // line's -V (gate rows mr26/mr27 are the win-mode byte pins).
        let mut sc = ScratchCtx::new("more_env_version");
        sc.env.set("MORE", "-V");
        let mut io = MemIo::new("");
        let rc = more_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().contains("more"), "out={}", io.out());
    }

    #[test]
    fn more_env_positionals_are_not_files() {
        // Plain words in $MORE land in file_names, which the argv argscan
        // ALWAYS reassigns — so `MORE=a.txt more` with piped stdin still reads
        // stdin, not a.txt. (gate row mr32 pins the same face.)
        let mut sc = ScratchCtx::new("more_env_files");
        sc.env.set("MORE", "a.txt");
        fs::write(sc.path("a.txt"), b"FILE\n").unwrap();
        let mut io = MemIo::new("x\ny\n");
        let rc = more_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "x\ny\n", "env positionals must not become files");
    }

    #[test]
    fn more_env_flags_are_defaults_argv_cannot_unset() {
        // -e in $MORE turns exit_on_eof on: the EOF page ends without the
        // "(END)" wait prompt. Flags only ever get SET, so argv has no way to
        // turn it back off — the OR-of-scans merge.
        let mut sc = ScratchCtx::new("more_env_flag");
        sc.env.set("MORE", "-e");
        fs::write(sc.path("f.txt"), b"L1\nL2\n").unwrap();
        let stdio = StdioMeta::with_tty([true, true, false]);
        let mut io = MemIo::new("");
        let rc = more_with_meta(
            &[OsString::from("f.txt")],
            &mut io.split(),
            &sc.ctx(),
            &stdio,
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().contains("L1\nL2\n"), "out={:?}", io.out());
        assert!(
            !io.out().contains("(END)"),
            "-e from $MORE must skip the END wait: {:?}",
            io.out()
        );
    }

    #[test]
    fn more_env_lines_value_loses_to_the_argv_scan() {
        // -n is an assignment: argv's -n 2 is final over $MORE's -n 1
        // (3 lines: the first prompt is 66%, not the env's 33%).
        let mut sc = ScratchCtx::new("more_env_n");
        sc.env.set("MORE", "-n 1");
        fs::write(sc.path("f.txt"), b"L1\nL2\nL3\n").unwrap();
        let stdio = StdioMeta::with_tty([true, true, false]);
        let mut io = MemIo::new(" ");
        let rc = more_with_meta(
            &[OsString::from("-n"), OsString::from("2"), OsString::from("f.txt")],
            &mut io.split(),
            &sc.ctx(),
            &stdio,
        )
        .unwrap();
        assert_eq!(rc, 0);
        let out = io.out();
        assert!(out.contains("--More--(66%)"), "argv -n 2 wins: {out:?}");
        assert!(!out.contains("--More--(33%)"), "env -n 1 lost: {out:?}");

        // Control: without an argv -n the env value stands.
        let mut io = MemIo::new(" ");
        let rc = more_with_meta(&[OsString::from("f.txt")], &mut io.split(), &sc.ctx(), &stdio)
            .unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().contains("--More--(33%)"), "env -n 1 stands: {:?}", io.out());
    }
}
