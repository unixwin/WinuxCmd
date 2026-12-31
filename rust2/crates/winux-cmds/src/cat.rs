//! `cat` — GNU coreutils cat.c (9.4) semantics, ported for WinuxCmd 2.0 (#1488).
//!
//! Concatenates FILE(s) (or stdin) to stdout with `-A/-b/-e/-E/-n/-s/-t/-T/-u/-v`,
//! fast passthrough, dynamic 6+ digit line numbering, cross-chunk `pending_cr`
//! under `-E`, and explicit `Io`/`Ctx`.

use std::ffi::OsString;
use std::io::{Read, Write};

use crate::argopt;
use winux_core::{usage_error, CmdError, CmdResult, Ctx, Io};

#[derive(Clone, Copy, Default)]
struct CatFlags {
    show_nonprinting: bool,
    show_tabs: bool,
    number_all: bool,
    number_nonblank: bool,
    show_ends: bool,
    squeeze_blank: bool,
}

impl CatFlags {
    fn fast_passthrough(self) -> bool {
        !self.show_nonprinting
            && !self.show_tabs
            && !self.number_all
            && !self.number_nonblank
            && !self.show_ends
            && !self.squeeze_blank
    }

    fn byte_is_verbatim(self, c: u8) -> bool {
        if c == b'\n' {
            return false;
        }
        if c == b'\r' && self.show_ends && !self.show_nonprinting {
            return false;
        }
        if self.show_nonprinting {
            return (0x20..=0x7E).contains(&c);
        }
        if c == b'\t' {
            return !self.show_tabs;
        }
        true
    }
}

struct CatState {
    line_num: u64,
    at_line_start: bool,
    previous_line_empty: bool,
    pending_cr: bool,
}

impl Default for CatState {
    fn default() -> Self {
        Self {
            line_num: 1,
            at_line_start: true,
            previous_line_empty: false,
            pending_cr: false,
        }
    }
}

fn push_line_number(line_num: &mut u64, out: &mut Vec<u8>) {
    let n = *line_num;
    *line_num += 1;
    let s = format!("{n:>6}\t");
    out.extend_from_slice(s.as_bytes());
}

fn push_visible_byte(c: u8, flags: CatFlags, out: &mut Vec<u8>) {
    if flags.show_nonprinting {
        if c >= 0x20 {
            if c < 0x7F {
                out.push(c);
            } else if c == 0x7F {
                out.extend_from_slice(b"^?");
            } else {
                out.extend_from_slice(b"M-");
                let low = c - 0x80;
                if low >= 0x20 {
                    if low < 0x7F {
                        out.push(low);
                    } else {
                        out.extend_from_slice(b"^?");
                    }
                } else {
                    out.push(b'^');
                    out.push(low + 0x40);
                }
            }
        } else if c == b'\t' && !flags.show_tabs {
            out.push(b'\t');
        } else {
            out.push(b'^');
            out.push(c + 0x40);
        }
    } else if c == b'\t' && flags.show_tabs {
        out.extend_from_slice(b"^I");
    } else {
        out.push(c);
    }
}

fn feed_byte(c: u8, flags: CatFlags, state: &mut CatState, out: &mut Vec<u8>) {
    if state.at_line_start && c == b'\n' {
        if flags.squeeze_blank && state.previous_line_empty {
            return;
        }
        if flags.number_all {
            push_line_number(&mut state.line_num, out);
        }
        if flags.show_ends {
            out.push(b'$');
        }
        out.push(b'\n');
        state.previous_line_empty = true;
        return;
    }

    if state.at_line_start {
        state.previous_line_empty = false;
        if flags.number_all || flags.number_nonblank {
            push_line_number(&mut state.line_num, out);
        }
        state.at_line_start = false;
    }

    if state.pending_cr {
        state.pending_cr = false;
        if c == b'\n' {
            out.extend_from_slice(b"^M");
        } else {
            out.push(b'\r');
        }
    }

    if c == b'\n' {
        if flags.show_ends {
            out.push(b'$');
        }
        out.push(b'\n');
        state.at_line_start = true;
    } else if c == b'\r' && flags.show_ends && !flags.show_nonprinting {
        state.pending_cr = true;
    } else {
        push_visible_byte(c, flags, out);
    }
}

