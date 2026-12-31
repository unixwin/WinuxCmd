//! `file` — determine file type by content and filesystem attributes (`#1488`).
//!
//! Ported from `src/commands/file.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;

use winux_core::{i18n, tr, CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('p'),
        long: "preserve-date",
        takes_value: false,
    },
    OptSpec {
        short: Some('P'),
        long: "parameter",
        takes_value: true,
    },
    OptSpec {
        short: Some('r'),
        long: "raw",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "special-files",
        takes_value: false,
    },
    OptSpec {
        short: Some('S'),
        long: "no-sandbox",
        takes_value: false,
    },
    OptSpec {
        short: Some('F'),
        long: "separator",
        takes_value: true,
    },
    OptSpec {
        short: Some('0'),
        long: "print0",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "mime-type",
        takes_value: false,
    },
    OptSpec {
        short: Some('Z'),
        long: "uncompress-noreport",
        takes_value: false,
    },
    OptSpec {
        short: Some('b'),
        long: "brief",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "checking-printout",
        takes_value: false,
    },
    OptSpec {
        short: Some('f'),
        long: "files-from",
        takes_value: true,
    },
    OptSpec {
        short: Some('k'),
        long: "keep-going",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "magic-file",
        takes_value: true,
    },
    OptSpec {
        short: Some('h'),
        long: "no-dereference",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "mime",
        takes_value: false,
    },
    OptSpec {
        short: Some('L'),
        long: "dereference",
        takes_value: false,
    },
    OptSpec {
        short: Some('n'),
        long: "no-buffer",
        takes_value: false,
    },
    OptSpec {
        short: Some('N'),
        long: "no-pad",
        takes_value: false,
    },
    OptSpec {
        short: Some('z'),
        long: "uncompress",
        takes_value: false,
    },
    OptSpec {
        short: Some('e'),
        long: "exclude",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "exclude-quiet",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "mime-encoding",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "extension",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "apple",
        takes_value: false,
    },
    OptSpec {
        short: Some('l'),
        long: "list",
        takes_value: false,
    },
    OptSpec {
        short: Some('C'),
        long: "compile",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "debug",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "version",
        takes_value: false,
    },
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
  -F, --separator=STRING     separate the filename and result with STRING
  -0, --print0               terminate filenames with a NUL byte
      --mime-type            output only the MIME type
  -Z, --uncompress-noreport  report only the contents of compressed files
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
  -p, --preserve-date        preserve access times
  -P, --parameter=NAME=VALUE set an inspection limit
  -r, --raw                  do not escape unprintable characters
  -s, --special-files        read special files
  -S, --no-sandbox           disable system call sandboxing
  -z, --uncompress           try to look inside compressed files
      --help                 display this help and exit
  -v, --version              output version information and exit
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Description,
    Mime,
    MimeType,
    MimeEncoding,
    Extension,
    Apple,
}

#[derive(Default)]
struct Exclusions {
    json: bool,
    compress: bool,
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
        "apptype"
            | "ascii"
            | "csv"
            | "json"
            | "ascmagic"
            | "compress"
            | "elf"
            | "encoding"
            | "soft"
            | "tar"
            | "text"
    )
}

