//! `file` — determine file type (`#1488`).
//!
//! Ported from `src/commands/file.cpp` (`std`-only, explicit `Io`/`Ctx`).
//! Classifies files by filesystem metadata, magic numbers, shebangs,
//! JSON structure, and text encoding (ASCII / UTF-8 / ISO-8859 / binary).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use winux_core::{i18n, tr, CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fs_win, fsutil, glob, gnuhelp};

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
];

const HELP: &str = "\
Usage: file [OPTION...] [FILE]...
Determine file type.

  -b, --brief              do not prepend filenames to output lines
  -c, --checking-printout  print the checking format
  -C, --compile            compile a magic file
  -d, --debug              print debugging messages
  -e, --exclude=TEST       exclude the named test from classification
      --exclude-quiet=TEST exclude a test, ignoring unknown tests
  -f, --files-from=FILE    read the filenames from FILE
  -h, --no-dereference     don't follow symlinks
  -i, --mime               output MIME type strings
  -k, --keep-going         don't stop at first match
  -l, --list               list the built-in magic table
  -L, --dereference        follow symlinks
  -m, --magic-file=FILE    use FILE as magic file
  -n, --no-buffer          do not buffer output
  -N, --no-pad             do not pad output
  -z, --uncompress         try to decompress compressed files
      --mime-encoding      output the MIME encoding
      --extension          output a slash-separated list of extensions
      --apple              output the Apple CREATOR/TYPE
      --help               display this help and exit
      --version            output version information and exit

Examples:
  file document.txt
  file image.jpg
  file -b script.py
";

struct FileClassification {
    description: String,
    mime: String,
}

struct FullClassification {
    classification: FileClassification,
    extension: String,
    apple: String,
}

#[derive(Default)]
struct Exclusions {
    soft: bool,
    ascmagic: bool,
    encoding: bool,
    text: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Description,
    Mime,
    MimeEncoding,
    Extension,
    Apple,
}

fn read_file_prefix(path: &Path, max_bytes: usize) -> Vec<u8> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; max_bytes];
    let n = f.read(&mut buf).unwrap_or(0);
    buf.truncate(n);
    buf
}

fn classify_by_magic(header: &[u8]) -> Option<FileClassification> {
    if header.starts_with(b"%PDF-") {
        return Some(FileClassification {
            description: "PDF document".to_string(),
            mime: "application/pdf; charset=binary".to_string(),
        });
    }
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(FileClassification {
            description: "PNG image data".to_string(),
            mime: "image/png; charset=binary".to_string(),
        });
    }
    if header.starts_with(b"\xff\xd8\xff") {
        return Some(FileClassification {
            description: "JPEG image data".to_string(),
            mime: "image/jpeg; charset=binary".to_string(),
        });
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return Some(FileClassification {
            description: "GIF image data".to_string(),
            mime: "image/gif; charset=binary".to_string(),
        });
    }
    if header.len() >= 4
        && header[0] == b'P'
        && header[1] == b'K'
        && matches!((header[2], header[3]), (3, 4) | (5, 6) | (7, 8))
    {
        return Some(FileClassification {
            description: "Zip archive data".to_string(),
            mime: "application/zip; charset=binary".to_string(),
        });
    }
    if header.starts_with(b"\x1f\x8b") {
        return Some(FileClassification {
            description: "gzip compressed data".to_string(),
            mime: "application/gzip; charset=binary".to_string(),
        });
    }
    if header.starts_with(b"BM") {
        return Some(FileClassification {
            description: "PC bitmap image data".to_string(),
            mime: "image/bmp; charset=binary".to_string(),
        });
    }
    if header.starts_with(b"\x7fELF") {
        return Some(FileClassification {
            description: "ELF executable".to_string(),
            mime: "application/x-executable; charset=binary".to_string(),
        });
    }
    if header.starts_with(b"MZ") {
        return Some(FileClassification {
            description: "MS-DOS executable".to_string(),
            mime: "application/x-dosexec; charset=binary".to_string(),
        });
    }
    None
}