// Win32 can report a missing path when an intermediate component is
// a regular file. Only refine failed opens, stopping at the nearest
// existing ancestor or an error other than a missing component.
fn has_file_ancestor(ctx: &Ctx, file: &str) -> bool {
    let path = crate::fsutil::resolve(ctx, file);
    // Win32 may fold away a missing component before "..". Check that
    // each such prefix is a directory before trusting normalized metadata.
    let mut components = path.components();
    while let Some(part) = components.next_back() {
        if part == std::path::Component::ParentDir && !components.as_path().is_dir() {
            return false;
        }
    }
    for parent in path.ancestors().skip(1) {
        match std::fs::metadata(parent) {
            Ok(meta) => return meta.is_file(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        }
    }
    false
}

fn process_reader(
    reader: &mut dyn Read,
    out: &mut dyn Write,
    flags: CatFlags,
    state: &mut CatState,
) -> Result<(), (bool, std::io::Error)> {
    let mut buf = [0u8; 64 * 1024];
    if flags.fast_passthrough() {
        loop {
            let n = reader.read(&mut buf).map_err(|e| (false, e))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| (true, e))?;
        }
        return Ok(());
    }

    let mut out_buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    loop {
        let n = reader.read(&mut buf).map_err(|e| (false, e))?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        let mut i = 0usize;
        while i < chunk.len() {
            let c = chunk[i];
            if !state.at_line_start && !state.pending_cr && flags.byte_is_verbatim(c) {
                let mut j = i + 1;
                while j < chunk.len() && flags.byte_is_verbatim(chunk[j]) {
                    j += 1;
                }
                out_buf.extend_from_slice(&chunk[i..j]);
                i = j;
            } else {
                feed_byte(c, flags, state, &mut out_buf);
                i += 1;
            }
            if out_buf.len() >= 64 * 1024 {
                out.write_all(&out_buf).map_err(|e| (true, e))?;
                out_buf.clear();
            }
        }
        if !out_buf.is_empty() {
            out.write_all(&out_buf).map_err(|e| (true, e))?;
            out_buf.clear();
        }
    }
    Ok(())
}

// GNU quotef also protects the diagnostic delimiter. An apostrophe
// permits double quotes only if the rest of the name is shell-safe.
fn diagnostic_operand(file: &str) -> String {
    if file.contains('\'') && file.contains(['?', '#', '~', '{', '}']) {
        return winux_core::quoteaf(&file.replace('\'', "'\\''"));
    }
    crate::ls::shell_escape_quote_display_name(file, file.contains([':', '?']))
}