fn apply_test_name(excl: &mut Exclusions, name: &str) {
    match name {
        "soft" => excl.soft = true,
        "json" => excl.json = true,
        "compress" => excl.compress = true,
        "ascii" | "ascmagic" => excl.ascmagic = true,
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
    // The second element marks a label the oracle prints verbatim from its
    // magic file; every other script language gets the text part appended,
    // terminators included.
    let (mut cls, verbatim) = match prog {
        "sh" => (
            Classification::plain(
                "POSIX shell script, ASCII text executable",
                "text/x-shellscript; charset=us-ascii",
            ),
            false,
        ),
        "bash" => (
            Classification::plain(
                "Bourne-Again shell script, ASCII text executable",
                "text/x-shellscript; charset=us-ascii",
            ),
            false,
        ),
        "zsh" => (
            Classification::plain(
                "Paul Falstad's zsh script, ASCII text executable",
                "text/x-shellscript; charset=us-ascii",
            ),
            false,
        ),
        p if p.starts_with("python") => (
            Classification::plain(
                "Python script, ASCII text executable",
                "text/x-script.python; charset=us-ascii",
            ),
            false,
        ),
        p if p.starts_with("perl") => (
            Classification::plain(
                "Perl script text executable",
                "text/x-perl; charset=us-ascii",
            ),
            true,
        ),
        p if p.starts_with("ruby") => (
            Classification::plain(
                "Ruby script, ASCII text executable",
                "text/x-ruby; charset=us-ascii",
            ),
            false,
        ),
        "node" | "nodejs" => (
            Classification::plain(
                "Node.js script executable, ASCII text",
                "text/javascript; charset=us-ascii",
            ),
            false,
        ),
        _ => return None,
    };
    if excl_encoding {
        // Only the labels the oracle's own text test produces take the
        // suffix. Perl's label comes from its magic file and is printed as
        // it stands, with or without a charset.
        if !verbatim {
            cls.description = cls
                .description
                .replace(", ASCII text executable", " executable (binary data)")
                .replace(", ASCII text", " (binary data)")
                .replace(" text executable", " executable (binary data)");
        }
        cls.mime = match cls.mime {
            "text/x-shellscript; charset=us-ascii" => "text/x-shellscript; charset=binary",
            "text/x-script.python; charset=us-ascii" => "text/x-script.python; charset=binary",
            "text/x-perl; charset=us-ascii" => "text/x-perl; charset=binary",
            "text/x-ruby; charset=us-ascii" => "text/x-ruby; charset=binary",
            "text/javascript; charset=us-ascii" => "text/javascript; charset=binary",
            other => other,
        };
    } else if !verbatim {
        cls.description.push_str(line_terminator_suffix(data));
    }
    Some(cls)
}

/// Deepest level, in open containers, at which the file 5.45 JSON test
/// still accepts a value. The oracle counts the level when it parses a
/// value, so a value inside 251 containers is plain text while the
/// innermost empty container of a document may be the 251st. The bound
/// also caps the recursion of `Parser`.
const JSON_MAX_DEPTH: usize = 250;

/// What the JSON test says about a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Json {
    /// Not JSON: the text tests decide.
    None,
    /// One document: `JSON text data`, `application/json`.
    Single,
    /// Two or more whitespace-separated documents that open with the same
    /// bracket: `New Line Delimited JSON text data`, `application/x-ndjson`.
    Multiple,
}

/// JSON syntax validation for the `JSON text data` face (PR #2102 rescue).
///
/// The original port only balanced brackets and accepted `[section]` / `[1`
/// as `application/json`; the file 5.45 oracle calls both plain text
/// (captain rework, 2026-12-10), so the verdict now comes from a real JSON
/// parse. Every rule below was read off the oracle:
///
/// * a NUL in a parsed string disqualifies JSON: the oracle reports `data` for `["a\0b"]`;
/// * the first non-whitespace byte must be `{` or `[` (top-level scalars
///   such as `"abc"`, `123`, `true` are plain text) and the value must be
///   followed by whitespace only;
/// * whitespace is space, tab, LF and CR;
/// * the oracle's parser is lenient in exactly these places, and so is
///   this one: leading zeros (`01`), trailing commas (`[1,]`, `{"a":1,}`),
///   digitless fraction or exponent heads (`1.`, `.5`), duplicate keys and
///   raw control bytes inside strings all stay JSON;
/// * missing colons, single-quoted strings, a bare `-` or `1e`, unknown
///   escapes, short `\u` escapes and trailing garbage do not;
/// * a second document turns the verdict into newline-delimited JSON when
///   it opens with the same bracket as the first and parses. A second
///   document that fails, or opens with the other bracket, makes the whole
///   buffer text; whatever follows two good documents is not looked at.
fn json_documents(data: &[u8]) -> Json {
    let mut p = Parser::new(data);
    p.skip_ws();
    let first = match p.peek() {
        Some(t @ (b'{' | b'[')) => t,
        _ => return Json::None,
    };
    if p.parse_value().is_err() {
        return Json::None;
    }
    p.skip_ws();
    if p.pos == data.len() {
        return Json::Single;
    }
    // file 5.45 starts the second document one level deeper.
    p.depth = 1;
    if p.peek() != Some(first) || p.parse_value().is_err() {
        return Json::None;
    }
    Json::Multiple
}

/// Bytes the file 5.45 encoding test counts as text in an ASCII buffer:
/// BEL, backspace, tab, LF, VT, FF, CR, ESC and the printable range. Any
/// other byte below 0x20, and DEL, turn the charset `binary`.
fn is_text_byte(c: u8) -> bool {
    matches!(c, 0x07..=0x0d | 0x1b | 0x20..=0x7e)
}

