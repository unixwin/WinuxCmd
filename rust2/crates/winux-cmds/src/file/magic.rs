//! The built-in slice of the file 5.45 magic database (#1984).
//!
//! libmagic compiles thousands of rules from `magic/Magdir`; WinuxCmd has
//! no database on disk, so the formats met on a Windows desk are ported
//! here rule for rule from their Magdir source: images (images, jpeg,
//! msdos icons, riff), archives and compressors (archive, zip, compress),
//! executables (msdos PE/MZ, elf), documents (pdf, sql), Windows registry
//! text (windows), Unicode BOM files (unicode), and the interpreter, markup
//! and source-text rules (commands, varied.script, python, perl, ruby,
//! javascript, lua, tcl, sgml, make, c-lang). Each matcher returns what the
//! matched entries print in every output mode: the description and the
//! first `!:mime` / `!:ext` / `!:apple` annotation libmagic would emit.

/// What one match prints per output mode.
pub(super) struct Hit {
    pub desc: String,
    pub mime: Option<&'static str>,
    pub ext: Option<&'static str>,
    pub apple: Option<&'static str>,
}

impl Hit {
    fn new(desc: impl Into<String>) -> Self {
        Hit {
            desc: desc.into(),
            mime: None,
            ext: None,
            apple: None,
        }
    }
    fn mime(mut self, m: &'static str) -> Self {
        self.mime = Some(m);
        self
    }
    fn ext(mut self, e: &'static str) -> Self {
        self.ext = Some(e);
        self
    }
    fn apple(mut self, a: &'static str) -> Self {
        self.apple = Some(a);
        self
    }
}

/// The buffer under test plus the facts some rules consult.
pub(super) struct Probe<'a> {
    pub buf: &'a [u8],
    /// The last bytes of a regular file (negative offsets); `None` for
    /// pipes and decompressed data, where libmagic has no end buffer.
    pub tail: Option<&'a [u8]>,
    /// file_encoding() said text: `/b` string rules are skipped on text,
    /// `/t` ones on binary data.
    pub looks_text: bool,
    /// -r: print strings raw instead of `\ooo`-escaping them.
    pub raw: bool,
}

// ----------------------------------------------------------------------
// readers
// ----------------------------------------------------------------------