pub fn cat_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut opt_number = false;
    let mut opt_nonblank = false;
    let mut show_ends = false;
    let mut show_tabs = false;
    let mut show_nonprinting = false;
    let mut squeeze_blank = false;
    let mut raw_operands: Vec<String> = Vec::new();

    let mut idx = 0usize;
    while idx < args.len() {
        let arg = args[idx].to_string_lossy().into_owned();
        if arg == "--" {
            idx += 1;
            for a in &args[idx..] {
                raw_operands.push(a.to_string_lossy().into_owned());
            }
            break;
        }
        if arg == "-" || !arg.starts_with('-') {
            raw_operands.push(arg);
            idx += 1;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            match long {
                "show-all" => {
                    show_nonprinting = true;
                    show_ends = true;
                    show_tabs = true;
                }
                "number-nonblank" => opt_nonblank = true,
                "show-ends" => show_ends = true,
                "number" => opt_number = true,
                "squeeze-blank" => squeeze_blank = true,
                "show-tabs" => show_tabs = true,
                "show-nonprinting" => show_nonprinting = true,
                "help" | "version" => return Ok(0),
                _ => {
                    let _ = usage_error(ctx, io, "cat", &argopt::unrecognized_option(ctx, &arg));
                    return Ok(1);
                }
            }
            idx += 1;
            continue;
        }
        for c in arg[1..].chars() {
            match c {
                'A' => {
                    show_nonprinting = true;
                    show_ends = true;
                    show_tabs = true;
                }
                'b' => opt_nonblank = true,
                'e' => {
                    show_nonprinting = true;
                    show_ends = true;
                }
                'E' => show_ends = true,
                'n' => opt_number = true,
                's' => squeeze_blank = true,
                't' => {
                    show_nonprinting = true;
                    show_tabs = true;
                }
                'T' => show_tabs = true,
                'u' => {}
                'v' => show_nonprinting = true,
                _ => {
                    let _ = usage_error(ctx, io, "cat", &argopt::invalid_option(ctx, &c.to_string()));
                    return Ok(1);
                }
            }
        }
        idx += 1;
    }

    let flags = CatFlags {
        show_nonprinting,
        show_tabs,
        number_all: opt_number && !opt_nonblank,
        number_nonblank: opt_nonblank,
        show_ends,
        squeeze_blank,
    };

    let skip_glob = ctx.env.get("WINUX_SHELL_GLOB").is_some_and(|v| v == "done");
    let mut files: Vec<String> = Vec::new();
    for op in raw_operands {
        if !skip_glob && crate::glob::contains_wildcard(&op) {
            if let Some(expanded) = crate::glob::glob_expand_in(ctx, &op) {
                files.extend(expanded);
                continue;
            }
        }
        files.push(op);
    }
    if files.is_empty() {
        files.push("-".to_string());
    }

    let mut state = CatState::default();
    let mut exit_code = 0u32;

    for file in &files {
        if file == "-" || file == "/dev/stdin" || file == "/dev/fd/0" || file == "/proc/self/fd/0" {
            if let Err((is_write, e)) =
                process_reader(&mut io.stdin, &mut *io.stdout, flags, &mut state)
            {
                if is_write {
                    return Err(CmdError::Io(e));
                }
                let _ = writeln!(io.stderr, "cat: {file}: {}", crate::fsutil::reason(&e));
                exit_code = 1;
            }
            continue;
        }
        match crate::fsutil::open_read_operand(ctx, file) {
            Ok(mut f) => {
                if let Err((is_write, e)) =
                    process_reader(&mut f, &mut *io.stdout, flags, &mut state)
                {
                    if is_write {
                        return Err(CmdError::Io(e));
                    }
                    let reason = crate::fsutil::reason(&e);
                    let _ = writeln!(io.stderr, "cat: {}: {reason}", diagnostic_operand(file));
                    exit_code = 1;
                }
            }
            Err(e) => {
                let reason = if crate::fsutil::failed_open_is_directory(ctx, file) {
                    "Is a directory".to_string()
                } else if cfg!(windows)
                    && e.kind() == std::io::ErrorKind::NotFound
                    && has_file_ancestor(ctx, file)
                {
                    "Not a directory".to_string()
                } else {
                    crate::fsutil::gnu_open_reason(ctx, file, &e, false)
                };
                let _ = writeln!(io.stderr, "cat: {}: {reason}", diagnostic_operand(file));
                exit_code = 1;
            }
        }
    }

    if state.pending_cr {
        io.stdout.write_all(b"\r")?;
    }

    io.stdout.flush()?;
    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_mem(args: &[&str], stdin_str: &str) -> (u32, String, String) {
        let sc = ScratchCtx::new("cat");
        let mut io = MemIo::new(stdin_str);
        let ctx = sc.ctx();
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = cat_cmd(&os_args, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn distinguishes_a_file_in_the_path_from_a_missing_parent() {
        let sc = ScratchCtx::new("cat-file-parent");
        std::fs::create_dir(sc.path("folder")).unwrap();
        std::fs::write(sc.path("folder/plain"), b"ok\n").unwrap();
        for (name, reason) in [
            ("folder/plain/child", "Not a directory"),
            ("folder/plain/sub/child", "Not a directory"),
            ("folder/missing/child", "No such file or directory"),
            ("missing/../folder/plain/child", "No such file or directory"),
            (
                "folder/missing/../../folder/plain/child",
                "No such file or directory",
            ),
            ("folder/../folder/plain/child", "Not a directory"),
            ("folder/missing", "No such file or directory"),
            ("folder/", "Is a directory"),
            ("folder/plain/", "Not a directory"),
        ] {
            let mut io = MemIo::new("");
            let args = [OsString::from(name), OsString::from("folder/plain")];
            let rc = cat_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 1, "{name}");
            assert_eq!(io.err(), format!("cat: {name}: {reason}\n"));
            assert_eq!(io.out(), "ok\n");
        }
    }

    #[test]
    fn passthrough_and_numbering() {
        let (rc, out, err) = run_mem(&[], "hello\nworld");
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert_eq!(out, "hello\nworld");

        let (rc, out, _) = run_mem(&["-n"], "a\n\nb");
        assert_eq!(rc, 0);
        assert_eq!(out, "     1\ta\n     2\t\n     3\tb");

        let (rc, out, _) = run_mem(&["-n", "-b"], "a\n\nb\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "     1\ta\n\n     2\tb\n");
    }

    #[test]
    fn show_ends_crlf_and_squeeze_and_vis() {
        let (rc, out, _) = run_mem(&["-E"], "a\r\nb\rc\r");
        assert_eq!(rc, 0);
        assert_eq!(out, "a^M$\nb\rc\r");

        let (rc, out, _) = run_mem(&["-s"], "a\n\n\nb\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "a\n\nb\n");

        let (rc, out, _) = run_mem(&["-A"], "\x01\t\x7f\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "^A^I^?$\n");
    }

    #[test]
    fn posix_absolute_glob_operand_expands() {
        // #1973: rubash hands operands in the drive dialect ("/c/...");
        // the glob entry point folds them before the root split, so cat
        // reads the match instead of the literal pattern.
        let sc = ScratchCtx::new("cat-posix-glob");
        std::fs::write(sc.path("only.txt"), "alpha\n").unwrap();
        let pattern = format!("{}/on*.txt", sc.posix());
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let args: Vec<OsString> = [pattern.as_str()].iter().map(OsString::from).collect();
        let rc = cat_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(
            (rc, io.out().as_str(), io.err().as_str()),
            (0, "alpha\n", "")
        );
    }

    // Contract from unixwin/rubash #2027 (637e671d, MIT, unixwin team).
    // The shell owns redirection. The applet receives only the bound streams.
    #[test]
    fn dispatch_quotes_failed_operand_and_continues_on_redirected_streams() {
        use std::fs::{self, File, OpenOptions};
        let sc = ScratchCtx::new("cat-dispatch");
        fs::write(sc.path("in"), b"\0\xff\n").unwrap();
        fs::write(sc.path("last"), b"tail\x80").unwrap();
        fs::write(sc.path("out"), b"prefix:").unwrap();
        let mut input = File::open(sc.path("in")).unwrap();
        let mut output = OpenOptions::new()
            .append(true)
            .open(sc.path("out"))
            .unwrap();
        let mut errors = File::create(sc.path("err")).unwrap();
        let mut io = Io::new(&mut input, &mut output, &mut errors);
        let args = ["missing file", "-", "last"].map(OsString::from);
        let result = crate::run("cat", &args, &mut io, &sc.ctx());
        assert!(matches!(result, Some(winux_core::Outcome::Status(1))));
        assert_eq!(
            fs::read(sc.path("out")).unwrap(),
            b"prefix:\0\xff\ntail\x80"
        );
        assert_eq!(
            fs::read(sc.path("err")).unwrap(),
            b"cat: 'missing file': No such file or directory\n"
        );
    }

    #[test]
    fn dispatch_escapes_apostrophe_in_failed_operand() {
        let sc = ScratchCtx::new("cat-quote");
        let mut io = MemIo::new("");
        let args = ["x'y", "a'b c", "a'b$", "a'b#"].map(OsString::from);
        let result = crate::run("cat", &args, &mut io.split(), &sc.ctx());
        assert!(matches!(result, Some(winux_core::Outcome::Status(1))));
        assert!(io.output.is_empty());
        let expected = ["\"x'y\"", "\"a'b c\"", "'a'\\''b$'", "'a'\\''b#'"]
            .map(|name| format!("cat: {name}: No such file or directory\n"))
            .concat();
        assert_eq!(io.err(), expected);
    }

    #[test]
    fn dispatch_declines_only_unknown_names_before_io() {
        let sc = ScratchCtx::new("cat-decline");
        let mut io = MemIo::new("untouched");
        let args = ["-", "-Z"].map(OsString::from);
        assert!(crate::run("unknown-cat", &args, &mut io.split(), &sc.ctx()).is_none());
        assert!(io.output.is_empty() && io.errout.is_empty());
        assert_eq!(io.input.position(), 0);
        let result = crate::run("cat", &args, &mut io.split(), &sc.ctx());
        assert!(matches!(result, Some(winux_core::Outcome::Status(1))));
        assert_eq!(io.input.position(), 0);
        assert!(io.output.is_empty());
        assert_eq!(
            io.err(),
            "cat: invalid option -- 'Z'\nTry 'cat --help' for more information.\n"
        );
    }

    #[test]
    fn unmatched_posix_glob_stays_literal() {
        // The GNU glob default: no match keeps the operand literal, so
        // the diagnostic names exactly what the user typed.
        let sc = ScratchCtx::new("cat-posix-nomatch");
        let pattern = format!("{}/zz*.txt", sc.posix());
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let args: Vec<OsString> = [pattern.as_str()].iter().map(OsString::from).collect();
        let rc = cat_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(
            io.err().contains(&format!("cat: '{pattern}':")),
            "{}",
            io.err()
        );
    }

    #[test]
    fn cat_write_error_stops_infinite_stream_and_exits_one() {
        struct FullWriter;
        impl std::io::Write for FullWriter {
            fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    "No space left on device",
                ))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sc = ScratchCtx::new("cat-full");
        let mut stdin = std::io::repeat(0);
        let mut stdout = FullWriter;
        let mut stderr = Vec::new();
        let mut io = Io {
            stdin: &mut stdin,
            stdout: &mut stdout,
            stderr: &mut stderr,
        };
        match cat_cmd(&[], &mut io, &sc.ctx()) {
            Err(CmdError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::StorageFull),
            other => panic!("expected CmdError::Io(StorageFull), got {other:?}"),
        }
        assert!(
            stderr.is_empty(),
            "err={}",
            String::from_utf8_lossy(&stderr)
        );
    }

    #[test]
    fn cat_number_streams_each_chunk_before_eof() {
        struct TwoChunkReader(usize);
        impl std::io::Read for TwoChunkReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => {
                        let s = b"hello\n";
                        buf[..s.len()].copy_from_slice(s);
                        Ok(s.len())
                    }
                    2 => {
                        let s = b"world\n";
                        buf[..s.len()].copy_from_slice(s);
                        Ok(s.len())
                    }
                    _ => Ok(0),
                }
            }
        }
        struct RecordingWriter(Vec<Vec<u8>>);
        impl std::io::Write for RecordingWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.push(buf.to_vec());
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sc = ScratchCtx::new("cat-stream-n");
        let mut stdin = TwoChunkReader(0);
        let mut stdout = RecordingWriter(Vec::new());
        let mut stderr = Vec::new();
        let mut io = Io {
            stdin: &mut stdin,
            stdout: &mut stdout,
            stderr: &mut stderr,
        };
        let rc = cat_cmd(&[OsString::from("-n")], &mut io, &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(stdout.0.len(), 2);
        assert_eq!(stdout.0[0], b"     1\thello\n");
        assert_eq!(stdout.0[1], b"     2\tworld\n");
        assert!(stderr.is_empty());
    }

    #[test]
    fn cat_opens_dev_zero_by_path() {
        let sc = ScratchCtx::new("cat-dev-zero");
        let mut r = crate::fsutil::open_read_operand(&sc.ctx(), "/dev/zero").unwrap();
        let mut buf = [1u8; 8];
        let n = std::io::Read::read(&mut r, &mut buf).unwrap();
        assert_eq!(n, 8);
        assert_eq!(buf, [0u8; 8]);
    }
}