//! `less` — opposite of more (`#1488`).
//!
//! Ported from `src/commands/less.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs::File;
use std::io::Read;

use winux_core::{tr, CmdResult, Ctx, Io, StdioMeta};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('e'), long: "quit-at-eof", takes_value: false },
    OptSpec { short: Some('E'), long: "QUIT-AT-EOF", takes_value: false },
    OptSpec { short: Some('F'), long: "quit-if-one-screen", takes_value: false },
    OptSpec { short: Some('i'), long: "ignore-case", takes_value: false },
    OptSpec { short: Some('I'), long: "IGNORE-CASE", takes_value: false },
    OptSpec { short: Some('K'), long: "quit-on-intr", takes_value: false },
    OptSpec { short: Some('n'), long: "line-numbers", takes_value: false },
    OptSpec { short: Some('N'), long: "LINE-NUMBERS", takes_value: false },
    OptSpec { short: Some('S'), long: "chop-long-lines", takes_value: false },
    OptSpec { short: Some('q'), long: "quiet", takes_value: false },
    OptSpec { short: Some('Q'), long: "QUIET", takes_value: false },
    OptSpec { short: Some('r'), long: "raw-control-chars", takes_value: false },
    OptSpec { short: Some('R'), long: "RAW-CONTROL-CHARS", takes_value: false },
    OptSpec { short: None, long: "no-init", takes_value: false },
    OptSpec { short: Some('z'), long: "window", takes_value: true },
    OptSpec { short: None, long: "file-size", takes_value: false },
    OptSpec { short: None, long: "follow-name", takes_value: false },
    OptSpec { short: None, long: "incsearch", takes_value: false },
    OptSpec { short: None, long: "line-num-width", takes_value: true },
    OptSpec { short: None, long: "mouse", takes_value: false },
    OptSpec { short: None, long: "no-histdups", takes_value: false },
    OptSpec { short: None, long: "no-keypad", takes_value: false },
    OptSpec { short: None, long: "rscroll", takes_value: true },
    OptSpec { short: Some('V'), long: "version", takes_value: false },
];

const HELP: &str = "\
Usage: less [OPTION]... [FILE]...
A pager for viewing files, similar to more but with more features.

  -e, --quit-at-eof          quit after second EOF
  -E, --QUIT-AT-EOF          quit after first EOF
  -F, --quit-if-one-screen   quit if entire file fits on first screen
  -i, --ignore-case          ignore case in searches without uppercase
  -I, --IGNORE-CASE          ignore case in all searches
  -K, --quit-on-intr         exit less in response to Ctrl+C
  -n, -N, --LINE-NUMBERS     display line number at start of each line
  -S, --chop-long-lines      chop long lines (do not wrap)
  -q, -Q, --quiet            quiet terminal bell
  -r, -R, --raw-control-chars pass through control/ANSI sequences
  -z, --window=N             set scrolling window size
      --file-size            display file size in prompt
      --line-num-width=N     set width of line number field
      --rscroll=CHAR         character marking a chopped line
      --help                 display this help and exit
  -V, --version              output version information and exit
";

struct Config {
    quit_at_eof: bool,
    quit_first_eof: bool,
    quit_one_screen: bool,
    ignore_case: bool,
    ignore_case_all: bool,
    show_line_numbers: bool,
    chop_long_lines: bool,
    window_size: usize,
    file_size: bool,
    line_num_width: usize,
    rscroll: String,
    default_stdin: bool,
    files: Vec<String>,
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
                out.push(OsString::from("-z"));
                out.push(OsString::from(rest));
                continue;
            }
        }
        out.push(arg.clone());
    }
    out
}