fn classify_by_shebang(data: &[u8]) -> Option<FileClassification> {
    if data.len() < 2 || data[0] != b'#' || data[1] != b'!' {
        return None;
    }
    let line_end = data[2..]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .map(|r| 2 + r)
        .unwrap_or(data.len());
    let line = String::from_utf8_lossy(&data[2..line_end]);
    let tokens: Vec<&str> = line.split([' ', '\t']).filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return None;
    }
    fn basename_of(p: &str) -> &str {
        match p.rfind(['/', '\\']) {
            Some(pos) => &p[pos + 1..],
            None => p,
        }
    }
    let mut program = basename_of(tokens[0]);
    if program == "env" {
        let mut t = 1usize;
        while t < tokens.len() && tokens[t].starts_with('-') {
            t += 1;
        }
        if t >= tokens.len() {
            return None;
        }
        program = basename_of(tokens[t]);
    }
    if program == "sh" {
        return Some(FileClassification {
            description: "POSIX shell script, ASCII text executable".to_string(),
            mime: "text/x-shellscript; charset=us-ascii".to_string(),
        });
    }
    if program == "bash" {
        return Some(FileClassification {
            description: "Bourne-Again shell script, ASCII text executable".to_string(),
            mime: "text/x-shellscript; charset=us-ascii".to_string(),
        });
    }
    if program == "zsh" {
        return Some(FileClassification {
            description: "Paul Falstad's zsh script, ASCII text executable".to_string(),
            mime: "text/x-shellscript; charset=us-ascii".to_string(),
        });
    }
    if program.starts_with("python") {
        return Some(FileClassification {
            description: "Python script, ASCII text executable".to_string(),
            mime: "text/x-script.python; charset=us-ascii".to_string(),
        });
    }
    if program.starts_with("perl") {
        return Some(FileClassification {
            description: "Perl script text executable".to_string(),
            mime: "text/x-perl; charset=us-ascii".to_string(),
        });
    }
    if program.starts_with("ruby") {
        return Some(FileClassification {
            description: "Ruby script, ASCII text executable".to_string(),
            mime: "text/x-ruby; charset=us-ascii".to_string(),
        });
    }
    if program == "node" || program == "nodejs" {
        return Some(FileClassification {
            description: "Node.js script executable, ASCII text".to_string(),
            mime: "text/javascript; charset=us-ascii".to_string(),
        });
    }
    None
}

