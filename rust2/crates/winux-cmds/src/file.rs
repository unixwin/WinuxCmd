//! `file` — determine file type by content and filesystem attributes (`#1488`).
//!
//! Ported from `src/commands/file.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('b'), long: "brief", takes_value: false },
    OptSpec { short: Some('c'), long: "checking-printout", takes_value: false },
    OptSpec { short: Some('f'), long: "files-from", takes_value: true },
    OptSpec { short: Some('k'), long: "keep-going", takes_value: false },
    OptSpec { short: Some('m'), long: "magic-file", takes_value: true },
    OptSpec { short: Some('h'), long: "no-dereference", takes_value: false },
    OptSpec { short: Some('i'), long: "mime", takes_value: false },
    OptSpec { short: Some('L'), long: "dereference", takes_value: false },
    OptSpec { short: Some('n'), long: "no-buffer", takes_value: false },
    OptSpec { short: Some('N'), long: "no-pad", takes_value: false },
    OptSpec { short: Some('z'), long: "uncompress", takes_value: false },
    OptSpec { short: Some('e'), long: "exclude", takes_value: true },
    OptSpec { short: None, long: "exclude-quiet", takes_value: true },
    OptSpec { short: None, long: "mime-encoding", takes_value: false },
    OptSpec { short: None, long: "extension", takes_value: false },
    OptSpec { short: None, long: "apple", takes_value: false },
    OptSpec { short: Some('l'), long: "list", takes_value: false },
    OptSpec { short: Some('C'), long: "compile", takes_value: false },
    OptSpec { short: Some('d'), long: "debug", takes_value: false },
    OptSpec { short: Some('v'), long: "version", takes_value: false },
];

const HELP: &str = "\
Usage: file [OPTION...] [FILE...]
Determine type of FILEs.

  -b, --brief                do not prepend filenames to output lines
  -c, --checking-printout    print the checking format
  -C, --compile              compile file specified by -m
  -d, --debug                print debugging messages
  -e, --exclude=TEST         exclude TEST from the list of test to be
                               performed for file
      --exclude-quiet=TEST   like --exclude, ignoring unknown tests
  -f, --files-from=FILE      read the filenames to be examined from FILE
  -h, --no-dereference       don't follow symlinks
  -i, --mime                 output MIME type strings
      --mime-encoding        output the MIME encoding
      --extension            output a slash-separated list of extensions
      --apple                output the Apple CREATOR/TYPE
  -k, --keep-going           don't stop at the first match
  -l, --list                 list magic strength
  -L, --dereference          follow symlinks
  -m, --magic-file=LIST      use LIST as a colon-separated list of magic
  -n, --no-buffer            do not buffer output
  -N, --no-pad               do not pad output
  -z, --uncompress           try to look inside compressed files
      --help                 display this help and exit
  -v, --version              output version information and exit
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Description,
    Mime,
    MimeEncoding,
    Extension,
    Apple,
}

#[derive(Default)]
struct Exclusions {
    soft: bool,
    ascmagic: bool,
    encoding: bool,
    text: bool,
}

struct Classification {
    description: String,
    mime: &'static str,
    extension: &'static str,
    apple: &'static str,
}

impl Classification {
    fn plain(description: impl Into<String>, mime: &'static str) -> Self {
        Self {
            description: description.into(),
            mime,
            extension: "",
            apple: "UNKNUNKN",
        }
    }
}

fn known_test_name(name: &str) -> bool {
    matches!(
        name,
        "apptype" | "ascmagic" | "compress" | "elf" | "encoding" | "soft" | "tar" | "text"
    )
}

fn apply_test_name(excl: &mut Exclusions, name: &str) {
    match name {
        "soft" => excl.soft = true,
        "ascmagic" => excl.ascmagic = true,
        "encoding" => excl.encoding = true,
        "text" => excl.text = true,
        _ => {}
    }
}