fn get(b: &[u8], o: usize, n: usize) -> Option<&[u8]> {
    b.get(o..o.checked_add(n)?)
}
fn u8at(b: &[u8], o: usize) -> Option<u8> {
    b.get(o).copied()
}
fn i8at(b: &[u8], o: usize) -> Option<i8> {
    u8at(b, o).map(|v| v as i8)
}
fn le16(b: &[u8], o: usize) -> Option<u16> {
    get(b, o, 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn be16(b: &[u8], o: usize) -> Option<u16> {
    get(b, o, 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}
fn le32(b: &[u8], o: usize) -> Option<u32> {
    get(b, o, 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn be32(b: &[u8], o: usize) -> Option<u32> {
    get(b, o, 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}
fn le64(b: &[u8], o: usize) -> Option<u64> {
    get(b, o, 8).map(|s| {
        let mut w = [0u8; 8];
        w.copy_from_slice(s);
        u64::from_le_bytes(w)
    })
}
fn at(b: &[u8], o: usize, pat: &[u8]) -> bool {
    get(b, o, pat.len()) == Some(pat)
}

/// Byte order for the rules used in both endiannesses (`use \^name`).
#[derive(Clone, Copy)]
struct En {
    big: bool,
}

impl En {
    fn u16(self, b: &[u8], o: usize) -> Option<u16> {
        if self.big {
            be16(b, o)
        } else {
            le16(b, o)
        }
    }
    fn u32(self, b: &[u8], o: usize) -> Option<u32> {
        if self.big {
            be32(b, o)
        } else {
            le32(b, o)
        }
    }
}

/// printf("%#x").
fn hash_x(v: u64) -> String {
    if v == 0 {
        "0".to_string()
    } else {
        format!("{v:#x}")
    }
}

/// file_printable(): `\ooo` for every byte isprint() rejects, unless raw.
fn printable(raw: bool, s: &[u8]) -> String {
    let mut out = String::new();
    for &c in s {
        if raw || (0x20..0x7f).contains(&c) {
            out.push(c as char);
        } else {
            out.push_str(&format!(
                "\\{:o}{:o}{:o}",
                (c >> 6) & 7,
                (c >> 3) & 7,
                c & 7
            ));
        }
    }
    out
}

/// A `string x` value: up to MAXstring-1 bytes, cut at NUL, then at CR/LF.
fn string_x(b: &[u8], o: usize) -> Option<&[u8]> {
    if o > b.len() {
        return None;
    }
    let s = &b[o..b.len().min(o + 127)];
    let s = &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())];
    Some(
        &s[..s
            .iter()
            .position(|&c| c == b'\r' || c == b'\n')
            .unwrap_or(s.len())],
    )
}

/// file_strtrim() for `string/T`.
fn trim_ws(s: &[u8]) -> &[u8] {
    let isspace = |c: &u8| matches!(*c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
    let start = s.iter().position(|c| !isspace(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|c| !isspace(c)).map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

// ----------------------------------------------------------------------
// binary tests (BINTEST)
// ----------------------------------------------------------------------

/// The binary-pattern pass of file_softmagic().
pub(super) fn binary(p: &Probe) -> Option<Hit> {
    let b = p.buf;
    jpeg(b, p.raw)
        .or_else(|| gif(b))
        .or_else(|| pdf(b))
        .or_else(|| png(b))
        .or_else(|| tiff(b, p.raw))
        .or_else(|| elf(b))
        .or_else(|| gzip(p))
        .or_else(|| zip(b))
        .or_else(|| compressors(b))
        .or_else(|| sqlite(b))
        .or_else(|| riff(b))
        .or_else(|| ico(b, p.raw))
        .or_else(|| bmp(b))
        .or_else(|| msdos(b))
        .or_else(|| registry(b))
        .or_else(|| svg(b))
        .or_else(|| unicode_bom(b))
        .or_else(|| perl(b))
        .or_else(|| binary_script(p))
}

/// The indirect/r re-entry: the binary pass over a sub-buffer.
fn indirect(b: &[u8], raw: bool) -> Option<String> {
    binary(&Probe {
        buf: b,
        tail: None,
        looks_text: false,
        raw,
    })
    .map(|h| h.desc)
}

fn png_ihdr(b: &[u8], o: usize, d: &mut String) {
    if let Some(w) = be32(b, o) {
        d.push_str(&format!(", {} x", w as i32));
    }
    if let Some(h) = be32(b, o + 4) {
        d.push_str(&format!(" {},", h as i32));
    }
    if let Some(bits) = u8at(b, o + 8) {
        d.push_str(&format!(" {bits}-bit"));
    }
    match u8at(b, o + 9) {
        Some(0) => d.push_str(" grayscale,"),
        Some(2) => d.push_str("/color RGB,"),
        Some(3) => d.push_str(" colormap,"),
        Some(4) => d.push_str(" gray+alpha,"),
        Some(6) => d.push_str("/color RGBA,"),
        _ => {}
    }
    match u8at(b, o + 12) {
        Some(0) => d.push_str(" non-interlaced"),
        Some(1) => d.push_str(" interlaced"),
        _ => {}
    }
}

fn png(b: &[u8]) -> Option<Hit> {
    if !b.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR") {
        return None;
    }
    let mut d = String::from("PNG image data");
    png_ihdr(b, 16, &mut d);
    Some(Hit::new(d).mime("image/png").ext("png"))
}

fn gif(b: &[u8]) -> Option<Hit> {
    if !b.starts_with(b"GIF8") {
        return None;
    }
    let mut d = String::from("GIF image data");
    if at(b, 4, b"7a") || at(b, 4, b"9a") {
        d.push_str(&format!(
            ", version 8{},",
            String::from_utf8_lossy(&b[4..6])
        ));
    }
    if let Some(w) = le16(b, 6).filter(|&w| w > 0) {
        d.push_str(&format!(" {w} x"));
    }
    if let Some(h) = le16(b, 8).filter(|&h| h > 0) {
        d.push_str(&format!(" {h}"));
    }
    Some(Hit::new(d).mime("image/gif").apple("8BIMGIFf").ext("gif"))
}

fn jpeg(b: &[u8], raw: bool) -> Option<Hit> {
    let v = be32(b, 0)?;
    let hit = if v == 0xffd8_fff7 {
        Hit::new("JPEG-LS image data").mime("image/jls").ext("jls")
    } else if v & 0xffff_ff00 == 0xffd8_ff00 {
        Hit::new("JPEG image data")
            .mime("image/jpeg")
            .apple("8BIMJPEG")
            .ext("jpeg/jpg/jpe/jfif")
    } else {
        return None;
    };
    let mut d = hit.desc.clone();
    if at(b, 6, b"JFIF") {
        d.push_str(", JFIF standard");
        if let Some(v) = i8at(b, 11) {
            d.push_str(&format!(" {v}."));
        }
        if let Some(v) = i8at(b, 12) {
            d.push_str(&format!("{v:02}"));
        }
        match i8at(b, 13) {
            Some(0) => d.push_str(", aspect ratio"),
            Some(1) => d.push_str(", resolution (DPI)"),
            Some(2) => d.push_str(", resolution (DPCM)"),
            _ => {}
        }
        if let Some(v) = be16(b, 14) {
            d.push_str(&format!(", density {}x", v as i16));
        }
        if let Some(v) = be16(b, 16) {
            d.push_str(&format!("{}", v as i16));
        }
        if let Some(v) = be16(b, 4) {
            d.push_str(&format!(", segment length {}", v as i16));
        }
        if let Some(t) = i8at(b, 18).filter(|&t| t != 0) {
            d.push_str(&format!(", thumbnail {t}x"));
            if let Some(v) = i8at(b, 19) {
                d.push_str(&format!("{v}"));
            }
        }
    }
    if at(b, 6, b"Exif") {
        d.push_str(", Exif standard: [");
        if let Some(sub) = b.get(12..) {
            if let Some(s) = indirect(sub, raw) {
                d.push_str(&s);
            }
        }
        if b.len() >= 12 {
            d.push(']');
        }
    }
    if let Some(len) = be16(b, 4) {
        jpeg_segment(b, len as usize + 4, 0, raw, &mut d);
    }
    Some(Hit { desc: d, ..hit })
}

/// The `jpeg_segment` walk (each `use` recurses before or after printing
/// exactly as the Magdir rule orders it).
fn jpeg_segment(b: &[u8], pos: usize, depth: u32, raw: bool, d: &mut String) {
    if depth >= 50 {
        return;
    }
    let Some(marker) = be16(b, pos) else {
        return;
    };
    let next = |b: &[u8]| be16(b, pos + 2).map(|l| pos + l as usize + 2);
    if marker == 0xfffe {
        if let Some(len) = be16(b, pos + 2) {
            let n = (len as usize).saturating_sub(2).min(127);
            let s = &b[(pos + 4).min(b.len())..(pos + 4 + n).min(b.len())];
            let s = &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())];
            let s = &s[..s
                .iter()
                .position(|&c| c == b'\r' || c == b'\n')
                .unwrap_or(s.len())];
            d.push_str(&format!(", comment: \"{}\"", printable(raw, s)));
        }
    }
    if let Some(kind) = match marker {
        0xffc0 => Some("baseline"),
        0xffc1 => Some("extended sequential"),
        0xffc2 => Some("progressive"),
        _ => None,
    } {
        if let Some(n) = next(b) {
            jpeg_segment(b, n, depth + 1, raw, d);
        }
        if let Some(v) = i8at(b, pos + 4) {
            d.push_str(&format!(", {kind}, precision {v}"));
        }
        if let Some(v) = be16(b, pos + 7) {
            d.push_str(&format!(", {}x", v as i16));
        }
        if let Some(v) = be16(b, pos + 5) {
            d.push_str(&format!("{}", v as i16));
        }
        if let Some(v) = i8at(b, pos + 9) {
            d.push_str(&format!(", components {v}"));
        }
    }
    if marker == 0xffc4 {
        if let Some(n) = next(b) {
            jpeg_segment(b, n, depth + 1, raw, d);
        }
    }
    if marker == 0xffe1 && at(b, pos + 4, b"Exif") {
        d.push_str(", Exif Standard: [");
        if let Some(sub) = b.get(pos + 10..) {
            if let Some(s) = indirect(sub, raw) {
                d.push_str(&s);
            }
        }
        if b.len() >= pos + 10 {
            d.push(']');
        }
    }
    if marker & 0xffe0 == 0xffe0 {
        if let Some(n) = next(b) {
            jpeg_segment(b, n, depth + 1, raw, d);
        }
    }
    if marker & 0xffd0 == 0xffd0 && marker & 0xffe0 != 0xffe0 {
        if let Some(n) = next(b) {
            jpeg_segment(b, n, depth + 1, raw, d);
        }
    }
}

fn tiff(b: &[u8], raw: bool) -> Option<Hit> {
    let (en, desc) = if b.starts_with(b"II\x2a\x00") {
        (En { big: false }, "TIFF image data, little-endian")
    } else if b.starts_with(b"MM\x00\x2a") {
        (En { big: true }, "TIFF image data, big-endian")
    } else if b.starts_with(b"II\x2b\x00") {
        return Some(Hit::new("Big TIFF image data, little-endian").mime("image/tiff"));
    } else if b.starts_with(b"MM\x00\x2b") {
        return Some(Hit::new("Big TIFF image data, big-endian").mime("image/tiff"));
    } else {
        return None;
    };
    let mut d = String::from(desc);
    if let Some(ifd) = en.u32(b, 4) {
        let ifd = ifd as usize;
        if let Some(n) = en.u16(b, ifd) {
            d.push_str(&format!(", direntries={n}"));
            tiff_entry(b, en, ifd + 2, 0, raw, &mut d);
        }
    }
    Some(Hit::new(d).mime("image/tiff").ext("tif/tiff"))
}

/// The images `tiff_entry` chain.
fn tiff_entry(b: &[u8], en: En, e: usize, depth: u32, raw: bool, d: &mut String) {
    if depth >= 50 {
        return;
    }
    let Some(tag) = en.u16(b, e) else {
        return;
    };
    let next = |d: &mut String| tiff_entry(b, en, e + 12, depth + 1, raw, d);
    let string_at = |d: &mut String, label: &str| {
        if let Some(off) = en.u32(b, e + 8) {
            if let Some(s) = string_x(b, off as usize) {
                d.push_str(&format!(", {label}={}", printable(raw, s)));
                return true;
            }
        }
        false
    };
    match tag {
        0xfe | 0x111 | 0x13e | 0x13f | 0x211 | 0x213 | 0x214 | 0x8769 => next(d),
        0x100 => {
            if en.u32(b, e + 4) == Some(1) {
                next(d);
                if let Some(v) = en.u16(b, e + 8) {
                    d.push_str(&format!(", width={v}"));
                }
            }
        }
        0x101 => {
            if en.u32(b, e + 4) == Some(1) {
                if let Some(v) = en.u16(b, e + 8) {
                    d.push_str(&format!(", height={v}"));
                }
                next(d);
            }
        }
        0x102 => {
            if let Some(v) = en.u16(b, e + 8) {
                d.push_str(&format!(", bps={v}"));
            }
            next(d);
        }
        0x103 => {
            if en.u32(b, e + 4) == Some(1) {
                d.push_str(", compression=");
                if let Some(v) = en.u16(b, e + 8) {
                    match v {
                        1 => d.push_str("none"),
                        2 => d.push_str("huffman"),
                        3 => d.push_str("bi-level group 3"),
                        4 => d.push_str("bi-level group 4"),
                        5 => d.push_str("LZW"),
                        6 => d.push_str("JPEG (old)"),
                        7 => d.push_str("JPEG"),
                        8 => d.push_str("deflate"),
                        9 => d.push_str("JBIG, ITU-T T.85"),
                        _ => d.push_str(&format!("(unknown {})", hash_x(v as u64))),
                    }
                }
                next(d);
            }
        }
        0x106 => {
            d.push_str(", PhotometricInterpretation=");
            if let Some(v) = en.u16(b, e + 8) {
                match v {
                    0 => d.push_str("WhiteIsZero"),
                    1 => d.push_str("BlackIsZero"),
                    2 => d.push_str("RGB"),
                    3 => d.push_str("RGB Palette"),
                    4 => d.push_str("Transparency Mask"),
                    5 => d.push_str("CMYK"),
                    6 => d.push_str("YCbCr"),
                    8 => d.push_str("CIELab"),
                    _ => d.push_str(&format!("(unknown={})", hash_x(v as u64))),
                }
            }
            next(d);
        }
        0x10a => {
            if en.u32(b, e + 4) == Some(1) {
                next(d);
            }
        }
        0x10d..=0x110 => {
            let label = match tag {
                0x10d => "name",
                0x10e => "description",
                0x10f => "manufacturer",
                _ => "model",
            };
            if string_at(d, label) {
                next(d);
            }
        }
        0x112 => {
            d.push_str(", orientation=");
            if let Some(v) = en.u16(b, e + 8) {
                match v {
                    1 => d.push_str("upper-left"),
                    3 => d.push_str("lower-right"),
                    6 => d.push_str("upper-right"),
                    8 => d.push_str("lower-left"),
                    9 => d.push_str("undefined"),
                    _ => d.push_str(&format!("[*{v}*]")),
                }
            }
            next(d);
        }
        0x11a | 0x11b => {
            if let Some(v) = en.u32(b, e + 8) {
                let label = if tag == 0x11a {
                    "xresolution"
                } else {
                    "yresolution"
                };
                d.push_str(&format!(", {label}={}", v as i32));
            }
            next(d);
        }
        0x128 => {
            if let Some(v) = en.u16(b, e + 8) {
                d.push_str(&format!(", resolutionunit={v}"));
            }
            next(d);
        }
        0x131 | 0x132 | 0x13c | 0x8298 => {
            let label = match tag {
                0x131 => "software",
                0x132 => "datetime",
                0x13c => "hostcomputer",
                _ => "copyright",
            };
            string_at(d, label);
            next(d);
        }
        0x8825 => {
            d.push_str(", GPS-Data");
            next(d);
        }
        _ => {}
    }
}

/// The images `bitmap-bmp` rule set behind `0 string BM`.
fn bmp(b: &[u8]) -> Option<Hit> {
    if !b.starts_with(b"BM") || matches!(be16(b, 2), Some(0xcb02) | Some(0xcb03)) {
        return None;
    }
    let size = le32(b, 14)?;
    let tail = |d: &mut String| {
        if let Some(h) = le16(b, 6).filter(|&h| h > 0) {
            d.push_str(&format!(", hotspot {h}x"));
            if let Some(v) = le16(b, 8) {
                d.push_str(&format!("{v}"));
            }
        }
    };
    let sizes = |d: &mut String| {
        if let Some(v) = le32(b, 2) {
            d.push_str(&format!(", cbSize {v}"));
        }
        if let Some(v) = le32(b, 10) {
            d.push_str(&format!(", bits offset {v}"));
        }
    };
    let hit = match size {
        12 => {
            let mut d = String::from("PC bitmap, OS/2 1.x format");
            if let Some(v) = le16(b, 18) {
                d.push_str(&format!(", {v} x"));
            }
            if let Some(v) = le16(b, 20) {
                d.push_str(&format!(" {v}"));
            }
            if let Some(v) = le16(b, 24) {
                d.push_str(&format!(" x {v}"));
            }
            tail(&mut d);
            sizes(&mut d);
            Hit::new(d).mime("image/bmp").ext("bmp")
        }
        48 | 24 => Hit::new(format!(
            "PC bitmap, OS/2 2.x format (DIB header size={size})"
        )),
        16 | 64 => {
            let mut d = if size == 16 {
                String::from("PC bitmap, OS/2 2.x format (DIB header size=16)")
            } else {
                String::from("PC bitmap, OS/2 2.x format")
            };
            if let Some(v) = le32(b, 18) {
                d.push_str(&format!(", {v} x"));
            }
            if let Some(v) = le32(b, 22) {
                d.push_str(&format!(" {v}"));
            }
            if let Some(v) = le16(b, 28).filter(|&v| v > 1) {
                d.push_str(&format!(" x {v}"));
            }
            tail(&mut d);
            if size == 64 {
                if let Some(v) = le16(b, 26).filter(|&v| v > 1) {
                    d.push_str(&format!(", {v} color planes"));
                }
            }
            sizes(&mut d);
            Hit::new(d).mime("image/bmp").apple("????BMPp").ext("bmp")
        }
        52 | 56 | 124 | 108 => {
            let mut d = String::from(match size {
                52 => "PC bitmap, Adobe Photoshop",
                56 => "PC bitmap, Adobe Photoshop with alpha channel mask",
                124 => "PC bitmap, Windows 98/2000 and newer format",
                _ => "PC bitmap, Windows 95/NT4 and newer format",
            });
            if let Some(v) = le32(b, 18) {
                d.push_str(&format!(", {} x", v as i32));
            }
            if let Some(v) = le32(b, 22) {
                d.push_str(&format!(" {} x", v as i32));
            }
            if let Some(v) = le16(b, 28) {
                d.push_str(&format!(" {v}"));
            }
            tail(&mut d);
            sizes(&mut d);
            let hit = Hit::new(d).mime("image/bmp").ext("bmp");
            if size <= 56 {
                hit.apple("????BMPp")
            } else {
                hit
            }
        }
        40 => {
            let mut d = String::from("PC bitmap, Windows 3.x format");
            if let Some(v) = le32(b, 18) {
                d.push_str(&format!(", {} x", v as i32));
            }
            if let Some(v) = le32(b, 22) {
                d.push_str(&format!(" {}", v as i32));
            }
            let mut ext = None;
            if let Some(q) = le64(b, 18) {
                d.push_str(" x");
                ext = Some(if q == 0x0000_0190_0000_0140 {
                    "bmp/sys"
                } else if le32(b, 30) == Some(2) {
                    "bmp/rle"
                } else if q & 0xffff_ffc0_ffff_ffc0 == 0 {
                    "bmp/ico"
                } else {
                    "bmp"
                });
            }
            if let Some(v) = le16(b, 28) {
                d.push_str(&format!(" {v}"));
            }
            if let Some(v) = le32(b, 30).filter(|&v| v > 0) {
                d.push_str(&format!(", {v} compression"));
            }
            if let Some(v) = le32(b, 34).filter(|&v| v > 0) {
                d.push_str(&format!(", image size {v}"));
            }
            if let Some(v) = le32(b, 38).filter(|&v| v > 0) {
                d.push_str(&format!(", resolution {} x", v as i32));
                if let Some(v) = le32(b, 42) {
                    d.push_str(&format!(" {} px/m", v as i32));
                }
            }
            if let Some(v) = le32(b, 50).filter(|&v| v > 0) {
                d.push_str(&format!(", {v} important colors"));
            }
            sizes(&mut d);
            let mut hit = Hit::new(d).mime("image/bmp").apple("????BMPp");
            hit.ext = ext;
            hit
        }
        _ => return None,
    };
    Some(hit)
}

/// msdos `cur-ico-dir` behind `0 belong 0x00000100` / `0x00000200`.
fn ico(b: &[u8], raw: bool) -> Option<Hit> {
    let kind = be32(b, 0)?;
    if (kind != 0x100 && kind != 0x200) || !matches!(u8at(b, 9), Some(0) | Some(0xff)) {
        return None;
    }
    let first = le32(b, 18)?;
    if first & 6 != 6 {
        return None;
    }
    le32(b, first as usize)?;
    let count = le16(b, 4);
    let mut d = String::from("MS Windows");
    let icons = |d: &mut String| {
        if let Some(n) = count {
            d.push_str(&format!(" - {n} icon"));
            if n > 1 {
                d.push('s');
            }
        }
    };
    let entry = |d: &mut String, e: usize| {
        match i8at(b, e) {
            Some(0) => d.push_str(", 256x"),
            Some(w) => d.push_str(&format!(", {w}x")),
            None => {}
        }
        match i8at(b, e + 1) {
            Some(0) => d.push_str("256"),
            Some(h) => d.push_str(&format!("{h}")),
            None => {}
        }
        if let Some(c) = u8at(b, e + 2).filter(|&c| c != 0) {
            d.push_str(&format!(", {c} colors"));
        }
        if let Some(img) = le32(b, e + 12) {
            let img = img as usize;
            if be32(b, img) == Some(0x8950_4e47) {
                if let Some(s) = b.get(img..).and_then(|sub| indirect(sub, raw)) {
                    d.push_str(" with ");
                    d.push_str(&s);
                }
            }
        }
    };
    if kind == 0x100 {
        d.push_str(" icon resource");
        icons(&mut d);
        let ico_entry = |d: &mut String, e: usize| {
            entry(d, e);
            if let Some(v) = le16(b, e + 4).filter(|&v| v > 1) {
                d.push_str(&format!(", {v} planes"));
            }
            if let Some(v) = le16(b, e + 6).filter(|&v| v > 1) {
                d.push_str(&format!(", {v} bits/pixel"));
            }
        };
        ico_entry(&mut d, 6);
        if count.is_some_and(|n| n > 1) {
            ico_entry(&mut d, 0x16);
        }
        Some(Hit::new(d).mime("image/vnd.microsoft.icon").ext("ico"))
    } else {
        d.push_str(" cursor resource");
        icons(&mut d);
        entry(&mut d, 6);
        if let Some(x) = le16(b, 10) {
            d.push_str(&format!(", hotspot @{}x", x as i16));
        }
        if let Some(y) = le16(b, 12) {
            d.push_str(&format!("{}", y as i16));
        }
        Some(Hit::new(d).mime("image/x-win-bitmap").ext("cur"))
    }
}

/// riff `riff-wave`: the fmt chunk's codec, channels and rate.
fn riff_wave(b: &[u8], f: usize, d: &mut String) {
    let codec = match le16(b, f) {
        Some(0x01) => Some("Microsoft PCM"),
        Some(0x02) => Some("Microsoft ADPCM"),
        Some(0x03) => Some("IEEE Float"),
        Some(0x06) => Some("ITU G.711 A-law"),
        Some(0x07) => Some("ITU G.711 mu-law"),
        Some(0x11) => Some("IMA ADPCM"),
        Some(0x31) => Some("GSM 6.10"),
        Some(0x55) => Some("MPEG Layer 3"),
        Some(0x2000) => Some("AC3 DVM"),
        Some(0x2001) => Some("DTS"),
        _ => None,
    };
    if let Some(c) = codec {
        d.push_str(&format!(", {c}"));
        if le16(b, f) == Some(1) {
            if let Some(bits) = le16(b, f + 14).map(|v| v as i16) {
                if bits > 0 && bits < 1024 {
                    d.push_str(&format!(", {bits} bit"));
                }
            }
        }
    }
    match le16(b, f + 2).map(|v| v as i16) {
        Some(1) => d.push_str(", mono"),
        Some(2) => d.push_str(", stereo"),
        Some(c) if c > 2 && c < 128 => d.push_str(&format!(", {c} channels")),
        _ => {}
    }
    if let Some(rate) = le32(b, f + 4).map(|v| v as i32) {
        if rate > 0 && rate < 1_000_000 {
            d.push_str(&format!(" {rate} Hz"));
        }
    }
}

/// riff `riff-walk`: skip LIST/DISP/bext/Fake/fact chunks to `fmt ` (and
/// the VP8 bitstream header of WebP).
fn riff_walk(b: &[u8], mut pos: usize, d: &mut String) {
    for _ in 0..50 {
        if at(b, pos, b"fmt ") {
            if le32(b, pos + 4).is_some_and(|l| (l as i32) > 15) {
                riff_wave(b, pos + 8, d);
            }
            return;
        }
        if at(b, pos, b"VP8") {
            if u8at(b, pos + 11) == Some(0x9d)
                && u8at(b, pos + 12) == Some(0x01)
                && u8at(b, pos + 13) == Some(0x2a)
            {
                d.push_str(", VP8 encoding");
                // the rule reads the width word for both scaling fields
                // and its high byte for the colour/clamping bits
                if let Some(w) = le16(b, pos + 14) {
                    d.push_str(&format!(", {}", w & 0x3fff));
                }
                if let Some(h) = le16(b, pos + 16) {
                    d.push_str(&format!("x{}, Scaling:", h & 0x3fff));
                }
                if le16(b, pos + 14).is_some_and(|w| w & 0xc000 == 0) {
                    d.push_str(" [none]x[none]");
                }
                if let Some(f) = u8at(b, pos + 15) {
                    d.push_str(if f & 0x80 == 0 {
                        ", YUV color"
                    } else {
                        ", bad color specification"
                    });
                    d.push_str(if f & 0x40 != 0 {
                        ", no clamping required"
                    } else {
                        ", decoders should clamp"
                    });
                }
            }
            return;
        }
        let skip = [&b"LIST"[..], b"DISP", b"bext", b"Fake", b"fact"]
            .iter()
            .any(|tag| at(b, pos, tag));
        match (skip, le32(b, pos + 4)) {
            (true, Some(len)) => pos = pos + 8 + len as usize,
            _ => return,
        }
    }
}

/// riff: WAVE, WebP and AVI behind `RIFF (little-endian) data`.
fn riff(b: &[u8]) -> Option<Hit> {
    if !b.starts_with(b"RIFF") {
        return None;
    }
    let mut d = String::from("RIFF (little-endian) data");
    if at(b, 8, b"WAVE") {
        d.push_str(", WAVE audio");
        if u8at(b, 12).is_some_and(|c| c != 0) {
            riff_walk(b, 12, &mut d);
        }
        return Some(Hit::new(d).mime("audio/x-wav").ext("wav/wave"));
    }
    if at(b, 8, b"WEBP") {
        d.push_str(", Web/P image");
        riff_walk(b, 12, &mut d);
        return Some(Hit::new(d).mime("image/webp").ext("webp"));
    }
    if at(b, 8, b"AVI ") {
        d.push_str(", AVI");
        return Some(Hit::new(d).mime("video/x-msvideo").ext("avi"));
    }
    Some(Hit::new(d))
}

fn pdf(b: &[u8]) -> Option<Hit> {
    let (desc, vo) = if b.starts_with(b"%PDF-") {
        ("PDF document", 5)
    } else if b.starts_with(b"\n%PDF-") {
        ("PDF document", 6)
    } else if b.starts_with(b"\xef\xbb\xbf%PDF-") {
        ("PDF document (UTF-8)", 6)
    } else if b.starts_with(b"%FDF-") {
        let mut d = String::from("FDF document");
        if let Some(c) = u8at(b, 5) {
            d.push_str(&format!(", version {}", c as char));
        }
        if let Some(c) = u8at(b, 7) {
            d.push_str(&format!(".{}", c as char));
        }
        return Some(Hit::new(d).mime("application/vnd.fdf").ext("pdf"));
    } else {
        return None;
    };
    let mut d = String::from(desc);
    if let Some(c) = u8at(b, vo) {
        d.push_str(&format!(", version {}", c as char));
    }
    if let Some(c) = u8at(b, vo + 2) {
        d.push_str(&format!(".{}", c as char));
    }
    // `use pdf`: search/100 /Count then the digits after it
    let window = &b[8.min(b.len())..b.len().min(8 + 100 + 6)];
    if let Some(i) = find(window, b"/Count") {
        let from = 8 + i + 6;
        let rest = &b[from..b.len().min(from + 8192)];
        if let Some(s) = rest.iter().position(|c| c.is_ascii_digit()) {
            let n = rest[s..].iter().take_while(|c| c.is_ascii_digit()).count();
            d.push_str(&format!(
                ", {} page(s)",
                String::from_utf8_lossy(&rest[s..s + n])
            ));
        }
    }
    let window = &b[8.min(b.len())..b.len().min(8 + 512 + 19)];
    if find(window, b"/Filter/FlateDecode/").is_some() {
        d.push_str(" (zip deflate encoded)");
    }
    Some(Hit::new(d).mime("application/pdf").ext("pdf"))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

fn gzip(p: &Probe) -> Option<Hit> {
    let b = p.buf;
    if !b.starts_with(b"\x1f\x8b") {
        return None;
    }
    if b.len() < 10 {
        // the `>>10 default` branch needs offset 10 in the buffer
        return Some(Hit::new("gzip compressed data").mime("application/gzip"));
    }
    let flg = u8at(b, 3);
    let mut d;
    let ext;
    match flg.map(|f| f & 0x18) {
        Some(0) => {
            if at(b, 10, b"MCD") {
                return Some(Hit::new("Monu-Cad Drawing, Component or Font").ext("mcc/mcd/fnt"));
            }
            if at(b, 10, b"GXD") {
                let mut d = String::from("General CADD, Drawing or Component");
                if at(b, 13, b"09") {
                    d.push_str(", version 9");
                }
                return Some(Hit::new(d).ext("gxc/gxd"));
            }
            d = String::from("gzip compressed data");
            ext = "gz/tgz/tpz/ipk/vbox-extpack/svgz/blend/dia/gnucash/rdata/xoj";
        }
        Some(_) => {
            d = String::from("gzip compressed data");
            ext = "gz/tgz/tpz/zabw/svgz/adz/kmy/xcfgz";
        }
        None => return Some(Hit::new("gzip compressed data")),
    }
    gzip_info(b, p.raw, &mut d);
    if let Some(t) = p.tail.filter(|t| t.len() >= 4) {
        let n = t.len();
        let size = u32::from_le_bytes([t[n - 4], t[n - 3], t[n - 2], t[n - 1]]);
        d.push_str(&format!(", original size modulo 2^32 {size}"));
    }
    let mut hit = Hit::new(d).mime("application/gzip");
    // the no-name rule carries its !:ext on the size line (end buffer)
    if flg.map(|f| f & 0x18) != Some(0) || p.tail.is_some() {
        hit.ext = Some(ext);
    }
    Some(hit)
}

/// compress `gzip-info`.
fn gzip_info(b: &[u8], raw: bool, d: &mut String) {
    match u8at(b, 2) {
        Some(m) if m < 8 => d.push_str(", reserved method"),
        Some(m) if m > 8 => d.push_str(", unknown method"),
        _ => {}
    }
    if let Some(f) = u8at(b, 3) {
        if f & 0x01 != 0 {
            d.push_str(", ASCII");
        }
        if f & 0x02 != 0 {
            d.push_str(", has CRC");
        }
        if f & 0x04 != 0 {
            d.push_str(", extra field");
        }
        if f & 0x0c == 0x08 {
            if let Some(s) = string_x(b, 10) {
                d.push_str(&format!(", was \"{}\"", printable(raw, s)));
            }
        }
        if f & 0x10 != 0 {
            d.push_str(", has comment");
        }
        if f & 0x20 != 0 {
            d.push_str(", encrypted");
        }
    }
    if let Some(t) = le32(b, 4).filter(|&t| t as i32 > 0) {
        d.push_str(&format!(", last modified: {}", asctime_utc(t as i64)));
    }
    match u8at(b, 8) {
        Some(2) => d.push_str(", max compression"),
        Some(4) => d.push_str(", max speed"),
        _ => {}
    }
    const OS: [&str; 14] = [
        "FAT filesystem (MS-DOS, OS/2, NT)",
        "Amiga",
        "VMS",
        "Unix",
        "VM/CMS",
        "Atari",
        "HPFS filesystem (OS/2, NT)",
        "MacOS",
        "Z-System",
        "CP/M",
        "TOPS/20",
        "NTFS filesystem (NT)",
        "QDOS",
        "Acorn RISCOS",
    ];
    if let Some(os) = u8at(b, 9).and_then(|o| OS.get(o as usize)) {
        d.push_str(&format!(", from {os}"));
    }
}

/// asctime(gmtime(t)) without the newline (file_fmtdatetime, UTC).
pub(super) fn asctime_utc(t: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let wday = DAYS[days.rem_euclid(7) as usize];
    // civil_from_days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{wday} {} {day:2} {:02}:{:02}:{:02} {year}",
        MONTHS[(month - 1) as usize],
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

fn zip_compression(m: u16) -> String {
    match m {
        0 => "store".into(),
        1 => "Shrinking".into(),
        6 => "Imploding".into(),
        7 => "Tokenizing".into(),
        8 => "deflate".into(),
        9 => "deflate64".into(),
        10 => "Library imploding".into(),
        12 => "bzip2".into(),
        14 => "lzma".into(),
        16 => "CMPSC (IBM z/OS)".into(),
        18 => "IBM TERSE".into(),
        19 => "IBM LZ77 (z/Architecture)".into(),
        20 => "Zstd (deprecated)".into(),
        93 => "Zstd".into(),
        94 => "MP3".into(),
        95 => "xz".into(),
        96 => "Jpeg".into(),
        97 => "WavPack".into(),
        98 => "PPMd".into(),
        99 => "AES Encrypted".into(),
        _ => format!("[{}]", hash_x(m as u64)),
    }
}

fn zip(b: &[u8]) -> Option<Hit> {
    if b.starts_with(b"PK\x07\x08PK\x03\x04") {
        return Some(
            Hit::new("Zip multi-volume archive data, at least PKZIP v2.50 to extract")
                .mime("application/zip")
                .ext("zip/cbz"),
        );
    }
    if b.starts_with(b"PK\x05\x06") {
        return Some(
            Hit::new("Zip archive data (empty)")
                .mime("application/zip")
                .ext("zip/cbz"),
        );
    }
    if !b.starts_with(b"PK\x03\x04") {
        return None;
    }
    let name_len = le16(b, 26)? as usize;
    if le16(b, name_len + 30) == Some(0xcafe) {
        return Some(
            Hit::new("Java archive data (JAR)")
                .mime("application/java-archive")
                .ext("jar"),
        );
    }
    le16(b, name_len + 30)?;
    // `>>30 search/100/b !application/epub+zip`: mget() refuses the search
    // unless the whole pattern fits after offset 30 (OFFSET_OOB)
    if b.len() < 30 + 20 {
        return None;
    }
    let epub = b
        .get(30..b.len().min(30 + 100 + 20))
        .is_some_and(|w| find(w, b"application/epub+zip").is_some());
    if epub || at(b, 26, b"\x08\0\0\0mimetype") {
        return None;
    }
    let mut d = String::from("Zip archive data");
    if let Some(v) = u8at(b, 4) {
        d.push_str(&format!(", at least v{}.{} to extract", v / 10, v % 10));
    }
    if let Some(m) = le16(b, 8) {
        d.push_str(&format!(", compression method={}", zip_compression(m)));
    }
    if at(b, 0x161, b"WINZIP") {
        d.push_str(", WinZIP self-extracting");
    }
    Some(Hit::new(d).mime("application/zip"))
}

fn compressors(b: &[u8]) -> Option<Hit> {
    if b.starts_with(b"BZh") {
        let mut d = String::from("bzip2 compressed data");
        if let Some(c) = u8at(b, 3).filter(|&c| (c as i8) > 47) {
            d.push_str(&format!(", block size = {}00k", c as char));
        }
        return Some(Hit::new(d).mime("application/x-bzip2").ext("bz2"));
    }
    if b.starts_with(b"\xfd7zXZ\x00") {
        let mut d = String::from("XZ compressed data, checksum");
        match u8at(b, 7).map(|c| c & 0xf) {
            Some(0x0) => d.push_str(" NONE"),
            Some(0x1) => d.push_str(" CRC32"),
            Some(0x4) => d.push_str(" CRC64"),
            Some(0xa) => d.push_str(" SHA-256"),
            _ => {}
        }
        return Some(Hit::new(d).mime("application/x-xz").ext("xz"));
    }
    if b.starts_with(b"7z\xbc\xaf\x27\x1c") {
        let mut d = String::from("7-zip archive data,");
        if let Some(v) = i8at(b, 6) {
            d.push_str(&format!(" version {v}"));
        }
        if let Some(v) = i8at(b, 7) {
            d.push_str(&format!(".{v}"));
        }
        return Some(
            Hit::new(d)
                .mime("application/x-7z-compressed")
                .ext("7z/cb7"),
        );
    }
    if b.starts_with(b"Rar!\x1a\x07\x01\x00") {
        return Some(
            Hit::new("RAR archive data, v5")
                .mime("application/x-rar")
                .ext("rar"),
        );
    }
    if b.starts_with(b"Rar!\x1a\x07\x00") {
        let mut d = String::from("RAR archive data");
        if u8at(b, 9) == Some(0x73) {
            if let Some(f) = le16(b, 10).filter(|&f| f & 0x1ff > 0) {
                d.push_str(", flags:");
                for (bit, name) in [
                    (0x01, "ArchiveVolume"),
                    (0x02, "Commented"),
                    (0x04, "Locked"),
                    (0x10, "NewVolumeNaming"),
                    (0x08, "Solid"),
                    (0x20, "Authenticated"),
                    (0x40, "RecoveryRecordPresent"),
                    (0x80, "EncryptedBlockHeader"),
                    (0x100, "FirstVolume"),
                ] {
                    if f & bit != 0 {
                        d.push(' ');
                        d.push_str(name);
                    }
                }
            }
        }
        return Some(Hit::new(d).mime("application/x-rar").ext("rar/cbr"));
    }
    if b.starts_with(b"\x1f\x9d") {
        let mut d = String::from("compress'd data");
        if let Some(f) = u8at(b, 2) {
            if f & 0x80 != 0 {
                d.push_str(" block compressed");
            }
            d.push_str(&format!(" {} bits", f & 0x1f));
        }
        return Some(
            Hit::new(d)
                .mime("application/x-compress")
                .apple("LZIVZIVU")
                .ext("Z"),
        );
    }
    match le32(b, 0) {
        Some(0x184d_2204) => {
            return Some(
                Hit::new("LZ4 compressed data (v1.4+)")
                    .mime("application/x-lz4")
                    .ext("lz4"),
            )
        }
        Some(0xfd2f_b528) => {
            let mut d = String::from("Zstandard compressed data (v0.8+), Dictionary ID: ");
            let fhd = u8at(b, 4).unwrap_or(0);
            let id = match fhd & 3 {
                1 => u8at(b, 5).map(u32::from),
                2 => le16(b, 5).map(u32::from),
                3 => le32(b, 5),
                _ => Some(0),
            };
            match id {
                Some(0) | None => d.push_str("None"),
                Some(v) => d.push_str(&v.to_string()),
            }
            return Some(Hit::new(d).mime("application/zstd").ext("zst"));
        }
        _ => {}
    }
    if b.starts_with(b"LZIP") {
        let mut d = String::from("lzip compressed data");
        if let Some(v) = i8at(b, 4) {
            d.push_str(&format!(", version: {v}"));
        }
        return Some(Hit::new(d).mime("application/x-lzip").ext("lz"));
    }
    None
}

fn sqlite(b: &[u8]) -> Option<Hit> {
    if !b.starts_with(b"SQLite format 3\0") || !be16(b, 16).is_some_and(|v| v > 0) {
        return None;
    }
    let mut d = String::from("SQLite 3.x");
    let maple = be32(b, 68) == Some(0x5cde_09ef);
    d.push_str(" database");
    let ext = if maple {
        "maple"
    } else {
        "sqlite/sqlite3/db/db3/dbe/sdb/help"
    };
    let app = be32(b, 68);
    if be32(b, 60) == Some(0x5f4d_544e) {
        d.push_str(" (Monotone source repository)");
    } else if be32(b, 60).is_some() {
        match app {
            Some(0x0f05_5112) => d.push_str(" (Fossil checkout)"),
            Some(0x0f05_5113) => d.push_str(" (Fossil global configuration)"),
            Some(0x0f05_5111) => d.push_str(" (Fossil repository)"),
            Some(0x4265_4462) => d.push_str(" (Bentley Systems BeSQLite Database)"),
            Some(0x4265_4c6e) => d.push_str(" (Bentley Systems Localization File)"),
            Some(0x4750_4b47) => d.push_str(" (OGC GeoPackage file)"),
            Some(0x4750_3130) => d.push_str(" (OGC GeoPackage version 1.0 file)"),
            Some(0x4573_7269) => d.push_str(" (Esri Spatially-Enabled Database)"),
            Some(0x4d50_4258) => d.push_str(" (MBTiles tileset)"),
            Some(0x5cde_09ef) => d.push_str(" (Maple Workbook)"),
            Some(v) if v != 0 => d.push_str(&format!(", application id {v}")),
            _ => {}
        }
    }
    if let Some(v) = be32(b, 60).filter(|&v| v != 0) {
        d.push_str(&format!(", user version {}", v as i32));
    }
    if let Some(v) = be32(b, 96) {
        d.push_str(&format!(", last written using SQLite version {}", v as i32));
    }
    if let Some(v) = be16(b, 16).filter(|&v| v != 4096) {
        d.push_str(&format!(", page size {v}"));
    }
    for (o, def, label) in [
        (18usize, 1u8, "writer version"),
        (19, 1, "read version"),
        (20, 0, "unused bytes"),
        (21, 64, "maximum payload"),
        (22, 32, "minimum payload"),
        (23, 32, "leaf payload"),
    ] {
        if let Some(v) = u8at(b, o).filter(|&v| v != def) {
            d.push_str(&format!(", {label} {v}"));
        }
    }
    if let Some(v) = be32(b, 24) {
        d.push_str(&format!(", file counter {v}"));
    }
    if let Some(v) = be32(b, 28) {
        d.push_str(&format!(", database pages {v}"));
    }
    if let Some(v) = be32(b, 32).filter(|&v| v != 0) {
        d.push_str(&format!(", 1st free page {v}"));
    }
    if let Some(v) = be32(b, 36).filter(|&v| v != 0) {
        d.push_str(&format!(", free pages {v}"));
    }
    if let Some(v) = be32(b, 40) {
        d.push_str(&format!(", cookie {}", hash_x(v as u64)));
    }
    if let Some(v) = be32(b, 44) {
        d.push_str(&format!(", schema {v}"));
    }
    match be32(b, 56) {
        Some(1) => d.push_str(", UTF-8"),
        Some(2) => d.push_str(", UTF-16 little endian"),
        Some(3) => d.push_str(", UTF-16 big endian"),
        Some(v) => d.push_str(&format!(", unknown {v} encoding")),
        None => {}
    }
    if let Some(v) = be32(b, 92) {
        d.push_str(&format!(", version-valid-for {v}"));
    }
    Some(Hit::new(d).mime("application/vnd.sqlite3").ext(ext))
}

const ELF_MACHINES: &[(u16, &str)] = &[
    (0, "no machine,"),
    (1, "AT&T WE32100,"),
    (2, "SPARC,"),
    (3, "Intel 80386,"),
    (4, "Motorola m68k,"),
    (5, "Motorola m88k,"),
    (6, "Intel 80486,"),
    (7, "Intel 80860,"),
    (8, "MIPS,"),
    (9, "Amdahl,"),
    (10, "MIPS (deprecated),"),
    (11, "RS6000,"),
    (15, "PA-RISC,"),
    (16, "nCUBE,"),
    (17, "Fujitsu VPP500,"),
    (18, "SPARC32PLUS,"),
    (19, "Intel 80960,"),
    (20, "PowerPC or cisco 4500,"),
    (21, "64-bit PowerPC or cisco 7500,"),
    (22, "IBM S/390,"),
    (23, "Cell SPU,"),
    (24, "cisco SVIP,"),
    (25, "cisco 7200,"),
    (36, "NEC V800 or cisco 12000,"),
    (37, "Fujitsu FR20,"),
    (38, "TRW RH-32,"),
    (39, "Motorola RCE,"),
    (40, "ARM,"),
    (41, "Alpha,"),
    (42, "Renesas SH,"),
    (43, "SPARC V9,"),
    (44, "Siemens Tricore Embedded Processor,"),
    (45, "Argonaut RISC Core, Argonaut Technologies Inc.,"),
    (46, "Renesas H8/300,"),
    (47, "Renesas H8/300H,"),
    (48, "Renesas H8S,"),
    (49, "Renesas H8/500,"),
    (50, "IA-64,"),
    (51, "Stanford MIPS-X,"),
    (52, "Motorola Coldfire,"),
    (53, "Motorola M68HC12,"),
    (54, "Fujitsu MMA,"),
    (55, "Siemens PCP,"),
    (56, "Sony nCPU,"),
    (57, "Denso NDR1,"),
    (58, "Start*Core,"),
    (59, "Toyota ME16,"),
    (60, "ST100,"),
    (61, "Tinyj emb.,"),
    (62, "x86-64,"),
    (63, "Sony DSP,"),
    (64, "DEC PDP-10,"),
    (65, "DEC PDP-11,"),
    (66, "FX66,"),
    (67, "ST9+ 8/16 bit,"),
    (68, "ST7 8 bit,"),
    (69, "MC68HC16,"),
    (70, "MC68HC11,"),
    (71, "MC68HC08,"),
    (72, "MC68HC05,"),
    (73, "SGI SVx or Cray NV1,"),
    (74, "ST19 8 bit,"),
    (75, "Digital VAX,"),
    (76, "Axis cris,"),
    (77, "Infineon 32-bit embedded,"),
    (78, "Element 14 64-bit DSP,"),
    (79, "LSI Logic 16-bit DSP,"),
    (80, "MMIX,"),
    (81, "Harvard machine-independent,"),
    (82, "SiTera Prism,"),
    (83, "Atmel AVR 8-bit,"),
    (84, "Fujitsu FR30,"),
    (85, "Mitsubishi D10V,"),
    (86, "Mitsubishi D30V,"),
    (87, "NEC v850,"),
    (88, "Renesas M32R,"),
    (89, "Matsushita MN10300,"),
    (90, "Matsushita MN10200,"),
    (91, "picoJava,"),
    (92, "OpenRISC,"),
    (93, "Synopsys ARCompact ARC700 cores,"),
    (94, "Tensilica Xtensa,"),
    (95, "Alphamosaic VideoCore,"),
    (96, "Thompson Multimedia,"),
    (97, "NatSemi 32k,"),
    (98, "Tenor Network TPC,"),
    (99, "Trebia SNP 1000,"),
    (100, "STMicroelectronics ST200,"),
    (101, "Ubicom IP2022,"),
    (102, "MAX Processor,"),
    (103, "NatSemi CompactRISC,"),
    (104, "Fujitsu F2MC16,"),
    (105, "TI msp430,"),
    (106, "Analog Devices Blackfin,"),
    (107, "S1C33 Family of Seiko Epson,"),
    (108, "Sharp embedded,"),
    (109, "Arca RISC,"),
    (110, "PKU-Unity Ltd.,"),
    (111, "eXcess: 16/32/64-bit,"),
    (112, "Icera Deep Execution Processor,"),
    (113, "Altera Nios II,"),
    (114, "NatSemi CRX,"),
    (115, "Motorola XGATE,"),
    (116, "Infineon C16x/XC16x,"),
    (117, "Renesas M16C series,"),
    (118, "Microchip dsPIC30F,"),
    (119, "Freescale RISC core,"),
    (120, "Renesas M32C series,"),
    (131, "Altium TSK3000 core,"),
    (132, "Freescale RS08,"),
    (134, "Cyan Technology eCOG2,"),
    (135, "Sunplus S+core7 RISC,"),
    (136, "New Japan Radio (NJR) 24-bit DSP,"),
    (137, "Broadcom VideoCore III,"),
    (138, "LatticeMico32,"),
    (139, "Seiko Epson C17 family,"),
    (140, "TI TMS320C6000 DSP family,"),
    (141, "TI TMS320C2000 DSP family,"),
    (142, "TI TMS320C55x DSP family,"),
    (144, "TI Programmable Realtime Unit"),
    (160, "STMicroelectronics 64bit VLIW DSP,"),
    (161, "Cypress M8C,"),
    (162, "Renesas R32C series,"),
    (163, "NXP TriMedia family,"),
    (164, "QUALCOMM DSP6,"),
    (165, "Intel 8051 and variants,"),
    (166, "STMicroelectronics STxP7x family,"),
    (167, "Andes embedded RISC,"),
    (168, "Cyan eCOG1X family,"),
    (169, "Dallas MAXQ30,"),
    (170, "New Japan Radio (NJR) 16-bit DSP,"),
    (171, "M2000 Reconfigurable RISC,"),
    (172, "Cray NV2 vector architecture,"),
    (173, "Renesas RX family,"),
    (174, "META,"),
    (175, "MCST Elbrus,"),
    (176, "Cyan Technology eCOG16 family,"),
    (177, "NatSemi CompactRISC,"),
    (178, "Freescale Extended Time Processing Unit,"),
    (179, "Infineon SLE9X,"),
    (180, "Intel L1OM,"),
    (181, "Intel K1OM,"),
    (183, "ARM aarch64,"),
    (185, "Atmel 32-bit family,"),
    (186, "STMicroeletronics STM8 8-bit,"),
    (187, "Tilera TILE64,"),
    (188, "Tilera TILEPro,"),
    (189, "Xilinx MicroBlaze 32-bit RISC,"),
    (190, "NVIDIA CUDA architecture,"),
    (191, "Tilera TILE-Gx,"),
    (195, "Synopsys ARCv2/HS3x/HS4x cores,"),
    (197, "Renesas RL78 family,"),
    (199, "Renesas 78K0R,"),
    (200, "Freescale 56800EX,"),
    (201, "Beyond BA1,"),
    (202, "Beyond BA2,"),
    (203, "XMOS xCORE,"),
    (204, "Microchip 8-bit PIC(r),"),
    (210, "KM211 KM32,"),
    (211, "KM211 KMX32,"),
    (212, "KM211 KMX16,"),
    (213, "KM211 KMX8,"),
    (214, "KM211 KVARC,"),
    (215, "Paneve CDP,"),
    (216, "Cognitive Smart Memory,"),
    (217, "iCelero CoolEngine,"),
    (218, "Nanoradio Optimized RISC,"),
    (219, "CSR Kalimba architecture family"),
    (220, "Zilog Z80"),
    (221, "Controls and Data Services VISIUMcore processor"),
    (
        222,
        "FTDI Chip FT32 high performance 32-bit RISC architecture",
    ),
    (223, "Moxie processor family"),
    (224, "AMD GPU architecture"),
    (243, "UCB RISC-V,"),
    (244, "Lanai 32-bit processor,"),
    (245, "CEVA Processor Architecture Family,"),
    (246, "CEVA X2 Processor Family,"),
    (247, "eBPF,"),
    (248, "Graphcore Intelligent Processing Unit,"),
    (249, "Imagination Technologies,"),
    (250, "Netronome Flow Processor,"),
    (251, "NEC Vector Engine,"),
    (252, "C-SKY processor family,"),
    (253, "Synopsys ARCv3 64-bit ISA/HS6x cores,"),
    (254, "MOS Technology MCS 6502 processor,"),
    (255, "Synopsys ARCv3 32-bit,"),
    (256, "Kalray VLIW core of the MPPA family,"),
    (257, "WDC 65816/65C816,"),
    (258, "LoongArch,"),
    (259, "ChipON KungFu32,"),
    (0x1057, "AVR (unofficial),"),
    (0x1059, "MSP430 (unofficial),"),
    (0x1223, "Adapteva Epiphany (unofficial),"),
    (0x2530, "Morpho MT (unofficial),"),
    (0x3330, "FR30 (unofficial),"),
    (0x3426, "OpenRISC (obsolete),"),
    (0x4688, "Infineon C166 (unofficial),"),
    (0x5441, "Cygnus FRV (unofficial),"),
    (0x5aa5, "DLX (unofficial),"),
    (0x7650, "Cygnus D10V (unofficial),"),
    (0x7676, "Cygnus D30V (unofficial),"),
    (0x8217, "Ubicom IP2xxx (unofficial),"),
    (0x8472, "OpenRISC (obsolete),"),
    (0x9025, "Cygnus PowerPC (unofficial),"),
    (0x9026, "Alpha (unofficial),"),
    (0x9041, "Cygnus M32R (unofficial),"),
    (0x9080, "Cygnus V850 (unofficial),"),
    (0xa390, "IBM S/390 (obsolete),"),
    (0xabc7, "Old Xtensa (unofficial),"),
    (0xad45, "xstormy16 (unofficial),"),
    (0xbaab, "Old MicroBlaze (unofficial),,"),
    (0xbeef, "Cygnus MN10300 (unofficial),"),
    (0xdead, "Cygnus MN10200 (unofficial),"),
    (0xf00d, "Toshiba MeP (unofficial),"),
    (0xfeb0, "Renesas M32C (unofficial),"),
    (0xfeba, "Vitesse IQ2000 (unofficial),"),
    (0xfebb, "NIOS (unofficial),"),
    (0xfeed, "Moxie (unofficial),"),
];

const ELF_OSABI: &[(u8, &str)] = &[
    (0, "(SYSV)"),
    (1, "(HP-UX)"),
    (2, "(NetBSD)"),
    (3, "(GNU/Linux)"),
    (4, "(GNU/Hurd)"),
    (5, "(86Open)"),
    (6, "(Solaris)"),
    (7, "(Monterey)"),
    (8, "(IRIX)"),
    (9, "(FreeBSD)"),
    (10, "(Tru64)"),
    (11, "(Novell Modesto)"),
    (12, "(OpenBSD)"),
    (13, "(OpenVMS)"),
    (14, "(HP NonStop Kernel)"),
    (15, "(AROS Research Operating System)"),
    (16, "(FenixOS)"),
    (17, "(Nuxi CloudABI)"),
    (97, "(ARM)"),
    (202, "(Cafe OS)"),
    (255, "(embedded)"),
];

/// elf: `\177ELF` plus the `elf-le` name (byte-swapped for MSB).
fn elf(b: &[u8]) -> Option<Hit> {
    if !b.starts_with(b"\x7fELF") {
        return None;
    }
    let mut words: Vec<String> = vec!["ELF".into()];
    let mut mime = None;
    match u8at(b, 4) {
        Some(0) => words.push("invalid class".into()),
        Some(1) => words.push("32-bit".into()),
        Some(2) => words.push("64-bit".into()),
        _ => {}
    }
    let class = u8at(b, 4);
    let en = match u8at(b, 5) {
        Some(0) => {
            words.push("invalid byte order".into());
            None
        }
        Some(1) => {
            words.push("LSB".into());
            Some(En { big: false })
        }
        Some(2) => {
            words.push("MSB".into());
            Some(En { big: true })
        }
        _ => None,
    };
    if let Some(en) = en {
        match en.u16(b, 16) {
            Some(0) => {
                words.push("no file type,".into());
                mime = Some("application/octet-stream");
            }
            Some(1) => {
                words.push("relocatable,".into());
                mime = Some("application/x-object");
            }
            Some(2) => {
                words.push("executable,".into());
                mime = Some("application/x-executable");
            }
            Some(3) => {
                // ${x?pie executable:shared object}: no execute bit on Windows
                words.push("shared object,".into());
                mime = Some("application/x-sharedlib");
            }
            Some(4) => {
                words.push("core file,".into());
                mime = Some("application/x-coredump");
            }
            Some(t) if t & 0xff00 == 0xff00 => {
                if en.u16(b, 18) != Some(8) || t != 0xff80 {
                    words.push("processor-specific,".into());
                } else {
                    words.push("PlayStation 2 IOP module,".into());
                    mime = Some("application/x-sharedlib");
                }
            }
            _ => {}
        }
        if let Some(machine) = en.u16(b, 18) {
            let flags_at = if class == Some(1) { 36 } else { 48 };
            match ELF_MACHINES.iter().find(|(m, _)| *m == machine) {
                Some((_, name)) => words.push((*name).into()),
                None => words.push(format!("*unknown arch {}*", hash_x(machine as u64))),
            }
            let flags = en.u32(b, flags_at);
            match machine {
                40 if class == Some(1) => {
                    if let Some(f) = flags {
                        match f & 0xff00_0000 {
                            0x0400_0000 => words.push("EABI4".into()),
                            0x0500_0000 => words.push("EABI5".into()),
                            _ => {}
                        }
                        if f & 0x0080_0000 != 0 {
                            words.push("BE8".into());
                        }
                        if f & 0x0040_0000 != 0 {
                            words.push("LE8".into());
                        }
                    }
                }
                21 => match en.u32(b, 48) {
                    Some(0) => words.push("Unspecified or Power ELF V1 ABI,".into()),
                    Some(1) => words.push("Power ELF V1 ABI,".into()),
                    Some(2) => words.push("OpenPOWER ELF V2 ABI,".into()),
                    _ => {}
                },
                243 => {
                    if let Some(f) = flags {
                        if f & 1 != 0 {
                            words.push("RVC,".into());
                        }
                        if f & 8 != 0 {
                            words.push("RVE,".into());
                        }
                        words.push(
                            match f & 6 {
                                0 => "soft-float ABI,",
                                2 => "single-float ABI,",
                                4 => "double-float ABI,",
                                _ => "quad-float ABI,",
                            }
                            .into(),
                        );
                    }
                }
                _ => {}
            }
        }
        match en.u32(b, 20) {
            Some(0) => words.push("invalid version".into()),
            Some(1) => words.push("version 1".into()),
            _ => {}
        }
    }
    if let Some((_, abi)) = u8at(b, 7).and_then(|a| ELF_OSABI.iter().find(|(v, _)| *v == a)) {
        words.push((*abi).into());
    }
    let mut hit = Hit::new(words.join(" "));
    hit.mime = mime;
    Some(hit)
}

const PE_MACHINES: &[(u16, &str)] = &[
    (0x14c, "Intel 80386"),
    (0x166, "MIPS R4000"),
    (0x168, "MIPS R10000"),
    (0x184, "Alpha"),
    (0x1a2, "Hitachi SH3"),
    (0x1a3, "Hitachi SH3 DSP"),
    (0x1a8, "Hitachi SH5"),
    (0x169, "MIPS WCE v2"),
    (0x1a6, "Hitachi SH4"),
    (0x1c0, "ARM"),
    (0x1c2, "ARM Thumb"),
    (0x1c4, "ARMv7 Thumb"),
    (0x1d3, "Matsushita AM33"),
    (0x1f0, "PowerPC"),
    (0x1f1, "PowerPC with FPU"),
    (0x1f2, "PowerPC (big-endian)"),
    (0x200, "Intel Itanium"),
    (0x266, "MIPS16"),
    (0x268, "Motorola 68000"),
    (0x290, "PA-RISC"),
    (0x366, "MIPSIV"),
    (0x466, "MIPS16 with FPU"),
    (0xebc, "EFI byte code"),
    (0x5032, "RISC-V 32-bit"),
    (0x5064, "RISC-V 64-bit"),
    (0x5128, "RISC-V 128-bit"),
    (0x6232, "LoongArch 32-bit"),
    (0x6264, "LoongArch 64-bit"),
    (0x9041, "Mitsubishi M32R"),
    (0x8664, "x86-64"),
    (0xaa64, "Aarch64"),
    (0xc0ee, "MSIL"),
];

/// msdos: `0 string/b MZ` and the PE branch.
fn msdos(b: &[u8]) -> Option<Hit> {
    if !b.starts_with(b"MZ") {
        return None;
    }
    let lfanew = le32(b, 0x3c).map(|v| v as usize);
    let lfarlc = le16(b, 0x18);
    let is_pe = lfanew.is_some_and(|o| at(b, o, b"PE\0\0"));
    let mut hit: Option<Hit> = None;
    if let (Some(rl), Some(o)) = (lfarlc, lfanew) {
        if rl < 0x40 && !is_pe {
            if at(b, o, b"NE") {
                return Some(
                    Hit::new("Windows Icons Library 16-bit")
                        .mime("image/x-ms-icl")
                        .ext("icl"),
                );
            }
            if !at(b, o, b"LX") && o <= b.len() {
                return Some(
                    Hit::new("MS-DOS executable, MZ for MS-DOS")
                        .mime("application/x-dosexec")
                        .ext("exe/com/vlm/drv"),
                );
            }
        }
    }
    if let (Some(o), true) = (lfanew, is_pe) {
        let mut d = String::from("PE");
        let mut ext: Option<&'static str> = None;
        let chars = le16(b, o + 22).unwrap_or(0);
        let dll = chars & 0x2000 != 0;
        let magic = le16(b, o + 24);
        match magic {
            Some(0x10b) => d.push_str("32 executable"),
            Some(0x20b) => d.push_str("32+ executable"),
            Some(0x107) => d.push_str(" ROM image"),
            Some(_) => {
                d.push_str(" Unknown PE signature");
                if let Some(v) = le16(b, o + 26) {
                    d.push_str(&format!(" {}", hash_x(v as u64)));
                }
            }
            None => {}
        }
        if dll {
            d.push_str(" (DLL)");
        }
        let subsystem = le16(b, o + 92);
        let mut choose = |dll_ext: &'static str, exe_ext: &'static str| {
            ext = Some(if dll { dll_ext } else { exe_ext });
        };
        match subsystem {
            Some(0) => {
                if le16(b, o + 6) == Some(2) {
                    d.push_str(" (Microsoft compiled help format 2.0)");
                    ext = Some("hxs");
                } else {
                    d.push_str(" (Control Panel Item)");
                    ext = Some("cpl");
                }
            }
            Some(1) => {
                d.push_str(" (native)");
                choose("dll/sys", "exe/sys");
            }
            Some(2) => {
                d.push_str(" (GUI)");
                choose("dll/cpl/tlb/ocx/acm/ax/ime", "exe/scr");
            }
            Some(3) => {
                d.push_str(" (console)");
                choose("dll/cpl/tlb/ocx/acm/ax/ime", "exe/com");
            }
            Some(4) => d.push_str(" (Unknown subsystem 4)"),
            Some(5) => d.push_str(" (OS/2)"),
            Some(6) => d.push_str(" (Unknown subsystem 6)"),
            Some(7) => {
                d.push_str(" (POSIX)");
                choose("dll", "exe");
            }
            Some(8) => d.push_str(" (Win9x)"),
            Some(9) => {
                d.push_str(" (Windows CE)");
                choose("dll", "exe");
            }
            Some(10) => {
                d.push_str(" (EFI application)");
                ext = Some("efi");
            }
            Some(11) => {
                d.push_str(" (EFI boot service driver)");
                ext = Some("efi");
            }
            Some(12) => {
                d.push_str(" (EFI runtime driver)");
                ext = Some("efi");
            }
            Some(13) => {
                d.push_str(" (EFI ROM)");
                ext = Some("efi");
            }
            Some(14) => d.push_str(" (XBOX)"),
            Some(15) => d.push_str(" (Unknown subsystem 15)"),
            Some(16) => {
                d.push_str(" (Windows boot application)");
                choose("dll", "efi/exe");
            }
            Some(_) => {
                d.push_str(" (Unknown subsystem");
                if let Some(v) = le16(b, o + 94) {
                    d.push_str(&format!(" {})", hash_x(v as u64)));
                }
            }
            None => {}
        }
        if let Some((_, name)) =
            le16(b, o + 4).and_then(|m| PE_MACHINES.iter().find(|(v, _)| *v == m))
        {
            d.push(' ');
            d.push_str(name);
        }
        if chars & 0x0200 != 0 {
            d.push_str(" (stripped to external PDB)");
        }
        if chars & 0x1000 != 0 {
            d.push_str(" system file");
        }
        let clr = match magic {
            Some(0x10b) => le32(b, o + 232),
            Some(0x20b) => le32(b, o + 248),
            _ => None,
        };
        if clr.is_some_and(|v| (v as i32) > 0) {
            d.push_str(" Mono/.Net assembly");
        }
        if let Some(hdr) = le16(b, 8).map(|p| p as usize * 16) {
            if at(b, hdr, b"32STUB") {
                d.push_str(", 32rtm DOS extender");
            } else if hdr + 6 <= b.len() {
                d.push_str(", for MS Windows");
            }
        }
        if at(b, o + 0xf8, b"UPX0") {
            d.push_str(", UPX compressed");
        }
        if at(b, 0x30, b"Inno") {
            d.push_str(", InnoSetup self-extracting archive");
        }
        if let Some(n) = le16(b, o + 6).filter(|&n| n > 1) {
            d.push_str(&format!(", {n} sections"));
        }
        let mut h = Hit::new(d).mime("application/vnd.microsoft.portable-executable");
        h.ext = ext;
        hit = Some(h);
    } else if lfarlc.is_some_and(|rl| rl > 0x3f) && lfanew.is_some_and(|o| o + 4 <= b.len()) {
        hit = Some(Hit::new("MS-DOS executable"));
    }
    hit
}

fn registry(b: &[u8]) -> Option<Hit> {
    if b.starts_with(b"REGEDIT") {
        let window = &b[7.min(b.len())..b.len().min(7 + 3 + 1)];
        if window.contains(&b'\n') {
            let mut d = String::from("Windows Registry text");
            if b.starts_with(b"REGEDIT4") {
                d.push_str(" (Win95 or above)");
            }
            return Some(Hit::new(d).mime("text/x-ms-regedit").ext("reg"));
        }
    }
    if b.starts_with(b"Windows Registry Editor ") && at(b, 24, b"Version 5.00\r\n\r\n") {
        return Some(
            Hit::new("Windows Registry text (Win2K or above)")
                .mime("text/x-ms-regedit")
                .ext("reg"),
        );
    }
    let le = |s: &str| -> Vec<u8> { s.bytes().flat_map(|c| [c, 0]).collect() };
    if at(b, 2, &le("Windows Registry Editor ")) && at(b, 0x32, &le("Version 5.00\r\n\r\n")) {
        return Some(
            Hit::new("Windows Registry little-endian text (Win2K or above)")
                .mime("text/x-ms-regedit")
                .ext("reg"),
        );
    }
    None
}

/// sgml: the binary-pattern SVG rules.
fn svg(b: &[u8]) -> Option<Hit> {
    let hit = || {
        Hit::new("SVG Scalable Vector Graphics image")
            .mime("image/svg+xml")
            .ext("svg")
    };
    if b.starts_with(b"<?xml version=") && xml_version_ok(b) {
        let window = &b[19.min(b.len())..b.len().min(19 + 4096 + 4)];
        if find(window, b"<svg").is_some() {
            return Some(hit());
        }
    }
    if b.starts_with(b"<svg") {
        return Some(hit());
    }
    None
}

/// `>14 regex ['"\ \t]*[0-9.]+['"\ \t]*`: a version number somewhere
/// after offset 14 (the regex is unanchored).
fn xml_version_ok(b: &[u8]) -> bool {
    b.get(14..b.len().min(14 + 8192))
        .is_some_and(|w| w.iter().any(|c| c.is_ascii_digit() || *c == b'.'))
}

/// unicode: the BOM rules that print without "text".
fn unicode_bom(b: &[u8]) -> Option<Hit> {
    for pat in [&b"+/v8"[..], b"+/v9", b"+/v+", b"+/v/"] {
        if b.starts_with(pat) {
            return Some(Hit::new("Unicode text, UTF-7"));
        }
    }
    if b.starts_with(b"\xdd\x73\x66\x73") {
        return Some(Hit::new("Unicode text, UTF-8-EBCDIC"));
    }
    if b.starts_with(b"\x00\x00\xfe\xff") {
        return Some(Hit::new("Unicode text, UTF-32, big-endian"));
    }
    if b.starts_with(b"\xff\xfe\x00\x00") {
        return Some(Hit::new("Unicode text, UTF-32, little-endian"));
    }
    if b.starts_with(b"\x0e\xfe\xff") {
        return Some(Hit::new(
            "Unicode text, SCSU (Standard Compression Scheme for Unicode)",
        ));
    }
    None
}

/// perl: the binary-pattern interpreter rules.
fn perl(b: &[u8]) -> Option<Hit> {
    let hit = || Hit::new("Perl script text executable").mime("text/x-perl");
    if b.starts_with(b"#!/usr/bin/env perl") || b.starts_with(b"#! /usr/bin/env perl") {
        return Some(hit());
    }
    if b.starts_with(b"#!") {
        // `\^#!.*/bin/perl([[:space:]].*)*$` on the first line
        let line = &b[..b.iter().position(|&c| c == b'\n').unwrap_or(b.len())];
        let mut i = 0usize;
        while let Some(k) = find(&line[i..], b"/bin/perl") {
            let after = i + k + 9;
            match line.get(after) {
                None => return Some(hit()),
                Some(c) if c.is_ascii_whitespace() => return Some(hit()),
                _ => i += k + 1,
            }
        }
    }
    None
}

/// The `/b` twins of the shell rules and of the generic `#!` rules: they
/// only fire on data that file_encoding() did not call text.
fn binary_script(p: &Probe) -> Option<Hit> {
    if p.looks_text || !p.buf.starts_with(b"#!") {
        return None;
    }
    let b = p.buf;
    for (path, desc) in [
        ("/bin/sh", "POSIX shell script executable (binary data)"),
        ("/bin/ksh", "Korn shell script executable (binary data)"),
        (
            "/bin/bash",
            "Bourne-Again shell script executable (binary data)",
        ),
        (
            "/usr/bin/bash",
            "Bourne-Again shell script executable (binary data)",
        ),
        (
            "/usr/local/bash",
            "Bourne-Again shell script executable (binary data)",
        ),
        (
            "/usr/local/bin/bash",
            "Bourne-Again shell script executable (binary data)",
        ),
    ] {
        if shebang_is(b, path, true) {
            return Some(Hit::new(desc).mime("text/x-shellscript"));
        }
    }
    generic_script(b, "script executable (binary data)").map(Hit::new)
}

// ----------------------------------------------------------------------
// shebang rules
// ----------------------------------------------------------------------

/// `string/w #!\ <path>`: `#!`, optional whitespace, `path`; with `/f`
/// the path must end at whitespace or the end of the data.
fn shebang_is(b: &[u8], path: &str, full_word: bool) -> bool {
    if !b.starts_with(b"#!") {
        return false;
    }
    let mut i = 2usize;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    let path = path.as_bytes();
    if b.get(i..i + path.len()) != Some(path) {
        return false;
    }
    let after = i + path.len();
    !full_word || b.get(after).is_none_or(|&c| c == 0 || is_c_space(c))
}

/// The same with a space inside the pattern (`/usr/bin/env\ bash`): with
/// `/w` every pattern blank matches optional whitespace.
fn shebang_env(b: &[u8], prog: &str, full_word: bool) -> bool {
    if !b.starts_with(b"#!") {
        return false;
    }
    let mut i = 2usize;
    let skip = |i: &mut usize| {
        while *i < b.len() && is_c_space(b[*i]) {
            *i += 1;
        }
    };
    skip(&mut i);
    if b.get(i..i + 12) != Some(b"/usr/bin/env") {
        return false;
    }
    i += 12;
    skip(&mut i);
    let prog = prog.as_bytes();
    if b.get(i..i + prog.len()) != Some(prog) {
        return false;
    }
    let after = i + prog.len();
    !full_word || b.get(after).is_none_or(|&c| c == 0 || is_c_space(c))
}

fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// varied.script: `a <interpreter> script ...` for any other `#!` line.
fn generic_script(b: &[u8], tail: &str) -> Option<String> {
    if !b.starts_with(b"#!") {
        return None;
    }
    // env form first (strength /6 beats the plain form's /3)
    let mut i = 2usize;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    if b.get(i..i + 12) == Some(b"/usr/bin/env") {
        let s = string_x(b, 15).map(trim_ws).unwrap_or(b"");
        if !s.is_empty() {
            return Some(format!("a {} {tail}", String::from_utf8_lossy(s)));
        }
    }
    let s = string_x(b, 2).map(trim_ws).unwrap_or(b"");
    Some(format!("a {} {tail}", String::from_utf8_lossy(s)))
}

/// The text-pattern interpreter rules (commands, python, ruby, lua, tcl,
/// javascript, php), most specific first.
fn script(b: &[u8]) -> Option<Hit> {
    const SH: &str = "text/x-shellscript";
    let fw: &[(&str, &str, Option<&str>)] = &[
        ("/bin/sh", "POSIX shell script text executable", Some(SH)),
        ("/bin/csh", "C shell script text executable", Some(SH)),
        ("/bin/ksh", "Korn shell script text executable", Some(SH)),
        (
            "/bin/tcsh",
            "Tenex C shell script text executable",
            Some(SH),
        ),
        (
            "/usr/bin/tcsh",
            "Tenex C shell script text executable",
            Some(SH),
        ),
        (
            "/usr/local/tcsh",
            "Tenex C shell script text executable",
            Some(SH),
        ),
        (
            "/usr/local/bin/tcsh",
            "Tenex C shell script text executable",
            Some(SH),
        ),
        (
            "/bin/zsh",
            "Paul Falstad's zsh script text executable",
            Some(SH),
        ),
        (
            "/usr/bin/zsh",
            "Paul Falstad's zsh script text executable",
            Some(SH),
        ),
        (
            "/usr/local/bin/zsh",
            "Paul Falstad's zsh script text executable",
            Some(SH),
        ),
        (
            "/bin/ash",
            "Neil Brown's ash script text executable",
            Some(SH),
        ),
        (
            "/usr/bin/ash",
            "Neil Brown's ash script text executable",
            Some(SH),
        ),
        (
            "/usr/local/bin/ash",
            "Neil Brown's ash script text executable",
            Some(SH),
        ),
        (
            "/usr/local/bin/ae",
            "Neil Brown's ae script text executable",
            Some(SH),
        ),
        (
            "/bin/nawk",
            "new awk script text executable",
            Some("text/x-nawk"),
        ),
        (
            "/usr/bin/nawk",
            "new awk script text executable",
            Some("text/x-nawk"),
        ),
        (
            "/usr/local/bin/nawk",
            "new awk script text executable",
            Some("text/x-nawk"),
        ),
        (
            "/bin/gawk",
            "GNU awk script text executable",
            Some("text/x-gawk"),
        ),
        (
            "/usr/local/bin/gawk",
            "GNU awk script text executable",
            Some("text/x-gawk"),
        ),
        ("/bin/awk", "awk script text executable", Some("text/x-awk")),
        (
            "/usr/bin/awk",
            "awk script text executable",
            Some("text/x-awk"),
        ),
        ("/bin/rc", "Plan 9 rc shell script text executable", None),
        (
            "/bin/bash",
            "Bourne-Again shell script text executable",
            Some(SH),
        ),
        (
            "/usr/bin/bash",
            "Bourne-Again shell script text executable",
            Some(SH),
        ),
        (
            "/usr/local/bash",
            "Bourne-Again shell script text executable",
            Some(SH),
        ),
        (
            "/usr/local/bin/bash",
            "Bourne-Again shell script text executable",
            Some(SH),
        ),
        (
            "/usr/local/bin/fish",
            "fish shell script text executable",
            Some(SH),
        ),
        (
            "/usr/bin/fish",
            "fish shell script text executable",
            Some(SH),
        ),
        (
            "/usr/bin/tclsh",
            "Tcl/Tk script text executable",
            Some("text/x-tcl"),
        ),
        (
            "/usr/bin/texlua",
            "LuaTex script text executable",
            Some("text/x-luatex"),
        ),
        (
            "/usr/bin/luatex",
            "LuaTex script text executable",
            Some("text/x-luatex"),
        ),
        (
            "/usr/bin/stap",
            "Systemtap script text executable",
            Some("text/x-systemtap"),
        ),
        (
            "/command/execlineb",
            "execline script text executable",
            Some("text/x-execline"),
        ),
        (
            "/bin/execlineb",
            "execline script text executable",
            Some("text/x-execline"),
        ),
        (
            "/usr/bin/execlineb",
            "execline script text executable",
            Some("text/x-execline"),
        ),
    ];
    for &(path, desc, mime) in fw {
        if shebang_is(b, path, true) {
            let mut h = Hit::new(desc);
            h.mime = mime;
            return Some(h);
        }
    }
    if shebang_is(b, "/usr/bin/gawk", false) {
        return Some(Hit::new("GNU awk script text executable").mime("text/x-gawk"));
    }
    let env_fw: &[(&str, &str, &str)] = &[
        ("zsh", "Paul Falstad's zsh script text executable", SH),
        ("bash", "Bourne-Again shell script text executable", SH),
        ("fish", "fish shell script text executable", SH),
        (
            "execlineb",
            "execline script text executable",
            "text/x-execline",
        ),
    ];
    for &(prog, desc, mime) in env_fw {
        if shebang_env(b, prog, true) {
            return Some(Hit::new(desc).mime(mime));
        }
    }
    // search/1/w rules: prefix matches with optional whitespace
    let prefix: &[(&str, &str, &str)] = &[
        (
            "/usr/bin/python",
            "Python script text executable",
            "text/x-script.python",
        ),
        (
            "/usr/local/bin/python",
            "Python script text executable",
            "text/x-script.python",
        ),
        (
            "/usr/local/bin/php",
            "PHP script text executable",
            "text/x-php",
        ),
        ("/usr/bin/php", "PHP script text executable", "text/x-php"),
        (
            "/usr/bin/ruby",
            "Ruby script text executable",
            "text/x-ruby",
        ),
        (
            "/usr/local/bin/ruby",
            "Ruby script text executable",
            "text/x-ruby",
        ),
        ("/usr/bin/lua", "Lua script text executable", "text/x-lua"),
        (
            "/usr/local/bin/lua",
            "Lua script text executable",
            "text/x-lua",
        ),
        ("/usr/bin/tcl", "Tcl script text executable", "text/x-tcl"),
        (
            "/usr/local/bin/tcl",
            "Tcl script text executable",
            "text/x-tcl",
        ),
        (
            "/usr/bin/wish",
            "Tcl/Tk script text executable",
            "text/x-tcl",
        ),
        (
            "/usr/local/bin/wish",
            "Tcl/Tk script text executable",
            "text/x-tcl",
        ),
    ];
    for &(path, desc, mime) in prefix {
        if shebang_is(b, path, false) {
            return Some(Hit::new(desc).mime(mime));
        }
    }
    for (prog, desc, mime) in [
        (
            "python",
            "Python script text executable",
            "text/x-script.python",
        ),
        ("ruby", "Ruby script text executable", "text/x-ruby"),
        ("lua", "Lua script text executable", "text/x-lua"),
        ("tcl", "Tcl script text executable", "text/x-tcl"),
        ("wish", "Tcl/Tk script text executable", "text/x-tcl"),
    ] {
        if shebang_env(b, prog, false) {
            return Some(Hit::new(desc).mime(mime));
        }
    }
    for (pat, desc) in [
        ("#!/bin/node", "Node.js script executable"),
        ("#!/usr/bin/node", "Node.js script executable"),
        ("#!/bin/nodejs", "Node.js script executable"),
        ("#!/usr/bin/nodejs", "Node.js script executable"),
        ("#!/usr/bin/env node", "Node.js script executable"),
        ("#!/usr/bin/env nodejs", "Node.js script executable"),
    ] {
        if b.starts_with(pat.as_bytes()) {
            return Some(Hit::new(desc).mime("application/javascript"));
        }
    }
    None
}

// ----------------------------------------------------------------------
// text tests (TEXTTEST), run by ascmagic over the UTF-8 converted text
// ----------------------------------------------------------------------

/// Case-insensitive `search/N/c[wW]t` for an ASCII pattern whose blanks
/// match optional (`w`) or mandatory (`W`) whitespace.
fn search_ci(b: &[u8], range: usize, pat: &[u8], blank_required: bool) -> bool {
    let end = b.len().min(range + pat.len());
    (0..end.min(b.len())).take(range).any(|start| {
        let mut i = start;
        for &pc in pat {
            if pc == b' ' {
                let s = i;
                while i < b.len() && is_c_space(b[i]) {
                    i += 1;
                }
                if blank_required && i == s {
                    return false;
                }
                continue;
            }
            match b.get(i) {
                Some(&c) if c.eq_ignore_ascii_case(&pc) => i += 1,
                _ => return false,
            }
        }
        true
    })
}

/// Lines (as byte slices) within the first `range` bytes.
fn lines_within(b: &[u8], range: usize) -> impl Iterator<Item = &[u8]> {
    b[..b.len().min(range)].split(|&c| c == b'\n')
}

/// The text-pattern pass of file_softmagic().
pub(super) fn text(b: &[u8]) -> Option<Hit> {
    if let Some(h) = script(b) {
        return Some(h);
    }
    // sgml: XML declarations (strength + 15) before the HTML searches
    if b.starts_with(b"<?xml version=\"") || b.starts_with(b"<?xml version='") {
        let ver = &b[15.min(b.len())..b.len().min(18)];
        let ver = &ver[..ver.iter().position(|&c| c == 0).unwrap_or(ver.len())];
        if !ver.is_empty() {
            return Some(
                Hit::new(format!(
                    "XML {} document text",
                    String::from_utf8_lossy(ver)
                ))
                .mime("text/xml"),
            );
        }
        return Some(Hit::new("XML").mime("text/xml"));
    }
    if b.starts_with(b"<?xml version \"") {
        return Some(Hit::new("XML").mime("text/xml"));
    }
    if search_ci(b, 1, b"<?xml", false) {
        return Some(Hit::new("XML document text").mime("text/xml"));
    }
    let html = [
        (&b"<head>"[..], false),
        (b"<head ", true),
        (b"<title>", false),
        (b"<title ", true),
        (b"<html>", false),
        (b"<html ", true),
        (b"<script>", false),
        (b"<script ", true),
        (b"<style>", false),
        (b"<style ", true),
        (b"<table>", false),
        (b"<table ", true),
        (b"<a href=", false),
        (b"<!doctype html", true),
    ];
    if html.iter().any(|&(pat, w)| search_ci(b, 4096, pat, w)) {
        return Some(Hit::new("HTML document text").mime("text/html"));
    }
    // msdos .BAT files
    if b.first() == Some(&b'@') {
        let rest = &b[1..];
        let ci = |pat: &[u8], blank_required: bool| search_ci(rest, 1, pat, blank_required);
        if ci(b" echo off", true) || ci(b"echo off", true) || ci(b"rem", true) || ci(b"set ", true)
        {
            return Some(
                Hit::new("DOS batch file text")
                    .mime("text/x-msdos-batch")
                    .ext("bat"),
            );
        }
    }
    // commands: PHP without a #! line
    if b.len() >= 5 && b[..5].eq_ignore_ascii_case(b"<?php")
        || b.starts_with(b"<?\n")
        || b.starts_with(b"<?\r")
    {
        return Some(Hit::new("PHP script text").mime("text/x-php"));
    }
    // make: regex/100l on the first 100 lines
    let starts = |l: &[u8], p: &[u8]| l.starts_with(p);
    let first_lines = || lines_within(b, 8000).take(100);
    if first_lines().any(|l| {
        starts(l, b"CFLAGS")
            || starts(l, b"VPATH")
            || starts(l, b"LDFLAGS")
            || starts(l, b"all:")
            || starts(l, b".PRECIOUS")
    }) {
        return Some(Hit::new("makefile script text").mime("text/x-makefile"));
    }
    if first_lines().any(|l| starts(l, b".BEGIN") || starts(l, b".endif") || starts(l, b".include"))
    {
        return Some(
            Hit::new("BSD makefile script text")
                .mime("text/x-makefile")
                .ext("/mk"),
        );
    }
    if first_lines().any(|l| {
        l.strip_prefix(b"SUBDIRS").is_some_and(|r| {
            let ws = r.iter().take_while(|c| is_c_space(**c)).count();
            ws > 0 && r.get(ws) == Some(&b'=')
        })
    }) {
        return Some(Hit::new("automake makefile script text").mime("text/x-makefile"));
    }
    // c-lang: the C++ rules (strength +30) before `#include` (+15)
    let head = &b[..b.len().min(8192 + 16)];
    let lines = || lines_within(b, 8192);
    let ident = |s: &[u8]| {
        s.iter()
            .take_while(|c| c.is_ascii_alphabetic() || **c == b'_')
            .count()
    };
    let skip_ws = |s: &[u8]| s.iter().take_while(|c| is_c_space(**c)).count();
    if find(head, b"namespace").is_some()
        && lines().any(|l| {
            let Some(r) = l.strip_prefix(b"namespace") else {
                return false;
            };
            let ws = skip_ws(r);
            let id = ident(&r[ws..]);
            ws > 0 && (1..=30).contains(&id) && {
                let rest = &r[ws + id..];
                rest.get(skip_ws(rest)) == Some(&b'{')
            }
        })
    {
        return Some(Hit::new("C++ source text").mime("text/x-c++"));
    }
    if find(head, b"using").is_some()
        && lines().any(|l| {
            let Some(r) = l.strip_prefix(b"using") else {
                return false;
            };
            let ws = skip_ws(r);
            let mut r = &r[ws..];
            if ws == 0 {
                return false;
            }
            if let Some(x) = r.strip_prefix(b"namespace ") {
                r = x;
            }
            let Some(r) = r.strip_prefix(b"std") else {
                return false;
            };
            let r = r.strip_prefix(b"::").unwrap_or(r);
            let r = &r[r.iter().take_while(|c| c.is_ascii_alphabetic()).count()..];
            r.get(skip_ws(r)) == Some(&b';')
        })
    {
        return Some(Hit::new("C++ source text").mime("text/x-c++"));
    }
    if find(head, b"#include").is_some() && lines().any(|l| l.starts_with(b"#include")) {
        return Some(Hit::new("C source text").mime("text/x-c"));
    }
    if find(head, b"pragma").is_some()
        && lines().any(|l| {
            l.strip_prefix(b"#")
                .is_some_and(|r| r[skip_ws(r)..].starts_with(b"pragma"))
        })
    {
        return Some(Hit::new("C source text").mime("text/x-c"));
    }
    let preproc = |l: &[u8], word: &[u8]| {
        l.strip_prefix(b"#")
            .is_some_and(|r| r[skip_ws(r)..].starts_with(word))
    };
    if (find(head, b"endif").is_some() || find(head, b"define").is_some())
        && lines().any(|l| preproc(l, b"ifdef") || preproc(l, b"ifndef"))
        && lines().any(|l| preproc(l, b"define") || l.strip_suffix(b"\r").unwrap_or(l) == b"#endif")
    {
        return Some(Hit::new("C source text").mime("text/x-c"));
    }
    for word in [&b"struct"[..], b"union"] {
        if find(head, word).is_some()
            && lines().any(|l| {
                l.strip_prefix(word)
                    .is_some_and(|r| r.first().is_some_and(|c| is_c_space(*c)))
            })
        {
            return Some(Hit::new("C source text").mime("text/x-c"));
        }
    }
    if let Some(s) = generic_script(b, "script text executable") {
        return Some(Hit::new(s));
    }
    None
}

/// Every text-pattern match for `-k`: libmagic keeps going after the best
/// rule, and the low-strength varied.script rule matches each `#!` line.
pub(super) fn text_all(b: &[u8]) -> Vec<Hit> {
    let mut hits: Vec<Hit> = text(b).into_iter().collect();
    if let Some(generic) = generic_script(b, "script text executable") {
        if hits.first().is_some_and(|h| h.desc != generic) {
            hits.push(Hit::new(generic));
        }
    }
    hits
}

/// The built-in database for `-l`: (pattern kind, description, mime).
pub(super) const LISTING: &[(bool, &str, &str)] = &[
    (true, "JPEG image data", "image/jpeg"),
    (true, "GIF image data", "image/gif"),
    (true, "PDF document", "application/pdf"),
    (true, "PNG image data", "image/png"),
    (true, "TIFF image data, little-endian", "image/tiff"),
    (true, "TIFF image data, big-endian", "image/tiff"),
    (true, "ELF", ""),
    (true, "gzip compressed data", "application/gzip"),
    (true, "Zip archive data", "application/zip"),
    (true, "Java archive data (JAR)", "application/java-archive"),
    (true, "bzip2 compressed data", "application/x-bzip2"),
    (true, "XZ compressed data, checksum", "application/x-xz"),
    (true, "7-zip archive data,", "application/x-7z-compressed"),
    (true, "RAR archive data", "application/x-rar"),
    (true, "compress'd data", "application/x-compress"),
    (
        true,
        "Zstandard compressed data (v0.8+)",
        "application/zstd",
    ),
    (true, "LZ4 compressed data (v1.4+)", "application/x-lz4"),
    (true, "SQLite 3.x database", "application/vnd.sqlite3"),
    (true, "RIFF (little-endian) data", "application/x-riff"),
    (true, "MS Windows icon resource", "image/vnd.microsoft.icon"),
    (true, "PC bitmap", "image/bmp"),
    (true, "PE", "application/vnd.microsoft.portable-executable"),
    (true, "MS-DOS executable", "application/x-dosexec"),
    (true, "Windows Registry text", "text/x-ms-regedit"),
    (true, "SVG Scalable Vector Graphics image", "image/svg+xml"),
    (true, "Unicode text, UTF-32, little-endian", ""),
    (true, "Perl script text executable", "text/x-perl"),
    (
        false,
        "POSIX shell script text executable",
        "text/x-shellscript",
    ),
    (
        false,
        "Bourne-Again shell script text executable",
        "text/x-shellscript",
    ),
    (
        false,
        "Python script text executable",
        "text/x-script.python",
    ),
    (false, "Node.js script executable", "application/javascript"),
    (false, "XML document text", "text/xml"),
    (false, "HTML document text", "text/html"),
    (false, "DOS batch file text", "text/x-msdos-batch"),
    (false, "makefile script text", "text/x-makefile"),
    (false, "C source text", "text/x-c"),
    (false, "a script text executable", ""),
];

/// The tar entries of archive, for the `--extension` / `--apple` pass
/// that is_tar() leaves to the magic database.
pub(super) fn tar_annotation(kind: i32) -> Hit {
    let (desc, ext) = match kind {
        3 => ("POSIX tar archive (GNU)", "tar/gtar"),
        2 => ("POSIX tar archive", "tar/ustar"),
        _ => ("tar archive", "tar"),
    };
    Hit::new(desc).mime("application/x-tar").ext(ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(b: &[u8]) -> Option<String> {
        binary(&Probe {
            buf: b,
            tail: None,
            looks_text: false,
            raw: false,
        })
        .map(|h| h.desc)
    }

    #[test]
    fn image_headers_follow_the_magdir_rules() {
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
        assert_eq!(
            probe(png).unwrap(),
            "PNG image data, 1 x 1, 8-bit/color RGBA, non-interlaced"
        );
        assert_eq!(
            probe(b"GIF89a\x01\x00\x01\x00\x80\x00\x00").unwrap(),
            "GIF image data, version 89a, 1 x 1"
        );
        assert_eq!(probe(b"GIF87a").unwrap(), "GIF image data, version 87a,");
        let jfif = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00";
        assert_eq!(
            probe(jfif).unwrap(),
            "JPEG image data, JFIF standard 1.01, aspect ratio, density 1x1, segment length 16"
        );
        assert_eq!(probe(b"BM"), None);
    }

    #[test]
    fn pdf_gzip_and_zip_descriptions() {
        assert_eq!(probe(b"%PDF-1.7\n").unwrap(), "PDF document, version 1.7");
        assert_eq!(probe(b"%PDF-").unwrap(), "PDF document");
        let gz = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03\xcb\x48";
        assert_eq!(probe(gz).unwrap(), "gzip compressed data, from Unix");
        let tail = b"\x06\x00\x00\x00";
        let h = binary(&Probe {
            buf: gz,
            tail: Some(tail),
            looks_text: false,
            raw: false,
        })
        .unwrap();
        assert_eq!(
            h.desc,
            "gzip compressed data, from Unix, original size modulo 2^32 6"
        );
        let mut zip = b"PK\x03\x04\x14\x00\x00\x00\x08\x00".to_vec();
        zip.extend_from_slice(&[0u8; 16]);
        zip.extend_from_slice(b"\x01\x00\x00\x00x\x00\x00");
        // too short for the epub search: libmagic says "data"
        assert_eq!(probe(&zip), None);
        zip.extend_from_slice(&[0u8; 20]);
        assert_eq!(
            probe(&zip).unwrap(),
            "Zip archive data, at least v2.0 to extract, compression method=deflate"
        );
        assert_eq!(probe(b"PK\x03\x04\x14\x00\x00\x00\x08\x00"), None);
        assert_eq!(asctime_utc(1_600_000_000), "Sun Sep 13 12:26:40 2020");
    }

    #[test]
    fn executables_and_scripts() {
        let e = b"\x7fELF\x02\x01\x01\x00";
        assert_eq!(probe(e).unwrap(), "ELF 64-bit LSB (SYSV)");
        let mut pe = vec![0u8; 0x80];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x80;
        pe.extend_from_slice(b"PE\0\0\x64\x86\x03\x00");
        pe.extend_from_slice(&[0u8; 12]);
        pe.extend_from_slice(b"\xf0\x00\x22\x00\x0b\x02");
        pe.resize(0x80 + 24 + 0x44, 0);
        pe.extend_from_slice(&3u16.to_le_bytes());
        pe.resize(0x80 + 24 + 0xf0 + 200, 0);
        assert_eq!(
            probe(&pe).unwrap(),
            "PE32+ executable (console) x86-64, for MS Windows, 3 sections"
        );
        assert_eq!(
            text(b"#!/bin/sh\necho hi\n").unwrap().desc,
            "POSIX shell script text executable"
        );
        assert_eq!(
            text(b"#!/usr/bin/env -S python3 -u\n").unwrap().desc,
            "a -S python3 -u script text executable"
        );
        assert_eq!(
            text(b"#!/bin/dash\n").unwrap().desc,
            "a /bin/dash script text executable"
        );
        assert_eq!(
            probe(b"#!/usr/bin/perl\nprint 1;\n").unwrap(),
            "Perl script text executable"
        );
        assert_eq!(text(b"<html>\n").unwrap().desc, "HTML document text");
        assert_eq!(text(b"hello\n").map(|h| h.desc), None);
    }
}