fn looks_like_json(data: &[u8]) -> bool {
    let mut i = 0usize;
    while i < data.len() && matches!(data[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    if i >= data.len() || !matches!(data[i], b'{' | b'[') {
        return false;
    }
    let mut stack: Vec<u8> = Vec::new();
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

fn classify_text(data: &[u8]) -> FileClassification {
    let mut has_nul = false;
    let mut has_multibyte = false;
    let mut utf8_valid = true;
    let mut printable = 0usize;

    let ascii_control_ok = |c: u8| matches!(c, b'\t' | b'\n' | b'\r' | 0x0C | 0x0B | 0x08);
    let mut i = 0usize;
    while i < data.len() {
        let c = data[i];
        if c == 0 {
            has_nul = true;
            i += 1;
            continue;
        }
        if c < 0x80 {
            if (0x20..=0x7E).contains(&c) || ascii_control_ok(c) {
                printable += 1;
            }
            i += 1;
            continue;
        }
        if c >= 0xA0 {
            printable += 1;
        }
        let len = if (0xC2..=0xDF).contains(&c) {
            2
        } else if (0xE0..=0xEF).contains(&c) {
            3
        } else if (0xF0..=0xF4).contains(&c) {
            4
        } else {
            0
        };
        let seq_ok = len > 0
            && i + len <= data.len()
            && (1..len).all(|k| (data[i + k] & 0xC0) == 0x80);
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
            return FileClassification {
                description: format!("Unicode text, UTF-8 text{suffix}"),
                mime: "text/plain; charset=utf-8".to_string(),
            };
        }
        if printable == data.len() {
            return FileClassification {
                description: format!("ASCII text{suffix}"),
                mime: "text/plain; charset=us-ascii".to_string(),
            };
        }
    }
    if !has_nul && !data.is_empty() && printable * 10 >= data.len() * 9 {
        return FileClassification {
            description: format!("ISO-8859 text{suffix}"),
            mime: "text/plain; charset=iso-8859-1".to_string(),
        };
    }
    FileClassification {
        description: "data".to_string(),
        mime: "application/octet-stream; charset=binary".to_string(),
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

fn classify_content(path: &Path, excl: &Exclusions) -> FullClassification {
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() == 0 {
            return FullClassification {
                classification: FileClassification {
                    description: "empty".to_string(),
                    mime: "inode/x-empty; charset=binary".to_string(),
                },
                extension: String::new(),
                apple: "UNKNUNKN".to_string(),
            };
        }
    }
    let data = read_file_prefix(path, 256 * 1024);
    if data.is_empty() {
        return FullClassification {
            classification: FileClassification {
                description: "data".to_string(),
                mime: "application/octet-stream; charset=binary".to_string(),
            },
            extension: String::new(),
            apple: "UNKNUNKN".to_string(),
        };
    }
    if !excl.soft {
        if let Some(magic) = classify_by_magic(&data) {
            let mut full = FullClassification {
                extension: String::new(),
                apple: "UNKNUNKN".to_string(),
                classification: magic,
            };
            let m = full.classification.mime.as_str();
            if m.starts_with("application/pdf") {
                full.extension = "pdf".to_string();
            } else if m.starts_with("image/png") {
                full.extension = "png".to_string();
            } else if m.starts_with("image/jpeg") {
                full.extension = "jpeg/jpg/jpe/jfif".to_string();
                full.apple = "8BIMJPEG".to_string();
            } else if m.starts_with("image/gif") {
                full.extension = "gif".to_string();
                full.apple = "8BIMGIFf".to_string();
            } else if m.starts_with("application/zip") {
                full.extension = "zip".to_string();
            } else if m.starts_with("application/gzip") {
                full.extension = "gz".to_string();
            } else if m.starts_with("image/bmp") {
                full.extension = "bmp".to_string();
                full.apple = "????BMPp".to_string();
            } else if m.starts_with("application/x-dosexec") {
                full.extension = "exe".to_string();
            }
            return full;
        }
    }
    if !excl.ascmagic {
        if let Some(script) = classify_by_shebang(&data) {
            return FullClassification {
                classification: script,
                extension: String::new(),
                apple: "UNKNUNKN".to_string(),
            };
        }
    }
    if !excl.text {
        if looks_like_json(&data) {
            return FullClassification {
                classification: FileClassification {
                    description: "JSON text data".to_string(),
                    mime: "application/json; charset=us-ascii".to_string(),
                },
                extension: String::new(),
                apple: "UNKNUNKN".to_string(),
            };
        }
        let mut text = classify_text(&data);
        if excl.encoding
            && !text.mime.contains("charset=binary")
            && !text.mime.contains("charset=us-ascii")
        {
            text = FileClassification {
                description: "data".to_string(),
                mime: "application/octet-stream; charset=binary".to_string(),
            };
        }
        return FullClassification {
            classification: text,
            extension: String::new(),
            apple: "UNKNUNKN".to_string(),
        };
    }
    FullClassification {
        classification: FileClassification {
            description: "data".to_string(),
            mime: "application/octet-stream; charset=binary".to_string(),
        },
        extension: String::new(),
        apple: "UNKNUNKN".to_string(),
    }
}

fn mime_encoding_of(mime: &str) -> String {
    mime.split_once("charset=")
        .map(|(_, enc)| enc.to_string())
        .unwrap_or_else(|| "binary".to_string())
}

fn process_file(
    ctx: &Ctx,
    path: &str,
    brief: bool,
    mode: OutputMode,
    excl: &Exclusions,
) -> String {
    let resolved = fsutil::resolve(ctx, path);
    let meta = match fs::symlink_metadata(&resolved) {
        Ok(m) => m,
        Err(e) => {
            let detail = tr!(
                ctx,
                "command.file.detail.cannot_open",
                "cannot open '{path}' ({reason})",
                path = path,
                reason = fsutil::reason(&e)
            );
            return if brief {
                detail
            } else {
                format!("{path}: {detail}")
            };
        }
    };

    let typ = if meta.file_type().is_symlink() {
        match mode {
            OutputMode::Mime => "inode/symlink; charset=binary".to_string(),
            OutputMode::MimeEncoding => "binary".to_string(),
            OutputMode::Extension => String::new(),
            OutputMode::Apple => "UNKNUNKN".to_string(),
            OutputMode::Description => "symbolic link".to_string(),
        }
    } else if meta.is_dir() {
        match mode {
            OutputMode::Mime => "inode/directory; charset=binary".to_string(),
            OutputMode::MimeEncoding => "binary".to_string(),
            OutputMode::Extension => String::new(),
            OutputMode::Apple => "UNKNUNKN".to_string(),
            OutputMode::Description => "directory".to_string(),
        }
    } else if fs_win::is_winux_fifo_path(&resolved.to_string_lossy()) {
        match mode {
            OutputMode::Mime => "inode/fifo; charset=binary".to_string(),
            OutputMode::MimeEncoding => "binary".to_string(),
            OutputMode::Extension => String::new(),
            OutputMode::Apple => "UNKNUNKN".to_string(),
            OutputMode::Description => "fifo (named pipe)".to_string(),
        }
    } else {
        let full = classify_content(&resolved, excl);
        match mode {
            OutputMode::Mime => full.classification.mime,
            OutputMode::MimeEncoding => mime_encoding_of(&full.classification.mime),
            OutputMode::Extension => full.extension,
            OutputMode::Apple => full.apple,
            OutputMode::Description => full.classification.description,
        }
    };

    if brief {
        typ
    } else {
        format!("{path}: {typ}")
    }
}

pub fn file_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("file", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(io.stdout, "{}", i18n::text(ctx, "command.file.usage", HELP));
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("file", "caomengxuan666")
        );
        return Ok(0);
    }

    if parsed.has("compile") {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.error.compile_unavailable",
                "file: [DIFFERS] --compile is not available on Windows: the magic database is built in"
            )
        );
        return Ok(1);
    }

    if parsed.has("list") {
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.header",
                "file: built-in magic table [DIFFERS: no external magic file on Windows]"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.pdf",
                "0\tstring\t%PDF-\tPDF document"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.png",
                "0\tstring\t\\x89PNG\tPNG image data"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.jpeg",
                "0\tstring\t\\xff\\xd8\\xff\tJPEG image data"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.gif",
                "0\tstring\tGIF8\tGIF image data"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.zip",
                "0\tstring\tPK\\x03\\x04\tZip archive data"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.gzip",
                "0\tstring\t\\x1f\\x8b\tgzip compressed data"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.bmp",
                "0\tstring\tBM\tPC bitmap image data"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.elf",
                "0\tstring\t\\x7fELF\tELF executable"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.mz",
                "0\tstring\tMZ\tMS-DOS executable"
            )
        );
        return Ok(0);
    }

    let mut paths: Vec<String> = Vec::new();
    if let Some(files_from) = parsed.value_of("files-from") {
        let resolved = fsutil::resolve(ctx, files_from);
        let Ok(content) = fs::read_to_string(&resolved) else {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.file.error.cannot_open",
                    "file: cannot open '{file}': No such file or directory",
                    file = files_from
                )
            );
            return Ok(1);
        };
        for line in content.lines() {
            if !line.is_empty() {
                paths.push(line.to_string());
            }
        }
    } else if parsed.positionals.is_empty() {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.usage_line",
                "Usage: file [OPTION...] [FILE]..."
            )
        );
        return Ok(1);
    } else {
        for pos in &parsed.positionals {
            let arg = pos.to_string_lossy();
            if glob::contains_wildcard(&arg) {
                if let Some(files) = glob::glob_expand_in(ctx, &arg) {
                    if !files.is_empty() {
                        paths.extend(files);
                        continue;
                    }
                }
            }
            paths.push(arg.into_owned());
        }
    }

    let brief = parsed.has("brief");
    let debug = parsed.has("debug");

    let mut excl = Exclusions::default();
    let mut apply_exclude = |io: &mut Io, raw: &str, quiet: bool| -> bool {
        for name in raw.split(',') {
            if name.is_empty() {
                continue;
            }
            if known_test_name(name) {
                apply_test_name(&mut excl, name);
            } else if !quiet {
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.file.error.invalid_test",
                        "file: '{name}' is not a valid test",
                        name = name
                    )
                );
                return false;
            }
        }
        true
    };
    for (k, v) in &parsed.values {
        if k == "exclude" && !apply_exclude(io, v, false) {
            return Ok(1);
        }
        if k == "exclude-quiet" && !apply_exclude(io, v, true) {
            return Ok(1);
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
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.checking.builtin_detection",
                "file: compiled with magic number detection based on file contents"
            )
        );
        let _ = writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.checking.no_magic_format",
                "file: no magic file format on Windows"
            )
        );
        return Ok(0);
    }

    if parsed.has("magic-file") {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.error.magic_file_unsupported",
                "file: --magic-file is not supported on Windows"
            )
        );
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.error.builtin_only",
                "file: file type detection uses built-in content tests on Windows"
            )
        );
        return Ok(1);
    }

    if debug {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.debug.builtin_tests",
                "file: [debug] using built-in magic tests"
            )
        );
    }
    for path in &paths {
        if debug {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.file.debug.classifying",
                    "file: [debug] classifying '{path}'",
                    path = path
                )
            );
        }
        let line = process_file(ctx, path, brief, mode, &excl);
        let _ = writeln!(io.stdout, "{line}");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn classifies_magic_shebang_json_and_text() {
        let sc = ScratchCtx::new("file-basic");
        let ctx = sc.ctx();
        std::fs::write(sc.path("a.json"), "{\"k\": 1}\n").unwrap();
        std::fs::write(sc.path("b.py"), "#!/usr/bin/env python3\nprint(1)\n").unwrap();
        std::fs::write(sc.path("c.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
        std::fs::write(sc.path("d.txt"), "hello\n").unwrap();

        let mut io = MemIo::new("");
        let args = vec![
            OsString::from("-b"),
            OsString::from("a.json"),
            OsString::from("b.py"),
            OsString::from("c.png"),
            OsString::from("d.txt"),
            OsString::from("missing"),
        ];
        assert_eq!(file_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        let out = io.out();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "JSON text data");
        assert_eq!(lines[1], "Python script, ASCII text executable");
        assert_eq!(lines[2], "PNG image data");
        assert_eq!(lines[3], "ASCII text");
        assert!(lines[4].starts_with("cannot open 'missing'"));
    }
}