fn classify_by_magic(h: &[u8]) -> Option<Classification> {
    if h.starts_with(b"%PDF-") {
        return Some(Classification {
            description: "PDF document".into(),
            mime: "application/pdf; charset=binary",
            extension: "pdf",
            apple: "UNKNUNKN",
        });
    }
    if h.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(Classification {
            description: "PNG image data".into(),
            mime: "image/png; charset=binary",
            extension: "png",
            apple: "UNKNUNKN",
        });
    }
    if h.starts_with(b"\xff\xd8\xff") {
        return Some(Classification {
            description: "JPEG image data".into(),
            mime: "image/jpeg; charset=binary",
            extension: "jpeg/jpg/jpe/jfif",
            apple: "8BIMJPEG",
        });
    }
    if h.starts_with(b"GIF87a") || h.starts_with(b"GIF89a") {
        return Some(Classification {
            description: "GIF image data".into(),
            mime: "image/gif; charset=binary",
            extension: "gif",
            apple: "8BIMGIFf",
        });
    }
    if h.len() >= 4
        && h[0] == b'P'
        && h[1] == b'K'
        && matches!((h[2], h[3]), (3, 4) | (5, 6) | (7, 8))
    {
        return Some(Classification {
            description: "Zip archive data".into(),
            mime: "application/zip; charset=binary",
            extension: "zip",
            apple: "UNKNUNKN",
        });
    }
    if h.starts_with(b"\x1f\x8b") {
        return Some(Classification {
            description: "gzip compressed data".into(),
            mime: "application/gzip; charset=binary",
            extension: "gz",
            apple: "UNKNUNKN",
        });
    }
    if h.starts_with(b"BM") {
        return Some(Classification {
            description: "PC bitmap image data".into(),
            mime: "image/bmp; charset=binary",
            extension: "bmp",
            apple: "????BMPp",
        });
    }
    if h.starts_with(b"\x7fELF") {
        return Some(Classification::plain(
            "ELF executable",
            "application/x-executable; charset=binary",
        ));
    }
    if h.starts_with(b"MZ") {
        return Some(Classification {
            description: "MS-DOS executable".into(),
            mime: "application/x-dosexec; charset=binary",
            extension: "exe",
            apple: "UNKNUNKN",
        });
    }
    None
}

fn classify_by_shebang(data: &[u8], excl_encoding: bool) -> Option<Classification> {
    if !data.starts_with(b"#!") {
        return None;
    }
    let line_end = data[2..]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .map_or(data.len(), |p| 2 + p);
    fn basename(p: &str) -> &str {
        p.rsplit(['/', '\\']).next().unwrap_or(p)
    }
    let line = String::from_utf8_lossy(&data[2..line_end]);
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let mut prog = basename(tokens[0]);
    if prog == "env" {
        let mut idx = 1;
        while idx < tokens.len() && tokens[idx].starts_with('-') {
            idx += 1;
        }
        prog = basename(tokens.get(idx)?);
    }
    let mut cls = match prog {
        "sh" => Classification::plain(
            "POSIX shell script, ASCII text executable",
            "text/x-shellscript; charset=us-ascii",
        ),
        "bash" => Classification::plain(
            "Bourne-Again shell script, ASCII text executable",
            "text/x-shellscript; charset=us-ascii",
        ),
        "zsh" => Classification::plain(
            "Paul Falstad's zsh script, ASCII text executable",
            "text/x-shellscript; charset=us-ascii",
        ),
        p if p.starts_with("python") => Classification::plain(
            "Python script, ASCII text executable",
            "text/x-script.python; charset=us-ascii",
        ),
        p if p.starts_with("perl") => Classification::plain(
            "Perl script text executable",
            "text/x-perl; charset=us-ascii",
        ),
        p if p.starts_with("ruby") => Classification::plain(
            "Ruby script, ASCII text executable",
            "text/x-ruby; charset=us-ascii",
        ),
        "node" | "nodejs" => Classification::plain(
            "Node.js script executable, ASCII text",
            "text/javascript; charset=us-ascii",
        ),
        _ => return None,
    };
    if excl_encoding {
        cls.description = cls
            .description
            .replace(", ASCII text executable", " executable (binary data)")
            .replace(", ASCII text", " (binary data)")
            .replace(" text executable", " executable (binary data)");
        cls.mime = match cls.mime {
            "text/x-shellscript; charset=us-ascii" => "text/x-shellscript; charset=binary",
            "text/x-script.python; charset=us-ascii" => "text/x-script.python; charset=binary",
            "text/x-perl; charset=us-ascii" => "text/x-perl; charset=binary",
            "text/x-ruby; charset=us-ascii" => "text/x-ruby; charset=binary",
            "text/javascript; charset=us-ascii" => "text/javascript; charset=binary",
            other => other,
        };
    }
    Some(cls)
}