fn read_file_content(ctx: &Ctx, io: &mut Io, filename: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    if filename.is_empty() || filename == "-" {
        // The two read failures are the shared `common.error.*` payloads the
        // C++ product path already renders through
        // `core::pipeline::report_error` (translate_error maps these exact
        // literals), so one zh-CN entry serves both surfaces.
        io.stdin.read_to_end(&mut buf).map_err(|_| {
            tr!(
                ctx,
                "common.error.read_stdin",
                "error reading from standard input"
            )
        })?;
        return Ok(buf);
    }
    let resolved = fsutil::resolve(ctx, filename);
    let mut f = File::open(&resolved).map_err(|_| {
        tr!(
            ctx,
            "command.less.error.cannot_open",
            "cannot open '{file}' for reading",
            file = filename
        )
    })?;
    f.read_to_end(&mut buf)
        .map_err(|_| tr!(ctx, "common.error.read_file", "error reading from file"))?;
    Ok(buf)
}

fn format_pager_line(
    cfg: &Config,
    line_index: usize,
    line: &str,
    width: usize,
) -> String {
    let mut rendered = String::new();
    if cfg.show_line_numbers {
        let num_str = format!("{}", line_index + 1);
        if num_str.len() < cfg.line_num_width {
            for _ in 0..(cfg.line_num_width - num_str.len()) {
                rendered.push(' ');
            }
        }
        rendered.push_str(&num_str);
        rendered.push('\t');
    }
    rendered.push_str(line);

    if cfg.chop_long_lines && width > 0 && rendered.len() > width {
        rendered.truncate(width);
        if let Some(marker) = cfg.rscroll.chars().next() {
            rendered.pop();
            rendered.push(marker);
        }
    }
    rendered
}