/// Length of the well-formed UTF-8 sequence starting at `i`, with the
/// strictness of the oracle's encoding test: overlong forms, surrogate code
/// points and code points above U+10FFFF are not UTF-8.
fn utf8_sequence_len(data: &[u8], i: usize) -> Option<usize> {
    let lead = data[i];
    let len = match lead {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let rest = data.get(i + 1..i + len)?;
    let second = |lo: u8, hi: u8| (lo..=hi).contains(&rest[0]);
    let head_ok = match lead {
        0xe0 => second(0xa0, 0xbf),
        0xed => second(0x80, 0x9f),
        0xf0 => second(0x90, 0xbf),
        0xf4 => second(0x80, 0x8f),
        _ => second(0x80, 0xbf),
    };
    let tails_ok = rest[1..].iter().all(|&b| (0x80..=0xbf).contains(&b));
    (head_ok && tails_ok).then_some(len)
}

/// Charset the oracle attaches to a JSON verdict. It is the result of its
/// encoding test: `us-ascii` without high bytes, `utf-8` when the high
/// bytes form well-formed UTF-8, `unknown-8bit` when they do not and a raw
/// C1 byte (0x80-0x9f) is among them, `iso-8859-1` otherwise, and `binary`
/// when a byte outside the text family is present. Excluding the encoding
/// test (`-e encoding`) makes it `binary` regardless.
fn json_charset(data: &[u8], excl_encoding: bool) -> &'static str {
    if excl_encoding {
        return "binary";
    }
    let mut binary = false;
    let mut high = false;
    let mut utf8 = true;
    let c1 = data.iter().any(|b| (0x80..=0x9f).contains(b));
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c < 0x80 {
            binary |= !is_text_byte(c);
            i += 1;
        } else {
            high = true;
            if let Some(len) = utf8_sequence_len(data, i) {
                i += len;
            } else {
                utf8 = false;
                i += 1;
            }
        }
    }
    match (binary, high, utf8, c1) {
        (true, ..) => "binary",
        (false, false, ..) => "us-ascii",
        (false, true, true, _) => "utf-8",
        (false, true, false, true) => "unknown-8bit",
        (false, true, false, false) => "iso-8859-1",
    }
}

/// The JSON and NDJSON MIME types with each charset the encoding test
/// can produce.
const JSON_MIME: &[(&str, &str, &str)] = &[
    (
        "application/json",
        "us-ascii",
        "application/json; charset=us-ascii",
    ),
    (
        "application/json",
        "utf-8",
        "application/json; charset=utf-8",
    ),
    (
        "application/json",
        "iso-8859-1",
        "application/json; charset=iso-8859-1",
    ),
    (
        "application/json",
        "unknown-8bit",
        "application/json; charset=unknown-8bit",
    ),
    (
        "application/json",
        "binary",
        "application/json; charset=binary",
    ),
    (
        "application/x-ndjson",
        "us-ascii",
        "application/x-ndjson; charset=us-ascii",
    ),
    (
        "application/x-ndjson",
        "utf-8",
        "application/x-ndjson; charset=utf-8",
    ),
    (
        "application/x-ndjson",
        "iso-8859-1",
        "application/x-ndjson; charset=iso-8859-1",
    ),
    (
        "application/x-ndjson",
        "unknown-8bit",
        "application/x-ndjson; charset=unknown-8bit",
    ),
    (
        "application/x-ndjson",
        "binary",
        "application/x-ndjson; charset=binary",
    ),
];