fn looks_like_json(data: &[u8]) -> bool {
    let mut i = 0;
    while i < data.len() && matches!(data[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    if i >= data.len() || !matches!(data[i], b'{' | b'[') {
        return false;
    }
    let mut stack = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for &c in &data[i..] {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                in_string = false;
            } else if c < 0x20 {
                return false;
            }
            continue;
        }
        match c {
            b'"' => in_string = true,
            b'{' => stack.push(b'}'),
            b'[' => stack.push(b']'),
            b'}' | b']' => {
                if stack.pop() != Some(c) {
                    return false;
                }
            }
            _ => {}
        }
    }
    stack.is_empty() || !in_string
}

fn line_terminator_suffix(data: &[u8]) -> &'static str {
    let mut crlf = 0usize;
    let mut lf_only = 0usize;
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' {
            if i > 0 && data[i - 1] == b'\r' {
                crlf += 1;
            } else {
                lf_only += 1;
            }
        }
    }
    if crlf > 0 && lf_only == 0 {
        ", with CRLF line terminators"
    } else if crlf > 0 && lf_only > 0 {
        ", with CRLF, LF line terminators"
    } else {
        ""
    }
}

fn classify_text(data: &[u8]) -> Classification {
    let mut has_nul = false;
    let mut has_multibyte = false;
    let mut utf8_valid = true;
    let mut printable = 0usize;

    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c == 0 {
            has_nul = true;
            i += 1;
            continue;
        }
        if c < 0x80 {
            if (0x20..=0x7e).contains(&c) || matches!(c, b'\t' | b'\n' | b'\r' | b'\x0c' | b'\x0b' | b'\x08') {
                printable += 1;
            }
            i += 1;
            continue;
        }
        if c >= 0xa0 {
            printable += 1;
        }
        let len = match c {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 0,
        };
        let seq_ok = len > 0
            && i + len <= data.len()
            && (1..len).all(|k| (data[i + k] & 0xc0) == 0x80);
        if seq_ok {
            has_multibyte = true;
            i += len;
        } else {
            utf8_valid = false;
            i += 1;
        }
    }

    let suffix = line_terminator_suffix(data);
    if !has_nul && utf8_valid {
        if has_multibyte {
            return Classification::plain(
                format!("Unicode text, UTF-8 text{suffix}"),
                "text/plain; charset=utf-8",
            );
        }
        if printable == data.len() {
            return Classification::plain(
                format!("ASCII text{suffix}"),
                "text/plain; charset=us-ascii",
            );
        }
    }
    if !has_nul && !data.is_empty() && printable * 10 >= data.len() * 9 {
        return Classification::plain(
            format!("ISO-8859 text{suffix}"),
            "text/plain; charset=iso-8859-1",
        );
    }
    Classification::plain("data", "application/octet-stream; charset=binary")
}

fn classify_content(path: &Path, excl: &Exclusions) -> Classification {
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() == 0 {
            return Classification::plain("empty", "inode/x-empty; charset=binary");
        }
    }
    let Ok(mut f) = File::open(path) else {
        return Classification::plain("data", "application/octet-stream; charset=binary");
    };
    let mut data = vec![0u8; 256 * 1024];
    let n = f.read(&mut data).unwrap_or(0);
    data.truncate(n);
    if data.is_empty() {
        return Classification::plain("empty", "inode/x-empty; charset=binary");
    }
    if !excl.soft {
        if let Some(c) = classify_by_magic(&data) {
            return c;
        }
    }
    if !excl.ascmagic {
        if let Some(c) = classify_by_shebang(&data, excl.encoding) {
            return c;
        }
    }
    if !excl.text {
        if looks_like_json(&data) {
            return Classification::plain(
                "JSON text data",
                "application/json; charset=us-ascii",
            );
        }
        let mut text = classify_text(&data);
        if excl.encoding
            && !text.mime.contains("charset=binary")
            && !text.mime.contains("charset=us-ascii")
        {
            text = Classification::plain("data", "application/octet-stream; charset=binary");
        }
        return text;
    }
    Classification::plain("data", "application/octet-stream; charset=binary")
}