fn run_interactive_doc(
    ctx: &Ctx,
    cfg: &Config,
    name: &str,
    content: &[u8],
    file_index: usize,
    file_count: usize,
    io: &mut Io,
) {
    let text = String::from_utf8_lossy(content);
    let lines: Vec<&str> = text.lines().collect();
    let page_size = cfg.window_size.max(1);
    let width = 80usize;

    if cfg.quit_one_screen && lines.len() <= page_size {
        for (i, l) in lines.iter().enumerate() {
            let _ = writeln!(io.stdout, "{}", format_pager_line(cfg, i, l, width));
        }
        return;
    }

    let max_top = lines.len().saturating_sub(page_size);
    let mut top_line = 0usize;
    let mut eof_count = 0usize;
    let mut last_search: Option<String> = None;

    loop {
        top_line = top_line.min(max_top);
        let at_eof = top_line + page_size >= lines.len();
        for i in 0..page_size {
            let idx = top_line + i;
            if idx >= lines.len() {
                let _ = writeln!(io.stdout);
            } else {
                let _ = writeln!(
                    io.stdout,
                    "{}",
                    format_pager_line(cfg, idx, lines[idx], width)
                );
            }
        }

        let top_disp = if lines.is_empty() { 0 } else { top_line + 1 };
        let bot_disp = if lines.is_empty() {
            0
        } else {
            (top_line + page_size).min(lines.len())
        };
        let mut prompt = String::from(":");
        if at_eof {
            prompt.push_str(&tr!(ctx, "command.less.pager.eof", "(END) "));
        }
        prompt.push_str(name);
        if file_count > 1 {
            prompt.push_str(&format!(" [{}/{}]", file_index + 1, file_count));
        }
        prompt.push_str("  ");
        prompt.push_str(&tr!(ctx, "command.less.pager.lines", "lines "));
        prompt.push_str(&format!("{top_disp}-{bot_disp}/{}", lines.len()));
        if cfg.file_size {
            prompt.push_str(&tr!(ctx, "command.less.pager.bytes", "  bytes "));
            prompt.push_str(&format!("{}/{}", content.len(), content.len()));
        }
        prompt.push_str(&tr!(
            ctx,
            "command.less.pager.hint",
            "  SPACE:next  b:back  /:search  :n/:p  g/G  q"
        ));
        let _ = write!(io.stdout, "{prompt}");

        if at_eof && cfg.quit_first_eof {
            break;
        }

        let mut ch = [0u8; 1];
        if io.stdin.read(&mut ch).unwrap_or(0) == 0 {
            break;
        }
        match ch[0] {
            b'q' | b'Q' => break,
            b' ' | b'f' => {
                if at_eof {
                    eof_count += 1;
                    if cfg.quit_at_eof && eof_count >= 2 {
                        break;
                    }
                } else {
                    top_line = (top_line + page_size).min(max_top);
                    eof_count = 0;
                }
            }
            b'b' | b'B' => {
                top_line = top_line.saturating_sub(page_size);
                eof_count = 0;
            }
            b'j' | b'\n' | b'\r' => {
                if top_line >= max_top {
                    eof_count += 1;
                    if cfg.quit_at_eof && eof_count >= 2 {
                        break;
                    }
                } else {
                    top_line += 1;
                    eof_count = 0;
                }
            }
            b'k' | b'y' => {
                top_line = top_line.saturating_sub(1);
                eof_count = 0;
            }
            b'd' => {
                top_line = (top_line + (page_size / 2).max(1)).min(max_top);
                eof_count = 0;
            }
            b'u' => {
                top_line = top_line.saturating_sub((page_size / 2).max(1));
                eof_count = 0;
            }
            b'g' | b'<' => {
                top_line = 0;
                eof_count = 0;
            }
            b'G' | b'>' => {
                top_line = max_top;
                eof_count = 0;
            }
            b'/' => {
                let mut pat = String::new();
                let mut b = [0u8; 1];
                while io.stdin.read(&mut b).unwrap_or(0) == 1 && b[0] != b'\n' && b[0] != b'\r' {
                    pat.push(b[0] as char);
                }
                if !pat.is_empty() {
                    let has_upper = pat.bytes().any(|c| c.is_ascii_uppercase());
                    let icase = cfg.ignore_case_all || (cfg.ignore_case && !has_upper);
                    let needle = if icase { pat.to_ascii_lowercase() } else { pat.clone() };
                    for (idx, l) in lines.iter().enumerate().skip(top_line + 1) {
                        let hay = if icase { l.to_ascii_lowercase() } else { (*l).to_string() };
                        if hay.contains(&needle) {
                            top_line = idx.min(max_top);
                            break;
                        }
                    }
                    last_search = Some(pat);
                }
                eof_count = 0;
            }
            b'n' => {
                if let Some(ref pat) = last_search {
                    let has_upper = pat.bytes().any(|c| c.is_ascii_uppercase());
                    let icase = cfg.ignore_case_all || (cfg.ignore_case && !has_upper);
                    let needle = if icase { pat.to_ascii_lowercase() } else { pat.clone() };
                    for (idx, l) in lines.iter().enumerate().skip(top_line + 1) {
                        let hay = if icase { l.to_ascii_lowercase() } else { (*l).to_string() };
                        if hay.contains(&needle) {
                            top_line = idx.min(max_top);
                            break;
                        }
                    }
                }
                eof_count = 0;
            }
            _ => {}
        }
    }
}

pub fn less_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    less_with_meta(args, io, ctx, &StdioMeta::pipe())
}