/// The JSON classification of a buffer, or `None` when the text tests
/// decide.
fn classify_json(data: &[u8], excl_encoding: bool) -> Option<Classification> {
    let kind = match json_documents(data) {
        Json::None => return None,
        Json::Single => ("JSON text data", "application/json"),
        Json::Multiple => ("New Line Delimited JSON text data", "application/x-ndjson"),
    };
    let charset = json_charset(data, excl_encoding);
    let mime = JSON_MIME
        .iter()
        .find(|(k, c, _)| *k == kind.1 && *c == charset)
        .map_or("", |(_, _, mime)| *mime);
    Some(Classification::plain(kind.0, mime))
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
    /// Containers open around the current position.
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            depth: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let c = self.peek();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, c: u8) -> Result<(), ()> {
        if self.peek() == Some(c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(())
        }
    }

    /// value = object | array | string | number | true | false | null
    ///
    /// The level check belongs here, not at container entry: the oracle
    /// rejects a value that sits deeper than `JSON_MAX_DEPTH` open
    /// containers, and an empty container has no value inside it.
    fn parse_value(&mut self) -> Result<(), ()> {
        if self.depth > JSON_MAX_DEPTH {
            return Err(());
        }
        match self.peek().ok_or(())? {
            b'{' => self.parse_container(b'{', b'}', true),
            b'[' => self.parse_container(b'[', b']', false),
            b'"' => self.parse_string(),
            b't' => self.parse_literal(b"true"),
            b'f' => self.parse_literal(b"false"),
            b'n' => self.parse_literal(b"null"),
            b'-' | b'0'..=b'9' | b'.' => self.parse_number(),
            _ => Err(()),
        }
    }

    fn parse_literal(&mut self, word: &[u8]) -> Result<(), ()> {
        if self.data.len() - self.pos >= word.len()
            && &self.data[self.pos..self.pos + word.len()] == word
        {
            self.pos += word.len();
            Ok(())
        } else {
            Err(())
        }
    }

    /// object = '{' ws ( '}' | member ( ws ',' ws member )* [ ws ',' ] ws '}' )
    /// array  = '[' ws ( ']' | value  ( ws ',' ws value  )* [ ws ',' ] ws ']' )
    /// member = string ws ':' ws value
    ///
    /// One body serves both containers: `keyed` selects the object member
    /// form (a quoted key and a colon before every value).
    fn parse_container(&mut self, open: u8, close: u8, keyed: bool) -> Result<(), ()> {
        self.expect(open)?;
        self.depth += 1;
        let parsed = self.container_body(close, keyed);
        self.depth -= 1;
        parsed
    }

    fn container_body(&mut self, close: u8, keyed: bool) -> Result<(), ()> {
        self.skip_ws();
        if self.peek() == Some(close) {
            self.pos += 1;
            return Ok(());
        }
        loop {
            if keyed {
                self.parse_string()?;
                self.skip_ws();
                self.expect(b':')?;
                self.skip_ws();
            }
            self.parse_value()?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some(close) {
                        self.pos += 1;
                        return Ok(());
                    }
                }
                Some(c) if c == close => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(()),
            }
        }
    }

    /// string = '"' ( escape | char )* '"'. The escape set is the JSON one
    /// plus nothing else; any other byte, control bytes included, is
    /// content (the oracle accepts `["a\x01b"]`, `["a\nb"]`).
    fn parse_string(&mut self) -> Result<(), ()> {
        self.expect(b'"')?;
        loop {
            match self.bump().ok_or(())? {
                0 => return Err(()),
                b'"' => return Ok(()),
                b'\\' => match self.bump().ok_or(())? {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                    b'u' => {
                        for _ in 0..4 {
                            if !self.bump().ok_or(())?.is_ascii_hexdigit() {
                                return Err(());
                            }
                        }
                    }
                    _ => return Err(()),
                },
                _ => {}
            }
        }
    }

    /// number = [ '-' ] ( digits ( '.' digits? )? | '.' digits+ )
    ///          ( [eE] [+-] digits+ )?
    ///
    /// Calibrated against the oracle: `01`, `1.`, `.5` and `-01` are JSON;
    /// a bare `-`, `1e`, `1e+`, `.`, `1..2` and a leading `+` are not.
    fn parse_number(&mut self) -> Result<(), ()> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut digits = 0usize;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
            digits += 1;
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return Err(());
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let mut exponent_digits = 0usize;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
                exponent_digits += 1;
            }
            if exponent_digits == 0 {
                return Err(());
            }
        }
        Ok(())
    }
}