fn mime_encoding_of(mime: &str) -> &str {
    mime.split("charset=").nth(1).unwrap_or("binary")
}

fn render_mode(c: &Classification, mode: OutputMode) -> String {
    match mode {
        OutputMode::Description => c.description.clone(),
        OutputMode::Mime => c.mime.to_string(),
        OutputMode::MimeEncoding => mime_encoding_of(c.mime).to_string(),
        OutputMode::Extension => c.extension.to_string(),
        OutputMode::Apple => c.apple.to_string(),
    }
}

fn process_file(
    ctx: &Ctx,
    operand: &str,
    brief: bool,
    deref: bool,
    mode: OutputMode,
    excl: &Exclusions,
) -> String {
    let resolved = fsutil::resolve(ctx, operand);
    let meta = if deref {
        fs::metadata(&resolved)
    } else {
        fs::symlink_metadata(&resolved)
    };
    let meta = match meta {
        Ok(m) => m,
        Err(e) => {
            let reason = fsutil::gnu_open_reason(ctx, operand, &e, false);
            let detail = format!("cannot open '{operand}' ({reason})");
            return if brief {
                detail
            } else {
                format!("{operand}: {detail}")
            };
        }
    };

    let ft = meta.file_type();
    let c = if ft.is_symlink() {
        Classification::plain("symbolic link", "inode/symlink; charset=binary")
    } else if ft.is_dir() {
        Classification::plain("directory", "inode/directory; charset=binary")
    } else {
        classify_content(&resolved, excl)
    };
    let val = render_mode(&c, mode);
    if brief {
        val
    } else {
        format!("{operand}: {val}")
    }
}