pub fn less_with_meta(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    stdio: &StdioMeta,
) -> CmdResult {
    let norm = normalize_num_args(args);
    let parsed = match argopt::parse("less", &norm, OPTS, io, ctx, 1) {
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
            gnuhelp::coreutils_version("less", "WinuxCmd")
        );
        return Ok(0);
    }

    let line_num_width: usize = match parsed.value_of("line-num-width") {
        Some(v) => match v.parse::<i64>() {
            Ok(n) if n >= 0 => n as usize,
            _ => {
                let _ = write!(
                    io.stderr,
                    "{}",
                    tr!(ctx, "command.less.error.prefix", "less: ")
                );
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.less.error.invalid_line_num_width",
                        "invalid line number width"
                    )
                );
                return Ok(1);
            }
        },
        None => 6,
    };

    let window_size: usize = parsed
        .value_of("window")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(23);

    let mut files = Vec::new();
    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if glob::contains_wildcard(&arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(arg);
    }
    let default_stdin = files.is_empty();
    if default_stdin {
        files.push("-".to_string());
    }

    let cfg = Config {
        quit_at_eof: parsed.has("quit-at-eof"),
        quit_first_eof: parsed.has("QUIT-AT-EOF"),
        quit_one_screen: parsed.has("quit-if-one-screen"),
        ignore_case: parsed.has("ignore-case"),
        ignore_case_all: parsed.has("IGNORE-CASE"),
        show_line_numbers: parsed.has("line-numbers") || parsed.has("LINE-NUMBERS"),
        chop_long_lines: parsed.has("chop-long-lines"),
        window_size,
        file_size: parsed.has("file-size"),
        line_num_width,
        rscroll: parsed.value_of("rscroll").unwrap_or(">").to_string(),
        default_stdin,
        files,
    };

    if cfg.default_stdin && stdio.is_tty(0) {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.less.error.missing_input",
                "less: missing filename or piped input"
            )
        );
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.less.error.usage_line",
                "Usage: less [OPTION]... [FILE]..."
            )
        );
        return Ok(1);
    }

    if !stdio.is_tty(1) {
        for f in &cfg.files {
            match read_file_content(ctx, io, f) {
                Ok(bytes) => {
                    let _ = io.stdout.write_all(&bytes);
                }
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "{}{}",
                        tr!(ctx, "command.less.error.prefix", "less: "),
                        e
                    );
                    return Ok(1);
                }
            }
        }
        return Ok(0);
    }

    let mut docs = Vec::with_capacity(cfg.files.len());
    for f in &cfg.files {
        match read_file_content(ctx, io, f) {
            Ok(bytes) => docs.push((if f == "-" { "stdin" } else { f.as_str() }, bytes)),
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "{}{}",
                    tr!(ctx, "command.less.error.prefix", "less: "),
                    e
                );
                return Ok(1);
            }
        }
    }

    let total = docs.len();
    for (idx, (name, bytes)) in docs.into_iter().enumerate() {
        run_interactive_doc(ctx, &cfg, name, &bytes, idx, total, io);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::{less_cmd, less_with_meta};
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};
    use winux_core::StdioMeta;

    #[test]
    fn non_tty_stdin_and_file_passthrough() {
        let sc = ScratchCtx::new("less_pipe");
        let mut io = MemIo::new("alpha\nbeta\n");
        let rc = less_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");

        fs::write(sc.path("f.txt"), b"hello\n").unwrap();
        let mut io2 = MemIo::new("");
        let rc2 = less_cmd(&[OsString::from("f.txt")], &mut io2.split(), &sc.ctx()).unwrap();
        assert_eq!(rc2, 0);
        assert_eq!(io2.out(), "hello\n");
    }

    #[test]
    fn tty_one_screen_with_line_numbers_and_chop() {
        let sc = ScratchCtx::new("less_tty");
        fs::write(sc.path("a.txt"), b"first\nsecond\n").unwrap();
        let stdio = StdioMeta::with_tty([true, true, false]);
        let mut io = MemIo::new("");
        let rc = less_with_meta(
            &[
                OsString::from("-F"),
                OsString::from("-N"),
                OsString::from("--line-num-width=3"),
                OsString::from("a.txt"),
            ],
            &mut io.split(),
            &sc.ctx(),
            &stdio,
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "  1\tfirst\n  2\tsecond\n");
    }

    #[test]
    fn missing_file_and_bad_width_fail() {
        let sc = ScratchCtx::new("less_err");
        let mut io = MemIo::new("");
        let rc = less_cmd(&[OsString::from("missing.txt")], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert!(io.err().contains("cannot open 'missing.txt'"));

        let mut io2 = MemIo::new("");
        let rc2 = less_cmd(
            &[OsString::from("--line-num-width=-1"), OsString::from("a.txt")],
            &mut io2.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc2, 1);
        assert!(io2.err().contains("invalid line number width"));
    }
}