/// The line-terminator suffix file 5.45 appends to a text description,
/// read off the oracle:
///
/// * every LF counts, as CRLF when a CR precedes it and as LF otherwise;
/// * a CR counts as CR only when another byte follows it that is not an
///   LF: a CR in the last byte is not a terminator at all (`abc\r` has
///   none, `ab\rcd\r` has the CR kind);
/// * no terminator at all is reported; plain LF on its own is the silent
///   default; otherwise the kinds are listed as CRLF, CR, LF, each kind
///   only when present, and LF only alongside another kind.
fn line_terminator_suffix(data: &[u8]) -> &'static str {
    let (mut crlf, mut cr, mut lf) = (0usize, 0usize, 0usize);
    for (i, &b) in data.iter().enumerate() {
        match b {
            b'\r' if i + 1 < data.len() => {
                if data[i + 1] == b'\n' {
                    crlf += 1;
                } else {
                    cr += 1;
                }
            }
            b'\n' if i == 0 || data[i - 1] != b'\r' => lf += 1,
            _ => {}
        }
    }
    match (crlf > 0, cr > 0, lf > 0) {
        (false, false, false) => ", with no line terminators",
        (false, false, true) => "",
        (true, false, false) => ", with CRLF line terminators",
        (false, true, false) => ", with CR line terminators",
        (true, true, false) => ", with CRLF, CR line terminators",
        (true, false, true) => ", with CRLF, LF line terminators",
        (false, true, true) => ", with CR, LF line terminators",
        (true, true, true) => ", with CRLF, CR, LF line terminators",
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
            if (0x20..=0x7e).contains(&c)
                || matches!(c, b'\t' | b'\n' | b'\r' | b'\x0c' | b'\x0b' | b'\x08')
            {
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
        let seq_ok =
            len > 0 && i + len <= data.len() && (1..len).all(|k| (data[i + k] & 0xc0) == 0x80);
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

fn classify_content(data: &[u8], excl: &Exclusions, ctx: &Ctx) -> Classification {
    if data.is_empty() {
        return Classification::plain("empty", "inode/x-empty; charset=binary");
    }
    if !excl.soft {
        if let Some(mut c) = classify_by_magic(data) {
            if data.starts_with(b"%PDF-")
                && data.len() >= 8
                && data[5].is_ascii_digit()
                && data[6] == b'.'
                && data[7].is_ascii_digit()
            {
                c.description = tr!(
                    ctx,
                    "command.file.pdf_version",
                    "PDF document, version {version}",
                    version = String::from_utf8_lossy(&data[5..8])
                );
            }
            return c;
        }
    }
    // The oracle's verdict for any one-byte buffer: `a`, `\n` and `\r` alike.
    if data.len() == 1 {
        return Classification::plain(
            "very short file (no magic)",
            "application/octet-stream; charset=binary",
        );
    }
    if !excl.ascmagic {
        if let Some(c) = classify_by_shebang(data, excl.encoding) {
            return c;
        }
    }
    if !excl.text {
        if !excl.json {
            if let Some(json) = classify_json(data, excl.encoding) {
                return json;
            }
        }
        let mut text = classify_text(data);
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
        OutputMode::MimeType => c.mime.split(';').next().unwrap_or_default().to_owned(),
        OutputMode::MimeEncoding => mime_encoding_of(c.mime).to_string(),
        OutputMode::Extension => c.extension.to_string(),
        OutputMode::Apple => c.apple.to_string(),
    }
}

const LIMIT: usize = 7 * 1024 * 1024;

#[cfg(feature = "host-zlib")]
mod host {
    use super::{argopt, OutputMode};
    use std::ffi::{c_char, c_void, CStr, CString};

    unsafe extern "C" {
        fn winux_file_open(
            mode: u32,
            compression: u32,
            raw: bool,
            keep: bool,
            database: *const c_char,
            params: *const *const c_char,
            np: usize,
            excludes: *const *const c_char,
            ne: usize,
        ) -> *mut c_void;
        fn winux_file_inspect(handle: *mut c_void, data: *const u8, size: usize) -> *const c_char;
        fn winux_file_close(handle: *mut c_void);
    }

    pub(super) struct Engine(*mut c_void);
    impl Engine {
        pub(super) fn new(
            args: &argopt::Parsed,
            mode: OutputMode,
            contents: Option<bool>,
        ) -> Option<Self> {
            let database = CString::new(args.value_of("magic-file").unwrap_or("")).ok()?;
            let mut params = Vec::new();
            let mut excludes = Vec::new();
            for (key, value) in &args.values {
                let list = match key.as_str() {
                    "parameter" => &mut params,
                    "exclude" | "exclude-quiet" => &mut excludes,
                    _ => continue,
                };
                list.push(CString::new(value.as_str()).ok()?);
            }
            let pointers =
                |strings: &[CString]| strings.iter().map(|s| s.as_ptr()).collect::<Vec<_>>();
            let p = pointers(&params);
            let e = pointers(&excludes);
            let compression = match contents {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            };
            // SAFETY: the C++ constructor copies all options during this call.
            let handle = unsafe {
                winux_file_open(
                    mode as u32,
                    compression,
                    args.has("raw"),
                    args.has("keep-going"),
                    database.as_ptr(),
                    p.as_ptr(),
                    p.len(),
                    e.as_ptr(),
                    e.len(),
                )
            };
            if handle.is_null() {
                None
            } else {
                Some(Self(handle))
            }
        }
        pub(super) fn inspect(&self, data: &[u8]) -> Option<String> {
            // SAFETY: the host borrows the input only for this call. Copy
            // the returned string before reusing or dropping the engine.
            unsafe {
                let result = winux_file_inspect(self.0, data.as_ptr(), data.len());
                if result.is_null() {
                    return None;
                }
                Some(CStr::from_ptr(result).to_string_lossy().into_owned())
            }
        }
    }
    impl Drop for Engine {
        fn drop(&mut self) {
            // SAFETY: this non-cloneable owner releases its handle once.
            unsafe { winux_file_close(self.0) }
        }
    }
}

fn read_prefix(
    path: &std::path::Path,
    preserve: bool,
    limit: usize,
    data: &mut Vec<u8>,
) -> std::io::Result<()> {
    #[cfg(windows)]
    let file = if preserve {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        unsafe extern "system" {
            fn SetFileTime(
                file: *mut std::ffi::c_void,
                created: *const u32,
                accessed: *const u32,
                written: *const u32,
            ) -> i32;
        }
        let file = File::options()
            .read(true)
            .access_mode(0x80000000 | 0x100)
            .open(path)?;
        // SAFETY: the live handle has FILE_WRITE_ATTRIBUTES. The all-ones
        // FILETIME suppresses automatic access-time updates on this handle.
        let unchanged = [u32::MAX; 2];
        if unsafe {
            SetFileTime(
                file.as_raw_handle(),
                std::ptr::null(),
                unchanged.as_ptr(),
                std::ptr::null(),
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        file
    } else {
        File::open(path)?
    };
    #[cfg(not(windows))]
    let file = File::open(path)?;
    #[cfg(not(windows))]
    let atime = if preserve {
        Some(file.metadata()?.accessed()?)
    } else {
        None
    };
    (&file).take(limit as u64).read_to_end(data)?;
    #[cfg(not(windows))]
    if let Some(t) = atime {
        file.set_times(fs::FileTimes::new().set_accessed(t))?;
    }
    Ok(())
}

struct Probe<'a> {
    #[cfg(feature = "host-zlib")]
    engine: host::Engine,
    limit: usize,
    preserve: bool,
    special: bool,
    raw: bool,
    mode: OutputMode,
    deref: bool,
    excl: &'a Exclusions,
}

fn process_file(ctx: &Ctx, operand: &str, stdin: &mut dyn Read, probe: &Probe) -> String {
    let mode = probe.mode;
    let cannot_open = |e: &std::io::Error| {
        tr!(
            ctx,
            "command.file.detail.cannot_open",
            "cannot open `{path}' ({reason})",
            path = operand,
            reason = fsutil::gnu_open_reason(ctx, operand, e, false)
        )
    };
    let mut data = Vec::new();
    // Resolve standard input before DOS devices. CONIN$ would bypass
    // redirected input and the host's pipeline reader.
    if operand == "-"
        || (probe.special && winux_core::path::pseudo_device_std_fd(operand) == Some(0))
    {
        if stdin
            .take(probe.limit as u64)
            .read_to_end(&mut data)
            .is_err()
        {
            return render_mode(
                &Classification::plain("data", "application/octet-stream; charset=binary"),
                mode,
            );
        }
    } else if let Some(device) =
        winux_core::path::resolve_pseudo_device(operand).filter(|_| cfg!(windows) && probe.special)
    {
        // DOS devices such as NUL cannot be stat'ed like disk files.
        if let Err(e) = read_prefix(std::path::Path::new(device), false, probe.limit, &mut data) {
            return cannot_open(&e);
        }
    } else {
        let path = fsutil::resolve(ctx, operand);
        let meta = if probe.deref {
            fs::metadata(&path)
        } else {
            fs::symlink_metadata(&path)
        };
        let meta = match meta {
            Ok(m) => m,
            Err(e) => return cannot_open(&e),
        };
        if meta.file_type().is_symlink() {
            let desc = match fs::read_link(&path) {
                Ok(target) => tr!(
                    ctx,
                    "command.file.symlink_target",
                    "symbolic link to {target}",
                    target = if probe.raw {
                        target.to_string_lossy().into_owned()
                    } else {
                        target
                            .to_string_lossy()
                            .chars()
                            .map(|c| {
                                if c.is_ascii_control() {
                                    format!("\\{:03o}", c as u32)
                                } else {
                                    c.to_string()
                                }
                            })
                            .collect::<String>()
                    }
                ),
                Err(_) => "symbolic link".to_owned(),
            };
            return render_mode(
                &Classification::plain(desc, "inode/symlink; charset=binary"),
                mode,
            );
        }
        if meta.is_dir() {
            return render_mode(
                &Classification::plain("directory", "inode/directory; charset=binary"),
                mode,
            );
        }
        let api = crate::fs_win::api_path(ctx, operand);
        let fifo = crate::fs_win::is_winux_fifo_path(&api);
        if fifo && !probe.special {
            return render_mode(
                &Classification::plain("fifo (named pipe)", "inode/fifo; charset=binary"),
                mode,
            );
        }
        let read = if fifo {
            crate::fs_win::open_fifo_read(&api).and_then(|f| {
                f.take(probe.limit as u64)
                    .read_to_end(&mut data)
                    .map(|_| ())
            })
        } else {
            read_prefix(
                &path,
                probe.preserve && meta.is_file(),
                probe.limit,
                &mut data,
            )
        };
        if let Err(e) = read {
            return cannot_open(&e);
        }
    }
    #[cfg(feature = "host-zlib")]
    if let Some(answer) = probe.engine.inspect(&data) {
        return answer;
    }
    render_mode(&classify_content(&data, probe.excl, ctx), mode)
}

fn display_name(path: &str) -> &str {
    if path == "-" {
        "/dev/stdin"
    } else {
        path
    }
}

pub fn file_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("file", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        write!(io.stdout, "{}", i18n::text(ctx, "command.file.usage", HELP))?;
        return Ok(0);
    }
    if parsed.has("version") {
        writeln!(
            io.stdout,
            "file-5.45\n{}",
            i18n::text(
                ctx,
                "command.file.magic_source",
                "magic file from built-in database"
            )
        )?;
        return Ok(0);
    }
    if parsed.has("compile") {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.error.compile_unavailable",
                "file: [DIFFERS] --compile is not available on Windows: the magic database is built in"
            )
        )?;
        return Ok(1);
    }
    if parsed.has("list") {
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.header",
                "file: built-in magic table [DIFFERS: no external magic file on Windows]"
            )
        )?;
        // One literal call per row: the catalog extractor only sees keys
        // and fallbacks written as literals at the call site.
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.pdf",
                "0\tstring\t%PDF-\tPDF document"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.png",
                "0\tstring\t\\x89PNG\tPNG image data"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.jpeg",
                "0\tstring\t\\xff\\xd8\\xff\tJPEG image data"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.gif",
                "0\tstring\tGIF8\tGIF image data"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.zip",
                "0\tstring\tPK\\x03\\x04\tZip archive data"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.gzip",
                "0\tstring\t\\x1f\\x8b\tgzip compressed data"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.bmp",
                "0\tstring\tBM\tPC bitmap image data"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.elf",
                "0\tstring\t\\x7fELF\tELF executable"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.list.mz",
                "0\tstring\tMZ\tMS-DOS executable"
            )
        )?;
        return Ok(0);
    }

    let mut paths = Vec::new();
    if let Some(files_from) = parsed.value_of("files-from") {
        let resolved = fsutil::resolve(ctx, files_from);
        let Ok(content) = fs::read(&resolved) else {
            writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.file.error.cannot_open",
                    "file: cannot open '{file}': No such file or directory",
                    file = files_from
                )
            )?;
            return Ok(1);
        };
        for line in content.split(|&b| b == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if !line.is_empty() {
                paths.push(String::from_utf8(line.to_vec()));
            }
        }
    } else if parsed.positionals.is_empty() {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.usage_line",
                "Usage: file [OPTION...] [FILE]..."
            )
        )?;
        return Ok(1);
    } else {
        for pos in &parsed.positionals {
            let arg = pos.to_string_lossy().into_owned();
            if glob::contains_wildcard(&arg) {
                if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                    paths.extend(expanded.into_iter().map(Ok));
                    continue;
                }
            }
            paths.push(Ok(arg));
        }
    }

    let brief = parsed.has("brief");
    let mut deref = false;
    let mut contents_only = None;
    let mut zeros = 0;
    let separator = parsed.value_of("separator").unwrap_or(":");
    let debug = parsed.has("debug");

    let mut excl = Exclusions::default();
    for (key, val) in &parsed.values {
        if key == "exclude" || key == "exclude-quiet" {
            let quiet = key == "exclude-quiet";
            {
                let name = val.as_str();
                if known_test_name(name) {
                    apply_test_name(&mut excl, name);
                } else if !quiet {
                    writeln!(
                        io.stderr,
                        "{}",
                        tr!(
                            ctx,
                            "command.file.error.invalid_test",
                            "file: '{name}' is not a valid test",
                            name = name
                        )
                    )?;
                    writeln!(
                        io.stderr,
                        "{}",
                        i18n::text(
                            ctx,
                            "command.file.usage_line",
                            "Usage: file [OPTION...] [FILE]..."
                        )
                    )?;
                    return Ok(1);
                }
            }
        }
    }

    let mut mode = OutputMode::Description;
    for ev in &parsed.events {
        match ev.key.as_str() {
            "dereference" => deref = true,
            "no-dereference" => deref = false,
            "uncompress" => contents_only = Some(false),
            "uncompress-noreport" => contents_only = Some(true),
            "print0" => zeros += 1,
            "mime-type" => mode = OutputMode::MimeType,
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
            "{}",
            tr!(
                ctx,
                "command.file.checking.builtin_detection",
                "file: compiled with magic number detection based on file contents"
            )
        )?;
        writeln!(
            io.stdout,
            "{}",
            tr!(
                ctx,
                "command.file.checking.no_magic_format",
                "file: no magic file format on Windows"
            )
        )?;
        return Ok(0);
    }
    #[cfg(not(feature = "host-zlib"))]
    if parsed.has("magic-file") {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.error.magic_file_unsupported",
                "file: --magic-file is not supported on Windows"
            )
        )?;
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.error.builtin_only",
                "file: file type detection uses built-in content tests on Windows"
            )
        )?;
        return Ok(1);
    }

    if debug {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.file.debug.builtin_tests",
                "file: [debug] using built-in magic tests"
            )
        )?;
    }
    let mut limit = LIMIT;
    for (key, value) in &parsed.values {
        if key != "parameter" {
            continue;
        }
        let names = [
            "bytes",
            "elf_notes",
            "elf_phnum",
            "elf_shnum",
            "elf_shsize",
            "encoding",
            "indir",
            "name",
            "regex",
        ];
        let param = value.split_once('=').and_then(|(k, v)| {
            names
                .iter()
                .find(|name| name.starts_with(k))
                .map(|name| (*name, v))
        });
        match param {
            Some(("bytes", v)) => limit = v.parse::<usize>().unwrap_or(0).min(64 * 1024 * 1024),
            Some(_) => {}
            None => {
                writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.file.error.param",
                        "file: Unknown param {value}",
                        value = value
                    )
                )?;
                return Ok(1);
            }
        }
    }
    #[cfg(feature = "host-zlib")]
    let Some(engine) = host::Engine::new(&parsed, mode, contents_only) else {
        writeln!(
            io.stderr,
            "{}",
            i18n::text(
                ctx,
                "command.file.error.database",
                "file: cannot load magic database"
            )
        )?;
        return Ok(1);
    };
    let probe = Probe {
        #[cfg(feature = "host-zlib")]
        engine,
        limit,
        preserve: parsed.has("preserve-date"),
        special: parsed.has("special-files"),
        raw: parsed.has("raw"),
        mode,
        deref,
        excl: &excl,
    };
    let width = if brief || parsed.has("no-pad") {
        0
    } else {
        paths
            .iter()
            .filter_map(|p| p.as_ref().ok())
            .map(|p| display_name(p).len())
            .max()
            .unwrap_or(0)
    };
    let end = if zeros > 1 { '\0' } else { '\n' };
    for entry in &paths {
        if !brief {
            let shown;
            let name = match entry {
                Ok(path) => display_name(path),
                Err(e) => {
                    shown = String::from_utf8_lossy(e.as_bytes());
                    &shown
                }
            };
            write!(io.stdout, "{name}")?;
            if zeros > 0 {
                write!(io.stdout, "\0")?;
            }
            if zeros < 2 {
                write!(
                    io.stdout,
                    "{separator}{}",
                    " ".repeat(1 + width.saturating_sub(name.len()))
                )?;
            }
        }
        let path = match entry {
            Ok(path) => path,
            Err(e) => {
                // Display the malformed name, but never open its lossy spelling.
                let shown = String::from_utf8_lossy(e.as_bytes());
                let detail = tr!(
                    ctx,
                    "command.file.detail.cannot_open",
                    "cannot open `{path}' ({reason})",
                    path = shown,
                    reason = fsutil::reason(&std::io::Error::from(std::io::ErrorKind::InvalidData))
                );
                write!(io.stdout, "{detail}{end}")?;
                continue;
            }
        };
        if debug {
            writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.file.debug.classifying",
                    "file: [debug] classifying '{path}'",
                    path = path
                )
            )?;
        }
        let line = process_file(ctx, path, io.stdin, &probe);
        write!(io.stdout, "{line}{end}")?;
        if parsed.has("no-buffer") {
            io.stdout.flush()?;
        }
    }

    Ok(0)
}

#[cfg(test)]
mod tests;