pub fn file_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("file", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        io.stdout.write_all(HELP.as_bytes())?;
        return Ok(0);
    }
    if parsed.has("version") {
        writeln!(io.stdout, "file-5.45 (WinuxCmd)")?;
        return Ok(0);
    }
    if parsed.has("compile") {
        writeln!(
            io.stderr,
            "file: [DIFFERS] --compile is not available on Windows: the magic database is built in"
        )?;
        return Ok(1);
    }
    if parsed.has("list") {
        writeln!(
            io.stdout,
            "file: built-in magic table [DIFFERS: no external magic file on Windows]"
        )?;
        writeln!(io.stdout, "0\tstring\t%PDF-\tPDF document")?;
        writeln!(io.stdout, "0\tstring\t\\x89PNG\tPNG image data")?;
        writeln!(io.stdout, "0\tstring\t\\xff\\xd8\\xff\tJPEG image data")?;
        writeln!(io.stdout, "0\tstring\tGIF8\tGIF image data")?;
        writeln!(io.stdout, "0\tstring\tPK\\x03\\x04\tZip archive data")?;
        writeln!(io.stdout, "0\tstring\t\\x1f\\x8b\tgzip compressed data")?;
        writeln!(io.stdout, "0\tstring\tBM\tPC bitmap image data")?;
        writeln!(io.stdout, "0\tstring\t\\x7fELF\tELF executable")?;
        writeln!(io.stdout, "0\tstring\tMZ\tMS-DOS executable")?;
        return Ok(0);
    }

    let mut paths = Vec::new();
    if let Some(files_from) = parsed.value_of("files-from") {
        let resolved = fsutil::resolve(ctx, files_from);
        let Ok(content) = fs::read_to_string(&resolved) else {
            writeln!(
                io.stderr,
                "file: cannot open '{files_from}': No such file or directory"
            )?;
            return Ok(1);
        };
        for line in content.lines() {
            if !line.is_empty() {
                paths.push(line.to_string());
            }
        }
    } else if parsed.positionals.is_empty() {
        writeln!(io.stderr, "Usage: file [OPTION...] [FILE]...")?;
        return Ok(1);
    } else {
        for pos in &parsed.positionals {
            let arg = pos.to_string_lossy().into_owned();
            if glob::contains_wildcard(&arg) {
                if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                    paths.extend(expanded);
                    continue;
                }
            }
            paths.push(arg);
        }
    }

    let brief = parsed.has("brief");
    let deref = parsed.has("dereference") && !parsed.has("no-dereference");
    let debug = parsed.has("debug");

    let mut excl = Exclusions::default();
    for (key, val) in &parsed.values {
        if key == "exclude" || key == "exclude-quiet" {
            let quiet = key == "exclude-quiet";
            for name in val.split(',').filter(|s| !s.is_empty()) {
                if known_test_name(name) {
                    apply_test_name(&mut excl, name);
                } else if !quiet {
                    writeln!(io.stderr, "file: '{name}' is not a valid test")?;
                    return Ok(1);
                }
            }
        }
    }

    let mut mode = OutputMode::Description;
    for ev in &parsed.events {
        match ev.key.as_str() {
            "mime" => mode = OutputMode::Mime,
            "mime-encoding" => mode = OutputMode::MimeEncoding,
            "extension" => mode = OutputMode::Extension,
            "apple" => mode = OutputMode::Apple,
            _ => {}
        }
    }

    if parsed.has("checking-printout") {
        writeln!(
            io.stdout,
            "file: compiled with magic number detection based on file contents"
        )?;
        writeln!(io.stdout, "file: no magic file format on Windows")?;
        return Ok(0);
    }
    if parsed.has("magic-file") {
        writeln!(io.stderr, "file: --magic-file is not supported on Windows")?;
        writeln!(
            io.stderr,
            "file: file type detection uses built-in content tests on Windows"
        )?;
        return Ok(1);
    }

    if debug {
        writeln!(io.stderr, "file: [debug] using built-in magic tests")?;
    }
    for path in &paths {
        if debug {
            writeln!(io.stderr, "file: [debug] classifying '{path}'")?;
        }
        let line = process_file(ctx, path, brief, deref, mode, &excl);
        writeln!(io.stdout, "{line}")?;
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = file_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn classifies_magic_text_json_and_missing() {
        let sc = ScratchCtx::new("file-basic");
        fs::write(sc.path("doc.txt"), b"%PDF-1.7\n").unwrap();
        fs::write(sc.path("hello.jpg"), b"hello world\n").unwrap();
        fs::write(sc.path("data.json"), br#"{"a": 1}"#).unwrap();

        let (rc, out, err) = run(&sc, &["-b", "doc.txt", "hello.jpg", "data.json"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "PDF document\nASCII text\nJSON text data\n");

        let (rc_m, out_m, _) = run(&sc, &["-b", "-i", "doc.txt"]);
        assert_eq!(rc_m, 0);
        assert_eq!(out_m, "application/pdf; charset=binary\n");

        let (rc_miss, out_miss, _) = run(&sc, &["missing_file_xyz"]);
        assert_eq!(rc_miss, 0);
        assert!(out_miss.contains("cannot open 'missing_file_xyz'"));
    }

    #[test]
    fn excludes_and_unknown_test_error() {
        let sc = ScratchCtx::new("file-excl");
        fs::write(sc.path("script.sh"), b"#!/bin/sh\necho hi\n").unwrap();

        let (rc, out, _) = run(&sc, &["-b", "-e", "ascmagic", "script.sh"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "ASCII text\n");

        let (rc_enc, out_enc, _) = run(&sc, &["-b", "-e", "encoding", "script.sh"]);
        assert_eq!(rc_enc, 0);
        assert_eq!(out_enc, "POSIX shell script executable (binary data)\n");

        let (rc_bad, _, err_bad) = run(&sc, &["-e", "bogus_test", "script.sh"]);
        assert_eq!(rc_bad, 1);
        assert!(err_bad.contains("'bogus_test' is not a valid test"));
    }
}
